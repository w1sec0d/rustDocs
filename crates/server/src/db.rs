//! SQLite persistence: an append-only op log per document.

use rusqlite::{params, Connection};
use rustdocs_crdt::Op;
use std::path::Path;

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS ops (
                 doc    TEXT    NOT NULL,
                 client INTEGER NOT NULL,
                 seq    INTEGER NOT NULL,
                 op     TEXT    NOT NULL,
                 UNIQUE (doc, client, seq)
             );
             CREATE INDEX IF NOT EXISTS ops_doc ON ops (doc);",
        )?;
        Ok(Db { conn })
    }

    /// Ops of `doc` in the order they were applied (causal order).
    pub fn load(&self, doc: &str) -> rusqlite::Result<Vec<Op>> {
        let mut stmt = self.conn.prepare_cached("SELECT op FROM ops WHERE doc = ?1 ORDER BY rowid")?;
        let rows = stmt.query_map([doc], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?).expect("stored op is valid JSON"))).collect()
    }

    pub fn append(&mut self, doc: &str, ops: &[Op]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt =
                tx.prepare_cached("INSERT OR IGNORE INTO ops (doc, client, seq, op) VALUES (?1, ?2, ?3, ?4)")?;
            for op in ops {
                let id = op.id();
                stmt.execute(params![doc, id.client as i64, id.seq, serde_json::to_string(op).unwrap()])?;
            }
        }
        tx.commit()
    }
}
