//! Proveedores de modelos: Gemini, OpenAI, Claude (Anthropic), "tu servidor" y local (llama.cpp).
//!
//! Cada proveedor abre una `Session` (historial en su propio formato) y la conversación avanza por
//! pasos: `step` transmite el texto y devuelve las llamadas a herramientas; `add_results` agrega los
//! resultados. El bucle del turno (eventos SSE, ejecutar herramientas, límite de pasos) vive en
//! `api::chat` y es el mismo para todos.

pub mod anthropic;
pub mod gemini;
pub mod ollama;
pub mod openai;
mod stream;

use crate::settings;
use crate::tools::ToolDecl;
use serde_json::{json, Value};

pub const MAX_STEPS: usize = 16;

pub const TEXT_BAD_KEY: &str = "Esa clave fue rechazada. Revísala en Ajustes.";
pub const TEXT_QUOTA: &str = "El servicio está sin cupo en este momento. Espera un poco e inténtalo otra vez.";
pub const TEXT_MODEL: &str = "No encontré un modelo compatible con esa clave.";
pub const TEXT_NET: &str = "No pude hablar con el servicio. Revisa la conexión.";
pub const TEXT_BUSY: &str = "El servicio está saturado en este momento. Espera un poco e inténtalo otra vez.";

/// Error legible para el chat: `{"code", "text"}`.
#[derive(Debug, Clone)]
pub struct ProviderError {
    pub code: String,
    pub text: String,
}

impl ProviderError {
    pub fn new(code: &str, text: &str) -> Self {
        Self { code: code.into(), text: text.into() }
    }
    pub fn net() -> Self {
        Self::new("red", TEXT_NET)
    }
    pub fn json(&self) -> Value {
        json!({"code": self.code, "text": self.text})
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}
impl std::error::Error for ProviderError {}

/// Igual que `http_failure` de Python (más 529 = saturado).
pub fn http_failure(status: u16) -> ProviderError {
    match status {
        401 | 403 => ProviderError::new("clave_rechazada", TEXT_BAD_KEY),
        429 => ProviderError::new("sin_cupo", TEXT_QUOTA),
        404 => ProviderError::new("modelo", TEXT_MODEL),
        529 => ProviderError::new("saturado", TEXT_BUSY),
        _ => ProviderError::net(),
    }
}

/// Igual que `model_failure` de Python: clasifica por el texto del error.
pub fn model_failure(text: &str) -> ProviderError {
    let lowered = text.to_lowercase();
    if lowered.contains("api key") || lowered.contains("permission") || lowered.contains("unauthenticated") || lowered.contains("api_key") {
        return ProviderError::new("clave_rechazada", TEXT_BAD_KEY);
    }
    if lowered.contains("quota") || lowered.contains("resource_exhausted") || lowered.contains("429") {
        return ProviderError::new("sin_cupo", TEXT_QUOTA);
    }
    if lowered.contains("not found") || lowered.contains("404") {
        return ProviderError::new("modelo", TEXT_MODEL);
    }
    if lowered.contains("overloaded") || lowered.contains("529") {
        return ProviderError::new("saturado", TEXT_BUSY);
    }
    ProviderError::net()
}

// ---------------------------------------------------------------- tipos comunes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

/// Historial neutro: ya resuelto qué mensajes son de otra mascota (van como `User`).
#[derive(Debug, Clone)]
pub struct Turn {
    pub role: Role,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Siempre un objeto JSON.
    pub args: Value,
    /// Si el modelo mandó argumentos inválidos (JSON roto o no-objeto): el motivo.
    pub invalid: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Image {
    pub mime: String,
    /// base64
    pub data: String,
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub id: String,
    pub name: String,
    /// Respuesta para el modelo, ya sin `_imagen`.
    pub payload: Value,
    pub image: Option<Image>,
    pub is_error: bool,
}

impl ToolResult {
    /// Separa `_imagen` {mime, base64} del payload que devolvió la herramienta.
    pub fn from_payload(id: &str, name: &str, mut payload: Value) -> Self {
        let mut image = None;
        if let Some(obj) = payload.as_object_mut() {
            if let Some(img) = obj.remove("_imagen") {
                let data = img.get("base64").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if !data.is_empty() {
                    let mime = img.get("mime").and_then(|v| v.as_str()).unwrap_or("image/jpeg").to_string();
                    image = Some(Image { mime, data });
                }
            }
        }
        let is_error = payload.get("ok").and_then(|v| v.as_bool()) == Some(false);
        Self { id: id.into(), name: name.into(), payload, image, is_error }
    }

