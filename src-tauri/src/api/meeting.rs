use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}

pub fn on_startup(_state: AppState) {}

/// Herramienta para el asistente (llamada desde `tools`). Recibe los argumentos que mandó el
/// modelo y devuelve `{"ok": bool, "texto": "...", ...}` como en la versión Python.
pub async fn tool(_args: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({"ok": false, "texto": "Sin implementar."})
}
