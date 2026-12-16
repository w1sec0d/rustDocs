pub mod db;
pub mod sync;

use axum::extract::{Path, State, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use std::sync::Arc;
use tower_http::services::ServeDir;

pub use sync::{ClientMsg, Hub, ServerMsg};

pub fn app(hub: Arc<Hub>, static_dir: Option<std::path::PathBuf>) -> Router {
    let router = Router::new().route("/ws/{doc}", get(ws)).with_state(hub);
    match static_dir {
        Some(dir) => router.fallback_service(ServeDir::new(dir)),
        None => router,
    }
}

async fn ws(State(hub): State<Arc<Hub>>, Path(doc): Path<String>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| hub.handle(doc, socket))
}
