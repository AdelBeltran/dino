use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}

pub fn on_startup(_state: AppState) {}

/// Herramienta `ver_camara`: pide un fotograma a la interfaz y lo devuelve.
/// Devuelve `(payload, ui)`; si hay foto, `payload["_imagen"] = {"mime": "image/jpeg", "base64": "..."}`.
pub async fn camera_tool(_args: &serde_json::Value) -> (serde_json::Value, serde_json::Value) {
    let p = serde_json::json!({"ok": false, "texto": "Sin implementar."});
    (p.clone(), p)
}
