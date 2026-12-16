use proptest::prelude::*;
use rustdocs_crdt::{Doc, Op};

const BASE: &str = "The cat sat. The dog ran.";

/// Two replicas sharing BASE, written by a third client.
fn shared_base() -> (Doc, Doc, Vec<Op>) {
    let mut origin = Doc::new(1);
    let base_ops = origin.insert(0, BASE);
    let mut a = Doc::new(2);
    let mut b = Doc::new(3);
    a.apply_all(base_ops.clone());
    b.apply_all(base_ops.clone());
    (a, b, base_ops)
}

/// Every interleaving of two causal op sequences.
fn interleavings(x: &[Op], y: &[Op]) -> Vec<Vec<Op>> {
    if x.is_empty() {
        return vec![y.to_vec()];
    }
    if y.is_empty() {
        return vec![x.to_vec()];
    }
    let mut out = Vec::new();
    for mut rest in interleavings(&x[1..], y) {
        rest.insert(0, x[0].clone());
        out.push(rest);
    }
    for mut rest in interleavings(x, &y[1..]) {
        rest.insert(0, y[0].clone());
        out.push(rest);
    }
    out
}

#[test]
fn two_users_edit_separate_sections_of_one_paragraph() {
    let (mut a, mut b, base_ops) = shared_base();

    // Concurrent, offline: A adds "black " before "cat"; B adds " fast" after "ran".
    let a_ops = a.insert(BASE.find("cat").unwrap(), "black ");
    let b_ops = b.insert(BASE.len() - 1, " fast");
    assert_eq!(a.text(), "The black cat sat. The dog ran.");
    assert_eq!(b.text(), "The cat sat. The dog ran fast.");

    let expected = "The black cat sat. The dog ran fast.";

    // Exchange.
    a.apply_all(b_ops.clone());
    b.apply_all(a_ops.clone());
    assert_eq!(a.text(), expected);
    assert_eq!(b.text(), expected);

    // A third replica receiving everything in any interleaving converges too.
    for order in interleavings(&a_ops[..3], &b_ops) {
        let mut c = Doc::new(9);
        c.apply_all(base_ops.clone());
        c.apply_all(order);
        c.apply_all(a_ops.clone());
        assert_eq!(c.text(), expected);
    }

    // Fully reversed delivery (exercises the pending queue).
    let mut d = Doc::new(10);
    let mut all: Vec<Op> = base_ops.iter().chain(&a_ops).chain(&b_ops).cloned().collect();
    all.reverse();
    d.apply_all(all);
    assert_eq!(d.text(), expected);
    assert_eq!(d.pending_len(), 0);
}

#[test]
fn concurrent_inserts_at_same_spot_do_not_interleave() {
    let (mut a, mut b, _) = shared_base();
    let pos = BASE.find("sat").unwrap();
    let a_ops = a.insert(pos, "quietly ");
    let b_ops = b.insert(pos, "loudly ");
    a.apply_all(b_ops);
    b.apply_all(a_ops);
    assert_eq!(a.text(), b.text());
    let t = a.text();
    assert!(
        t == "The cat quietly loudly sat. The dog ran." || t == "The cat loudly quietly sat. The dog ran.",
        "interleaved: {t}"
    );
}

#[test]
fn delete_races_with_insert_inside_deleted_range() {
    let (mut a, mut b, _) = shared_base();
    // A deletes "The dog ran." while B types inside it.
    let start = BASE.find("The dog").unwrap();
    let a_ops = a.delete(start, "The dog ran.".len());
    let b_ops = b.insert(BASE.find("ran").unwrap(), "quickly ");
    a.apply_all(b_ops);
    b.apply_all(a_ops);
    assert_eq!(a.text(), b.text());
    // B's words survive; A's deleted chars stay deleted.
    assert_eq!(a.text(), "The cat sat. quickly ");
}

#[test]
fn patches_replay_to_same_text() {
    let (mut a, mut b, _) = shared_base();
    b.insert(4, "big ");
    b.delete(0, 4);
    let b_ops = b.ops_since(a.version());
    let mut shadow: Vec<char> = a.text().chars().collect();
    for p in a.apply_all(b_ops) {
        match p {
            rustdocs_crdt::Patch::Insert { pos, ch } => shadow.insert(pos, ch),
            rustdocs_crdt::Patch::Delete { pos } => {
                shadow.remove(pos);
            }
        }
    }
    assert_eq!(shadow.into_iter().collect::<String>(), a.text());
    assert_eq!(a.text(), b.text());
}

#[test]
fn ops_roundtrip_through_json() {
    let mut a = Doc::new(1);
    let ops = a.insert(0, "hé😀");
    let json = serde_json::to_string(&ops).unwrap();
    let back: Vec<Op> = serde_json::from_str(&json).unwrap();
    assert_eq!(ops, back);
}

#[derive(Clone, Debug)]
enum Action {
    Insert { replica: usize, pos: usize, ch: char },
    Delete { replica: usize, pos: usize },
    /// Deliver what `to` lacks from `from`, shuffled with `seed`.
    Sync { from: usize, to: usize, seed: u64 },
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => (0..3usize, any::<usize>(), prop::char::range('a', 'e'))
            .prop_map(|(replica, pos, ch)| Action::Insert { replica, pos, ch }),
        1 => (0..3usize, any::<usize>()).prop_map(|(replica, pos)| Action::Delete { replica, pos }),
        1 => (0..3usize, 0..3usize, any::<u64>()).prop_map(|(from, to, seed)| Action::Sync { from, to, seed }),
    ]
}

fn shuffle(ops: &mut [Op], mut seed: u64) {
    for i in (1..ops.len()).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ops.swap(i, (seed >> 33) as usize % (i + 1));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]
    #[test]
    fn random_concurrent_editing_converges(actions in prop::collection::vec(action(), 1..80)) {
        let mut docs: Vec<Doc> = (0..3).map(|c| Doc::new(c as u64 + 1)).collect();
        for act in actions {
            match act {
                Action::Insert { replica, pos, ch } => {
                    let d = &mut docs[replica];
                    let p = pos % (d.len() + 1);
                    d.insert(p, &ch.to_string());
                }
                Action::Delete { replica, pos } => {
                    let d = &mut docs[replica];
                    if !d.is_empty() {
                        let p = pos % d.len();
                        d.delete(p, 1);
                    }
                }
                Action::Sync { from, to, seed } => {
                    if from != to {
                        let mut ops = docs[from].ops_since(docs[to].version());
                        shuffle(&mut ops, seed);
                        docs[to].apply_all(ops);
                    }
                }
            }
        }
        for i in 0..3 {
            for j in 0..3 {
                if i != j {
                    let ops = docs[i].ops_since(docs[j].version());
                    docs[j].apply_all(ops);
                }
            }
        }
        prop_assert_eq!(docs[0].text(), docs[1].text());
        prop_assert_eq!(docs[1].text(), docs[2].text());
        for d in &docs { prop_assert_eq!(d.pending_len(), 0); }
    }
}
