//! Proveedores de modelos: Gemini, OpenAI, Claude (Anthropic), "tu servidor" y local (llama.cpp).

/// Completa un texto sin herramientas con el proveedor activo (para títulos, memoria,
/// tareas programadas, resúmenes de reunión…). Devuelve el texto final.
pub async fn complete_text(_system: &str, _prompt: &str) -> anyhow::Result<String> {
    anyhow::bail!("sin implementar")
}
