//! RustDocs CRDT engine (Phase 0).
//!
//! A character-level sequence CRDT using the YjsMod / FugueMax integration rule:
//! every character remembers the item immediately to its left and right at the
//! moment it was typed (its *origins*). Concurrent inserts at the same place are
//! ordered deterministically from those origins (and the client id as a final
//! tie-break), which keeps runs typed by different users from interleaving.
//! Deletes leave tombstones, so origins always stay resolvable.
//!
//! Ops can arrive in any order: an op whose dependencies are not known yet waits
//! in a pending queue and is applied as soon as they arrive.
//!
//! Positions in the public API count Unicode scalar values (`char`s).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type ClientId = u64;

/// Unique op id: the client that produced it and that client's op counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Id {
    pub client: ClientId,
    pub seq: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Op {
    Insert {
        id: Id,
        ch: char,
        left: Option<Id>,
        right: Option<Id>,
    },
    Delete {
        id: Id,
        target: Id,
    },
}

impl Op {
    pub fn id(&self) -> Id {
        match self {
            Op::Insert { id, .. } | Op::Delete { id, .. } => *id,
        }
    }
}

/// A visible change produced by applying an op, in visible-text coordinates.
/// Patches must be applied in the order they are returned.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Patch {
    Insert { pos: usize, ch: char },
    Delete { pos: usize },
}

/// Per client: number of ops seen (ops `0..n` of that client are applied).
///
/// Serialized as a JSON object with decimal-string keys. Its serde goes through
/// `String` keys so it also parses inside internally tagged enums, which buffer
/// map keys as strings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Version(pub HashMap<ClientId, u32>);

impl Version {
    pub fn new() -> Self {
        Self::default()
    }
}

impl std::ops::Deref for Version {
    type Target = HashMap<ClientId, u32>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Version {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Serialize for Version {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().map(|(k, v)| (k.to_string(), v)))
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = HashMap::<String, u32>::deserialize(d)?;
        raw.into_iter()
            .map(|(k, v)| k.parse().map(|k| (k, v)).map_err(serde::de::Error::custom))
            .collect::<Result<_, _>>()
            .map(Version)
    }
}

#[derive(Clone, Debug)]
struct Item {
    id: Id,
    ch: char,
    left: Option<Id>,
    right: Option<Id>,
    deleted: bool,
}

#[derive(Clone, Debug)]
pub struct Doc {
    client: ClientId,
    items: Vec<Item>,
    version: Version,
    /// Every applied op, in a causally consistent order.
    log: Vec<Op>,
    pending: Vec<Op>,
}

impl Doc {
    pub fn new(client: ClientId) -> Self {
        Doc { client, items: Vec::new(), version: Version::new(), log: Vec::new(), pending: Vec::new() }
    }

    pub fn client(&self) -> ClientId {
        self.client
    }

    pub fn text(&self) -> String {
        self.items.iter().filter(|i| !i.deleted).map(|i| i.ch).collect()
    }

