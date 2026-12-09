use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}

pub fn on_startup(_state: AppState) {}

/// Herramienta `ir_a_isla`.
pub async fn go_to_island(_args: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({"ok": false, "texto": "Sin implementar."})
}
