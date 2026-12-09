//! Voz en tiempo real: la llamada (`/ws/llamada`) con Gemini Live, OpenAI Realtime o en cascada
//! (oído local → modelo → voz) para Claude, tu servidor y el modelo local; la palabra de activación
//! (`/ws/despertar`, Vosk) y la cámara (`/api/camara/frame` + herramienta `ver_camara`).

use crate::state::AppState;
use axum::extract::ws::{WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Query};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use futures::StreamExt;
use serde_json::json;
use std::collections::HashMap;

mod audio;
mod camera;
mod cascade;
mod common;
mod deps;
mod gemini;
mod link;
mod openai;
mod wake;

pub use camera::{cam_deliver, cam_prepare, cam_wait, camera_action, camera_realtime_item, shrink_jpeg};
pub use common::call_active;
pub use wake::installed as wake_installed;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ws/llamada", get(call_handler))
        .route("/ws/despertar", get(wake::handler))
        .route("/api/camara/frame", post(camera::frame).layer(DefaultBodyLimit::max(8 * 1024 * 1024)))
}

pub fn on_startup(_state: AppState) {}

/// Herramienta `ver_camara`: pide un fotograma a la interfaz y lo devuelve.
/// Devuelve `(payload, ui)`; si hay foto, `payload["_imagen"] = {"mime": "image/jpeg", "base64": "..."}`.
/// Quien la llama debe haber puesto `args["_token"] = cam_prepare()` y avisado a la interfaz
/// (`{"tipo"/evento: "camara", "id": token, "accion": camera_action(args)}`).
pub async fn camera_tool(args: &serde_json::Value) -> (serde_json::Value, serde_json::Value) {
    camera::camera_tool(args).await
}

async fn call_handler(ws: WebSocketUpgrade, Query(q): Query<HashMap<String, String>>) -> Response {
    let chat = q.get("chat").cloned().unwrap_or_default();
    let app = q.get("app").cloned().unwrap_or_default();
    ws.on_upgrade(move |socket| live_call(socket, chat, app))
}

async fn live_call(socket: WebSocket, chat: String, app: String) {
    let (sink, mut stream) = socket.split();
    let (client, writer) = link::Client::new(sink);
    if app != "1" {
        client.json(json!({"tipo": "error", "texto": "Las llamadas solo funcionan en la app de escritorio."}));
        client.close();
        let _ = writer.await;
        return;
    }
    let Some(_guard) = common::claim_call() else {
        client.json(json!({"tipo": "ocupada"}));
        client.close();
        let _ = writer.await;
        return;
    };
    let chat_id = if common::CHAT_ID_RE.is_match(&chat) { chat } else { String::new() };
    let keys = crate::settings::read_keys();
    let (result, fallback) = match keys.activa.as_str() {
        "local" | "anthropic" | "servidor" => (cascade::run(&client, &mut stream, &chat_id, &keys).await, "No pude mantener la llamada."),
        "openai" => (openai::run(&client, &mut stream, &chat_id, &keys).await, "No pude mantener la llamada con ChatGPT."),
        _ => {
            if keys.gemini.is_empty() {
                client.json(json!({"tipo": "error", "code": "falta_clave", "texto": "Falta la clave de Gemini."}));
                (Ok(()), "")
            } else {
                (gemini::run(&client, &mut stream, &chat_id, &keys).await, "No pude mantener la llamada.")
            }
        }
    };
    if let Err(e) = result {
        tracing::warn!("llamada: {e:#}");
        client.json(json!({"tipo": "error", "texto": fallback}));
    }
    deps::silence_speaker();
    let session = if chat_id.is_empty() { "llamada" } else { chat_id.as_str() };
    crate::tools::stop_jobs(session);
    if !chat_id.is_empty() {
        crate::tools::stop_jobs("llamada");
    }
    client.close();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), writer).await;
}
