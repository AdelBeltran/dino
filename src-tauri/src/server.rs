//! Servidor HTTP local (axum). Sirve la interfaz compilada (embebida en el binario)
//! y la API que antes daba FastAPI, con las mismas rutas y formas JSON.

use crate::state::{AppState, GLOBAL};
use axum::body::Body;
use axum::http::{header, HeaderValue, Request, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use rust_embed::Embed;
use std::net::SocketAddr;
use tower_http::cors::CorsLayer;

pub const DEFAULT_PORT: u16 = 8787;

#[derive(Embed)]
#[folder = "../dist/"]
struct Ui;

pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(crate::api::router())
        .fallback(static_ui)
        .layer(middleware::from_fn(fresh_ui))
        .layer(CorsLayer::very_permissive())
        .with_state(state)
}

async fn fresh_ui(req: Request<Body>, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut res = next.run(req).await;
    if !path.starts_with("/api/") && !path.starts_with("/assets/") {
        res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    }
    res
}

async fn static_ui(uri: Uri) -> Response {
    let mut path = uri.path().trim_start_matches('/').to_string();
    if path.is_empty() {
        path = "index.html".into();
    }
    if path.starts_with("api/") || path.starts_with("ws/") {
        return (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"detail": "Not Found"}))).into_response();
    }
    let file = Ui::get(&path).or_else(|| Ui::get("index.html"));
    match file {
        Some(content) => {
            let served = if Ui::get(&path).is_some() { path.as_str() } else { "index.html" };
            let mime = mime_guess::from_path(served).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref().to_string())], content.data.into_owned()).into_response()
        }
        None => (StatusCode::NOT_FOUND, "no ui").into_response(),
    }
}

/// Arranca el servidor en segundo plano y devuelve el puerto. Intenta 8787 y si está ocupado
/// usa uno libre (el frontend usa rutas relativas, así que da igual).
pub async fn start() -> anyhow::Result<u16> {
    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT))).await {
        Ok(l) => l,
        Err(_) => tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?,
    };
    let port = listener.local_addr()?.port();
    let state = AppState::new(port);
    let _ = GLOBAL.set(state.clone());
    crate::api::on_startup(state.clone());
    let app = router(state);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!("servidor: {e}");
        }
    });
    tracing::info!("API escuchando en http://127.0.0.1:{port}");
    Ok(port)
}
