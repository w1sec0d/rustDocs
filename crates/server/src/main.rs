use rustdocs_server::{app, db::Db, Hub};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".into());
    let db_path = std::env::var("RUSTDOCS_DB").unwrap_or_else(|_| "rustdocs.db".into());
    let static_dir = std::env::var("RUSTDOCS_STATIC").unwrap_or_else(|_| "web/dist".into());

    let hub = Arc::new(Hub::new(Db::open(db_path.as_ref()).expect("open database")));
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await.expect("bind");
    println!("RustDocs listening on http://localhost:{port} (db: {db_path}, static: {static_dir})");
    axum::serve(listener, app(hub, Some(PathBuf::from(static_dir)))).await.unwrap();
}
