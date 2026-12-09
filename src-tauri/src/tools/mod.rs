//! Herramientas que el asistente puede usar (shell, archivos, búsqueda web, pantalla, cámara,
//! tareas, notas, temporizador, reunión, memoria, isla).
//!
//! CONTRATO con `providers`/`api::chat`:
//! - `declarations(call)` da los esquemas (JSON Schema estilo OpenAI) de cada herramienta.
//! - `preview(name, args, cwd)` -> (comando, explicación, carpeta) para mostrar el paso antes de ejecutarlo.
//! - `execute(...)` -> (payload para el modelo, nueva carpeta de trabajo, `ui` para el evento SSE).
//!   Si el payload trae una imagen (cámara / pantalla) va en `payload["_imagen"] = {"mime","base64"}`;
//!   el proveedor la quita del JSON y la manda como imagen.

use serde_json::Value;
use std::sync::Arc;

pub type StepFn = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct ToolDecl {
    pub name: String,
    pub description: String,
    /// JSON Schema: {"type":"object","properties":{...},"required":[...]}
    pub parameters: Value,
}

/// `call = true` cuando es para una llamada de voz en tiempo real (añade `colgar_llamada`).
pub fn declarations(_call: bool) -> Vec<ToolDecl> {
    vec![]
}

pub fn preview(_name: &str, _args: &Value, cwd: &str) -> (String, String, String) {
    (String::new(), String::new(), cwd.to_string())
}

pub async fn execute(_name: &str, _args: Value, cwd: &str, _session_id: &str, _on_step: Option<StepFn>) -> (Value, String, Value) {
    let p = serde_json::json!({"ok": false, "texto": "Sin implementar."});
    (p.clone(), cwd.to_string(), p)
}

/// Mata los procesos lanzados por esa sesión. Devuelve cuántos paró.
pub fn stop_jobs(_session_id: &str) -> usize {
    0
}