    pub fn len(&self) -> usize {
        self.items.iter().filter(|i| !i.deleted).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn version(&self) -> &Version {
        &self.version
    }

    pub fn log(&self) -> &[Op] {
        &self.log
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    /// Ops this doc has that a peer at `version` lacks, in causal order.
    pub fn ops_since(&self, version: &Version) -> Vec<Op> {
        self.log
            .iter()
            .filter(|op| {
                let id = op.id();
                id.seq >= version.get(&id.client).copied().unwrap_or(0)
            })
            .cloned()
            .collect()
    }

    // ---- local edits -------------------------------------------------------

    /// Insert `text` before visible position `pos`. Returns the ops to broadcast.
    pub fn insert(&mut self, pos: usize, text: &str) -> Vec<Op> {
        let raw = self.raw_insert_index(pos);
        let mut left = if raw == 0 { None } else { Some(self.items[raw - 1].id) };
        let right = self.items.get(raw).map(|i| i.id);
        let mut ops = Vec::new();
        for ch in text.chars() {
            let id = self.next_id();
            let op = Op::Insert { id, ch, left, right };
            self.apply_ready(op.clone());
            ops.push(op);
            left = Some(id);
        }
        ops
    }

    /// Delete `len` visible chars starting at `pos`. Returns the ops to broadcast.
    pub fn delete(&mut self, pos: usize, len: usize) -> Vec<Op> {
        let targets: Vec<Id> =
            self.items.iter().filter(|i| !i.deleted).skip(pos).take(len).map(|i| i.id).collect();
        targets
            .into_iter()
            .map(|target| {
                let op = Op::Delete { id: self.next_id(), target };
                self.apply_ready(op.clone());
                op
            })
            .collect()
    }

    // ---- remote ops --------------------------------------------------------

    /// Apply a remote op (any order, duplicates allowed). Returns visible changes,
    /// including those from pending ops that this op unblocked.
    pub fn apply(&mut self, op: Op) -> Vec<Patch> {
        let mut patches = Vec::new();
        if self.is_known(op.id()) {
            return patches;
        }
        if !self.is_ready(&op) {
            if !self.pending.iter().any(|p| p.id() == op.id()) {
                self.pending.push(op);
            }
            return patches;
        }
        patches.extend(self.apply_ready(op));
        // Drain pending ops that became ready.
        loop {
            let Some(idx) = self.pending.iter().position(|p| self.is_ready(p) || self.is_known(p.id()))
            else {
                break;
            };
            let p = self.pending.swap_remove(idx);
            if !self.is_known(p.id()) {
                patches.extend(self.apply_ready(p));
            }
        }
        patches
    }

    pub fn apply_all(&mut self, ops: impl IntoIterator<Item = Op>) -> Vec<Patch> {
        ops.into_iter().flat_map(|op| self.apply(op)).collect()
    }

    // ---- internals ---------------------------------------------------------

    fn next_id(&self) -> Id {
        Id { client: self.client, seq: self.version.get(&self.client).copied().unwrap_or(0) }
    }

    fn is_known(&self, id: Id) -> bool {
        id.seq < self.version.get(&id.client).copied().unwrap_or(0)
    }

    fn is_ready(&self, op: &Op) -> bool {
        let id = op.id();
        if id.seq != self.version.get(&id.client).copied().unwrap_or(0) {
            return false;
        }
        match op {
            Op::Insert { left, right, .. } => {
                left.map_or(true, |l| self.is_known(l)) && right.map_or(true, |r| self.is_known(r))
            }
            Op::Delete { target, .. } => self.is_known(*target),
        }
    }

    /// Raw index (counting tombstones) just after the `pos`-th visible item.
    fn raw_insert_index(&self, pos: usize) -> usize {
        if pos == 0 {
            return 0;
        }
        let mut seen = 0;
        for (i, item) in self.items.iter().enumerate() {
            if !item.deleted {
                seen += 1;
                if seen == pos {
                    return i + 1;
                }
            }
        }
        self.items.len()
    }

    fn find(&self, id: Id) -> usize {
        self.items.iter().position(|i| i.id == id).expect("known id must be present")
    }

    fn visible_before(&self, raw: usize) -> usize {
        self.items[..raw].iter().filter(|i| !i.deleted).count()
    }

    /// Apply an op whose dependencies are all present.
    fn apply_ready(&mut self, op: Op) -> Option<Patch> {
        let id = op.id();
        let patch = match &op {
            Op::Insert { id, ch, left, right } => {
                let item = Item { id: *id, ch: *ch, left: *left, right: *right, deleted: false };
                let at = self.integrate(&item);
                self.items.insert(at, item);
                Some(Patch::Insert { pos: self.visible_before(at), ch: *ch })
            }
            Op::Delete { target, .. } => {
                let at = self.find(*target);
                if self.items[at].deleted {
                    None
                } else {
                    self.items[at].deleted = true;
                    Some(Patch::Delete { pos: self.visible_before(at) })
                }
            }
        };
        self.version.insert(id.client, id.seq + 1);
        self.log.push(op);
        patch
    }

    /// YjsMod / FugueMax integration: find where `new` goes between its origins.
    fn integrate(&self, new: &Item) -> usize {
        let len = self.items.len() as isize;
        let idx_of_left = |o: Option<Id>| o.map_or(-1, |id| self.find(id) as isize);
        let idx_of_right = |o: Option<Id>| o.map_or(len, |id| self.find(id) as isize);

        let left = idx_of_left(new.left);
        let right = idx_of_right(new.right);
        let mut dest = left + 1;
        let mut scanning = false;
        let mut i = dest;
        loop {
            if !scanning {
                dest = i;
            }
            if i == len || i == right {
                break;
            }
            let other = &self.items[i as usize];
            let oleft = idx_of_left(other.left);
            let oright = idx_of_right(other.right);
            if oleft < left {
                break;
            } else if oleft == left {
                if oright < right {
                    scanning = true;
                } else if oright == right {
                    if new.id.client < other.id.client {
                        break;
                    }
                    scanning = false;
                } else {
                    scanning = false;
                }
            }
            i += 1;
        }
        dest as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_typing() {
        let mut d = Doc::new(1);
        d.insert(0, "helo");
        d.insert(3, "l");
        d.delete(0, 1);
        assert_eq!(d.text(), "ello");
        d.insert(4, " ✓");
        assert_eq!(d.text(), "ello ✓");
    }

    #[test]
    fn duplicate_and_out_of_order_ops() {
        let mut a = Doc::new(1);
        let ops = a.insert(0, "abc");
        let mut b = Doc::new(2);
        let rev: Vec<_> = ops.iter().rev().cloned().collect();
        b.apply_all(rev);
        assert_eq!(b.pending_len(), 0);
        b.apply_all(ops.clone());
        assert_eq!(b.text(), "abc");
    }
}
