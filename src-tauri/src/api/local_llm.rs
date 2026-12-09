//! Modelo de texto local: descarga modelos GGUF y arranca `llama-server` (llama.cpp),
//! que expone una API compatible con OpenAI en 127.0.0.1.

use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}

pub fn on_startup(_state: AppState) {}

/// ¿El modelo local elegido está descargado?
pub fn chosen_installed() -> bool {
    false
}

/// Id del modelo local elegido.
pub fn chosen_id() -> String {
    String::new()
}

/// Asegura que llama-server está corriendo con el modelo elegido y devuelve su URL base
/// OpenAI-compatible (p. ej. `http://127.0.0.1:8790/v1`).
pub async fn ensure_running() -> anyhow::Result<String> {
    anyhow::bail!("motor local sin implementar")
}