    pub fn error(id: &str, name: &str, text: &str) -> Self {
        Self { id: id.into(), name: name.into(), payload: json!({"ok": false, "texto": text}), image: None, is_error: true }
    }

    /// Texto que acompaña a la imagen cuando el proveedor la recibe como mensaje aparte.
    pub fn image_caption(&self) -> String {
        if self.name == "ver_camara" {
            "Esto es lo que ve la cámara elegida en este instante. La cámara sigue encendida. Mira la imagen y decide.".into()
        } else {
            format!("Esta es la imagen que devolvió la herramienta {}. Mírala y decide.", self.name)
        }
    }

    pub fn payload_text(&self, max_chars: usize) -> String {
        let text = serde_json::to_string(&self.payload).unwrap_or_else(|_| "{}".into());
        clip_chars(&text, max_chars)
    }
}

pub fn clip_chars(text: &str, n: usize) -> String {
    match text.char_indices().nth(n) {
        Some((i, _)) => text[..i].to_string(),
        None => text.to_string(),
    }
}

/// Cómo terminó un paso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    /// Respuesta final (sin herramientas).
    Done,
    /// Hay llamadas a herramientas que ejecutar.
    Tools,
    /// El servicio se negó a responder (Claude: `stop_reason: refusal`).
    Refusal,
    /// Hay que volver a pedir sin agregar nada (pause_turn / max_tokens con texto).
    Continue,
    /// Se cortó por largo y no se puede seguir.
    TooLong,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub finish: Finish,
}

pub type TextSink<'a> = &'a mut (dyn FnMut(&str) + Send);

/// Una conversación abierta con un proveedor.
pub enum Session {
    Gemini(gemini::Session),
    OpenAi(openai::Session),
    Anthropic(anthropic::Session),
    Ollama(ollama::Session),
}

impl Session {
    pub async fn step(&mut self, sink: TextSink<'_>) -> Result<Step, ProviderError> {
        match self {
            Session::Gemini(s) => s.step(sink).await,
            Session::OpenAi(s) => s.step(sink).await,
            Session::Anthropic(s) => s.step(sink).await,
            Session::Ollama(s) => s.step(sink).await,
        }
    }

