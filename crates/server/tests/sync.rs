use futures_util::{SinkExt, StreamExt};
use rustdocs_crdt::Doc;
use rustdocs_server::{app, db::Db, ClientMsg, Hub, ServerMsg};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn start_server(db: &Path) -> (SocketAddr, JoinHandle<()>) {
    let hub = Arc::new(Hub::new(Db::open(db).unwrap()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, app(hub, None)).await.unwrap() });
    (addr, task)
}

/// A test client: a local replica plus a socket.
struct Client {
    doc: Doc,
    ws: Ws,
}

impl Client {
    /// Connect, run the hello/welcome handshake, push local ops the server lacks.
    async fn connect(addr: SocketAddr, name: &str, mut doc: Doc) -> Client {
        let (mut ws, _) = connect_async(format!("ws://{addr}/ws/{name}")).await.unwrap();
        send(&mut ws, &ClientMsg::Hello { version: doc.version().clone() }).await;
        let ServerMsg::Welcome { ops, version } = recv(&mut ws).await else { panic!("expected welcome") };
        doc.apply_all(ops);
        let mine = doc.ops_since(&version);
        if !mine.is_empty() {
            send(&mut ws, &ClientMsg::Ops { ops: mine }).await;
        }
        Client { doc, ws }
    }

    async fn insert(&mut self, pos: usize, text: &str) {
        let ops = self.doc.insert(pos, text);
        send(&mut self.ws, &ClientMsg::Ops { ops }).await;
    }

    /// Apply incoming broadcasts until the text matches or a timeout hits.
    async fn wait_for(&mut self, expected: &str) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while self.doc.text() != expected {
            let msg = tokio::time::timeout_at(deadline, recv(&mut self.ws))
                .await
                .unwrap_or_else(|_| panic!("timed out; have {:?}, want {:?}", self.doc.text(), expected));
            if let ServerMsg::Ops { ops } = msg {
                self.doc.apply_all(ops);
            }
        }
    }
}

async fn send(ws: &mut Ws, msg: &ClientMsg) {
    ws.send(Message::Text(serde_json::to_string(msg).unwrap().into())).await.unwrap();
}

async fn recv(ws: &mut Ws) -> ServerMsg {
    loop {
        match ws.next().await.expect("socket closed").unwrap() {
            Message::Text(t) => return serde_json::from_str(&t).unwrap(),
            _ => continue,
        }
    }
}

const BASE: &str = "The cat sat. The dog ran.";
const EXPECTED: &str = "The black cat sat. The dog ran fast.";

#[tokio::test]
async fn two_clients_edit_separate_sections_offline_then_converge() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, _server) = start_server(&dir.path().join("t.db")).await;

    // A seeds the paragraph; B joins and receives it.
    let mut a = Client::connect(addr, "para", Doc::new(1)).await;
    a.insert(0, BASE).await;
    let mut b = Client::connect(addr, "para", Doc::new(2)).await;
    b.wait_for(BASE).await;

    // Both go offline (drop sockets) and edit different sections concurrently.
    let (mut doc_a, mut doc_b) = (a.doc, b.doc);
    drop((a.ws, b.ws));
    doc_a.insert(BASE.find("cat").unwrap(), "black ");
    doc_b.insert(BASE.len() - 1, " fast");

    // Reconnect: the handshake exchanges the offline edits.
    let mut a = Client::connect(addr, "para", doc_a).await;
    let mut b = Client::connect(addr, "para", doc_b).await;
    a.wait_for(EXPECTED).await;
    b.wait_for(EXPECTED).await;
}

#[tokio::test]
async fn live_edits_are_broadcast_and_survive_server_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("t.db");
    let (addr, server) = start_server(&db).await;

    let mut a = Client::connect(addr, "doc", Doc::new(1)).await;
    let mut b = Client::connect(addr, "doc", Doc::new(2)).await;
    a.insert(0, BASE).await;
    b.wait_for(BASE).await;
    // Concurrent live edits in separate sections.
    a.insert(BASE.find("cat").unwrap(), "black ").await;
    b.insert(BASE.len() - 1, " fast").await;
    a.wait_for(EXPECTED).await;
    b.wait_for(EXPECTED).await;

    // Restart the server on the same SQLite file; a fresh client loads everything.
    server.abort();
    let _ = server.await;
    drop((a, b));
    let (addr2, _server2) = start_server(&db).await;
    let c = Client::connect(addr2, "doc", Doc::new(3)).await;
    assert_eq!(c.doc.text(), EXPECTED);
}
