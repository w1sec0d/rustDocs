//! Per-document sync: one in-memory replica per open document, fanned out to
//! connected clients through a broadcast channel.
//!
//! Protocol (JSON text frames):
//!   client -> server  {"type":"hello","version":{..}}  then {"type":"ops","ops":[..]}
//!   server -> client  {"type":"welcome","ops":[..],"version":{..}}  then {"type":"ops","ops":[..]}
//! After `welcome`, the client sends `ops_since(server version)`: that covers
//! everything it typed while offline.

use crate::db::Db;
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use rustdocs_crdt::{Doc, Op, Version};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ClientMsg {
    Hello { version: Version },
    Ops { ops: Vec<Op> },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ServerMsg {
    Welcome { ops: Vec<Op>, version: Version },
    Ops { ops: Vec<Op> },
}

/// (sender connection id, encoded ServerMsg::Ops)
type Broadcast = Arc<(u64, String)>;

struct DocState {
    doc: Doc,
    tx: broadcast::Sender<Broadcast>,
}

pub struct Hub {
    db: Mutex<Db>,
    docs: Mutex<HashMap<String, Arc<Mutex<DocState>>>>,
    next_conn: AtomicU64,
}

impl Hub {
    pub fn new(db: Db) -> Self {
        Hub { db: Mutex::new(db), docs: Mutex::new(HashMap::new()), next_conn: AtomicU64::new(1) }
    }

    fn doc(&self, name: &str) -> Arc<Mutex<DocState>> {
        let mut docs = self.docs.lock().unwrap();
        docs.entry(name.to_string())
            .or_insert_with(|| {
                let ops = self.db.lock().unwrap().load(name).expect("load doc");
                let mut doc = Doc::new(0);
                doc.apply_all(ops);
                let (tx, _) = broadcast::channel(1024);
                Arc::new(Mutex::new(DocState { doc, tx }))
            })
            .clone()
    }

    /// Apply ops from a client; persist and broadcast the ones that were new.
    fn ingest(&self, name: &str, state: &Mutex<DocState>, conn: u64, ops: Vec<Op>) {
        let mut st = state.lock().unwrap();
        let before = st.doc.log().len();
        st.doc.apply_all(ops);
        let fresh = st.doc.log()[before..].to_vec();
        if fresh.is_empty() {
            return;
        }
        self.db.lock().unwrap().append(name, &fresh).expect("persist ops");
        let msg = serde_json::to_string(&ServerMsg::Ops { ops: fresh }).unwrap();
        let _ = st.tx.send(Arc::new((conn, msg)));
    }

    pub async fn handle(self: Arc<Self>, name: String, socket: WebSocket) {
        let conn = self.next_conn.fetch_add(1, Ordering::Relaxed);
        let (mut sink, mut stream) = socket.split();

        // Wait for hello.
        let version = loop {
            match stream.next().await {
                Some(Ok(Message::Text(t))) => match serde_json::from_str(&t) {
                    Ok(ClientMsg::Hello { version }) => break version,
                    _ => return,
                },
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => continue,
            }
        };

        let state = self.doc(&name);
        // Snapshot + subscribe under one lock so no op falls between them.
        let (welcome, mut rx) = {
            let st = state.lock().unwrap();
            let msg = ServerMsg::Welcome { ops: st.doc.ops_since(&version), version: st.doc.version().clone() };
            (serde_json::to_string(&msg).unwrap(), st.tx.subscribe())
        };
        if sink.send(Message::Text(welcome.into())).await.is_err() {
            return;
        }

        loop {
            tokio::select! {
                incoming = stream.next() => match incoming {
                    Some(Ok(Message::Text(t))) => match serde_json::from_str(&t) {
                        Ok(ClientMsg::Ops { ops }) => self.ingest(&name, &state, conn, ops),
                        Ok(ClientMsg::Hello { .. }) | Err(_) => break,
                    },
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                },
                out = rx.recv() => match out {
                    Ok(b) if b.0 == conn => {}
                    Ok(b) => {
                        if sink.send(Message::Text(b.1.clone().into())).await.is_err() {
                            break;
                        }
                    }
                    // Lagged: drop the connection; the client resyncs with hello on reconnect.
                    Err(_) => break,
                },
            }
        }
    }
}