    pub fn add_results(&mut self, results: Vec<ToolResult>) {
        match self {
            Session::Gemini(s) => s.add_results(results),
            Session::OpenAi(s) => s.add_results(results),
            Session::Anthropic(s) => s.add_results(results),
            Session::Ollama(s) => s.add_results(results),
        }
    }
}

/// Abre la sesión del proveedor dado (`gemini`, `openai`, `anthropic`, `servidor`, `local`).
pub async fn open_session(provider: &str, key: &str, system: String, history: &[Turn], tools: &[ToolDecl]) -> Result<Session, ProviderError> {
    match provider {
        "gemini" => Ok(Session::Gemini(gemini::Session::new(key, &settings::chat_model("gemini"), system, history, tools))),
        "openai" => Ok(Session::OpenAi(openai::Session::new(
            openai::Endpoint::cloud(key),
            &settings::chat_model("openai"),
            system,
            history,
            tools,
        ))),
        "anthropic" => Ok(Session::Anthropic(anthropic::Session::new(
            anthropic::ANTHROPIC_URL,
            key,
            &settings::chat_model("anthropic"),
            system,
            history,
            tools,
            "medium",
        ))),
        "local" => {
            let endpoint = openai::Endpoint::local().await?;
            Ok(Session::OpenAi(openai::Session::new(endpoint, "local", system, history, tools)))
        }
        "servidor" => {
            let k = settings::read_keys();
            server_session(&k, system, history, tools)
        }
        _ => Err(ProviderError::new("falta_clave", "Falta una clave. Ábrela en Ajustes para empezar.")),
    }
}

fn server_session(k: &settings::Keys, system: String, history: &[Turn], tools: &[ToolDecl]) -> Result<Session, ProviderError> {
    if k.servidor_url.trim().is_empty() {
        return Err(ProviderError::new("falta_clave", "Falta la dirección de tu servidor. Ábrela en Ajustes."));
    }
    Ok(match k.servidor_tipo.as_str() {
        "ollama" => Session::Ollama(ollama::Session::new(&k.servidor_url, &k.servidor_clave, &k.servidor_modelo, system, history, tools)),
        "anthropic" => Session::Anthropic(anthropic::Session::new(
            &anthropic::messages_url(&k.servidor_url),
            &k.servidor_clave,
            &k.servidor_modelo,
            system,
            history,
            tools,
            "medium",
        )),
        _ => Session::OpenAi(openai::Session::new(openai::Endpoint::server(&k.servidor_url, &k.servidor_clave), &k.servidor_modelo, system, history, tools)),
    })
}

/// Completa un texto sin herramientas con el proveedor activo (para títulos, memoria,
/// tareas programadas, resúmenes de reunión…). Devuelve el texto final.
pub async fn complete_text(system: &str, prompt: &str) -> anyhow::Result<String> {
    let (provider, key) = tokio::task::spawn_blocking(settings::resolve_provider).await?;
    let out = match provider.as_str() {
        "gemini" => gemini::complete(&key, &settings::chat_model("gemini"), system, prompt).await,
        "openai" => openai::complete(&openai::Endpoint::cloud(&key), &settings::chat_model("openai"), system, prompt).await,
        "anthropic" => anthropic::complete(anthropic::ANTHROPIC_URL, &key, &settings::chat_model("anthropic"), system, prompt).await,
        "local" => match openai::Endpoint::local().await {
            Ok(endpoint) => openai::complete(&endpoint, "local", system, prompt).await,
            Err(e) => Err(e),
        },
        "servidor" => {
            let k = settings::read_keys();
            match k.servidor_tipo.as_str() {
                "ollama" => ollama::complete(&k.servidor_url, &k.servidor_clave, &k.servidor_modelo, system, prompt).await,
                "anthropic" => {
                    anthropic::complete(&anthropic::messages_url(&k.servidor_url), &k.servidor_clave, &k.servidor_modelo, system, prompt).await
                }
                _ => openai::complete(&openai::Endpoint::server(&k.servidor_url, &k.servidor_clave), &k.servidor_modelo, system, prompt).await,
            }
        }
        _ => Err(ProviderError::new("falta_clave", "Falta una clave.")),
    };
    out.map(|t| t.trim().to_string()).map_err(anyhow::Error::new)
}

/// Ejecuta una orden con el proveedor activo y las mismas herramientas del chat (sin streaming
/// hacia la interfaz). Lo usan las tareas programadas que ejecuta la IA (`run_scheduled_ai` en Python).
pub async fn run_with_tools(system: String, prompt: &str, session_id: &str, max_steps: usize) -> anyhow::Result<String> {
    let (provider, key) = tokio::task::spawn_blocking(settings::resolve_provider).await?;
    let tools = crate::tools::declarations(false);
    let history = [Turn { role: Role::User, text: prompt.to_string() }];
    let mut session = open_session(&provider, &key, system, &history, &tools).await.map_err(anyhow::Error::new)?;
    let mut cwd = crate::paths::home().to_string_lossy().to_string();
    let mut last_text = String::new();
    for _ in 0..max_steps {
        let mut sink = |_: &str| {};
        let step = session.step(&mut sink).await.map_err(anyhow::Error::new)?;
        if !step.text.trim().is_empty() {
            last_text = step.text.clone();
        }
        match step.finish {
            Finish::Tools if !step.calls.is_empty() => {
                let mut results = Vec::with_capacity(step.calls.len());
                for call in step.calls {
                    if let Some(why) = &call.invalid {
                        results.push(ToolResult::error(&call.id, &call.name, why));
                        continue;
                    }
                    let (payload, new_cwd, _ui) = crate::tools::execute(&call.name, call.args.clone(), &cwd, session_id, None).await;
                    cwd = new_cwd;
                    results.push(ToolResult::from_payload(&call.id, &call.name, payload));
                }
                session.add_results(results);
            }
            Finish::Continue => continue,
            Finish::Refusal => anyhow::bail!("El servicio no quiso hacer esta tarea."),
            _ => return Ok(last_text.trim().to_string()),
        }
    }
    Ok(if last_text.trim().is_empty() { "La IA no terminó esta tarea a tiempo.".into() } else { last_text.trim().to_string() })
}

/// Lista los modelos de "tu servidor" (para Ajustes): OpenAI `/v1/models`, Ollama `/api/tags`,
/// Anthropic `/v1/models`.
pub async fn list_server_models(url: &str, tipo: &str, clave: &str) -> anyhow::Result<Vec<String>> {
    let http = crate::state::global().http();
    let clave = clave.trim();
    let (endpoint, req) = match tipo {
        "ollama" => {
            let u = format!("{}/api/tags", ollama::base_url(url));
            let mut r = http.get(&u);
            if !clave.is_empty() {
                r = r.bearer_auth(clave);
            }
            (u, r)
        }
        "anthropic" => {
            let u = format!("{}/v1/models?limit=1000", anthropic::base_url(url));
            let mut r = http.get(&u).header("anthropic-version", anthropic::API_VERSION);
            if !clave.is_empty() {
                r = r.header("x-api-key", clave).bearer_auth(clave);
            }
            (u, r)
        }
        _ => {
            let u = format!("{}/models", openai::v1_base(url));
            let mut r = http.get(&u);
            if !clave.is_empty() {
                r = r.bearer_auth(clave);
            }
            (u, r)
        }
    };
    let resp = req
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("No pude conectar con {endpoint}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let err = http_failure(status.as_u16());
        anyhow::bail!("{} (HTTP {})", err.text, status.as_u16());
    }
    let data: Value = resp.json().await.map_err(|e| anyhow::anyhow!("Respuesta no válida del servidor: {e}"))?;
    let mut names: Vec<String> = match tipo {
        "ollama" => data["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["name"].as_str().or(m["model"].as_str()).map(String::from)).collect())
            .unwrap_or_default(),
        _ => data["data"]
            .as_array()
            .or(data["models"].as_array())
            .map(|a| a.iter().filter_map(|m| m["id"].as_str().or(m["name"].as_str()).map(String::from)).collect())
            .unwrap_or_default(),
    };
    names.sort();
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_image() {
        let r = ToolResult::from_payload("1", "ver_camara", json!({"ok": true, "_imagen": {"mime": "image/png", "base64": "AAA"}}));
        assert!(r.payload.get("_imagen").is_none());
        assert_eq!(r.image.as_ref().unwrap().mime, "image/png");
        assert!(!r.is_error);
        let r = ToolResult::from_payload("1", "x", json!({"ok": false}));
        assert!(r.is_error);
    }

    #[test]
    fn failures() {
        assert_eq!(http_failure(401).code, "clave_rechazada");
        assert_eq!(http_failure(429).code, "sin_cupo");
        assert_eq!(http_failure(500).code, "red");
        assert_eq!(model_failure("API key not valid").code, "clave_rechazada");
        assert_eq!(model_failure("RESOURCE_EXHAUSTED").code, "sin_cupo");
    }
}
