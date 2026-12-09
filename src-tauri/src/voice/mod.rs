//! Voz: síntesis (TTS) local y en la nube, reproducción, y oído (STT) local.

use crate::state::AppState;
use axum::Router;
use serde_json::Value;

pub mod ear;

pub fn router() -> Router<AppState> {
    Router::new()
}

pub fn on_startup(_state: AppState) {}

pub fn voice_known(_id: &str) -> bool {
    false
}
pub fn default_voice_id() -> String {
    String::new()
}
pub fn ear_known(_id: &str) -> bool {
    false
}
pub fn default_ear_id() -> String {
    String::new()
}
/// Lista para `opciones.voces` en /api/claves: `[{id, nombre, ...}]`.
pub fn catalog_for_keys() -> Value {
    Value::Array(vec![])
}
/// Lista para `opciones.oido` en /api/claves.
pub fn ear_catalog_for_keys() -> Value {
    Value::Array(vec![])
}
