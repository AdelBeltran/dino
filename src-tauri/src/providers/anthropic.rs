//! Claude (Anthropic) por HTTP directo: `POST /v1/messages` en streaming con herramientas.
//! También sirve para "tu servidor" tipo anthropic (proxy / gateway) con otra URL base.

use super::stream::{self, Lines};
use super::{http_failure, Finish, ProviderError, Role, Step, TextSink, ToolCall, ToolResult, Turn, TEXT_BAD_KEY, TEXT_BUSY, TEXT_MODEL, TEXT_QUOTA};
use crate::tools::ToolDecl;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub const ANTHROPIC_URL: &str = "https://api.anthropic.com/v1/messages";
pub const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Modelos con respaldo del lado del servidor (`fallbacks: "default"`) si el clasificador declina.
const FALLBACK_MODELS: &[&str] = &["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-2"];
const MAX_TOKENS: u32 = 64000;
const CONTINUE_NOTE: &str = "Sigue exactamente donde te quedaste, sin repetir lo que ya escribiste.";

/// Base `https://host[:puerto][/ruta]` sin `/v1` ni `/v1/messages`.
pub fn base_url(url: &str) -> String {
    let mut u = url.trim().trim_end_matches('/').to_string();
    if !u.contains("://") {
        u = format!("http://{u}");
    }
    for suffix in ["/messages", "/v1"] {
        if let Some(rest) = u.strip_suffix(suffix) {
            u = rest.trim_end_matches('/').to_string();
        }
    }
    u
}

pub fn messages_url(url: &str) -> String {
    format!("{}/v1/messages", base_url(url))
}

fn failure(status: u16, body: &str) -> ProviderError {
    tracing::warn!("anthropic http {status}: {}", super::clip_chars(body, 400));
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let kind = parsed["error"]["type"].as_str().unwrap_or("");
    let message = parsed["error"]["message"].as_str().unwrap_or("").to_lowercase();
    by_kind(kind, &message).unwrap_or_else(|| match status {
        413 => ProviderError::new("largo", "La conversación quedó demasiado larga. Empieza una charla nueva."),
        _ => http_failure(status),
    })
}

fn by_kind(kind: &str, message: &str) -> Option<ProviderError> {
    if message.contains("credit balance") {
        return Some(ProviderError::new("sin_saldo", "Tu cuenta de Claude no tiene saldo. Revísala en la consola de Anthropic."));
    }
    Some(match kind {
        "authentication_error" | "permission_error" => ProviderError::new("clave_rechazada", TEXT_BAD_KEY),
        "not_found_error" => ProviderError::new("modelo", TEXT_MODEL),
        "rate_limit_error" => ProviderError::new("sin_cupo", TEXT_QUOTA),
        "overloaded_error" => ProviderError::new("saturado", TEXT_BUSY),
        "request_too_large" => ProviderError::new("largo", "La conversación quedó demasiado larga. Empieza una charla nueva."),
        "api_error" => ProviderError::net(),
        _ => return None,
    })
}

/// Historial en formato de mensajes: empieza por `user` y une turnos seguidos del mismo rol.
fn history(turns: &[Turn]) -> Vec<Value> {
    let mut out: Vec<(Role, String)> = Vec::new();
    for t in turns {
        if out.is_empty() && t.role == Role::Assistant {
            continue;
        }
        match out.last_mut() {
            Some((role, text)) if *role == t.role => {
                text.push_str("\n\n");
                text.push_str(&t.text);
            }
            _ => out.push((t.role, t.text.clone())),
        }
    }
    out.into_iter()
        .map(|(role, text)| json!({"role": if role == Role::Assistant { "assistant" } else { "user" }, "content": text}))
        .collect()
}

/// Qué campos opcionales mandar; se apagan si el servidor responde 400 por ellos.
#[derive(Clone, Copy)]
struct Opts {
    fallbacks: bool,
    effort: bool,
    eager: bool,
    cache: bool,
}

impl Opts {
    fn for_model(model: &str) -> Self {
        Self { fallbacks: FALLBACK_MODELS.contains(&model), effort: true, eager: true, cache: true }
    }

    /// Apaga lo que el 400 menciona. `true` si cambió algo y vale la pena reintentar.
    fn downgrade(&mut self, body: &str) -> bool {
        let lowered = body.to_lowercase();
        if self.fallbacks && (lowered.contains("fallback") || lowered.contains("anthropic-beta")) {
            self.fallbacks = false;
            return true;
        }
        if self.eager && lowered.contains("eager_input_streaming") {
            self.eager = false;
            return true;
        }
        if self.effort && (lowered.contains("output_config") || lowered.contains("effort")) {
            self.effort = false;
            return true;
        }
        if self.cache && lowered.contains("cache_control") {
            self.cache = false;
            return true;
        }
        false
    }
}

struct Client {
    url: String,
    key: String,
    model: String,
    system: String,
    effort: &'static str,
    opts: Opts,
}

impl Client {
    fn body(&self, messages: &[Value], tools: &[ToolDecl], streaming: bool, max_tokens: u32) -> Value {
        let mut body = Map::new();
        body.insert("model".into(), json!(self.model));
        body.insert("max_tokens".into(), json!(max_tokens));
        if !self.system.trim().is_empty() {
            let mut block = json!({"type": "text", "text": self.system});
            if self.opts.cache {
                block["cache_control"] = json!({"type": "ephemeral"});
            }
            body.insert("system".into(), json!([block]));
        }
        body.insert("messages".into(), Value::Array(messages.to_vec()));
        if !tools.is_empty() {
            let tools: Vec<Value> = tools
                .iter()
                .map(|t| {
                    let mut v = json!({"name": t.name, "description": t.description, "input_schema": t.parameters});
                    if self.opts.eager && streaming {
                        v["eager_input_streaming"] = json!(true);
                    }
                    v
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
            body.insert("tool_choice".into(), json!({"type": "auto"}));
        }
        if self.opts.effort {
            body.insert("output_config".into(), json!({"effort": self.effort}));
        }
        if self.opts.fallbacks {
            body.insert("fallbacks".into(), json!("default"));
        }
        if streaming {
            body.insert("stream".into(), json!(true));
        }
        Value::Object(body)
    }

    fn request(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut r = crate::state::global()
            .http()
            .post(&self.url)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .json(body);
        if !self.key.is_empty() {
            r = r.header("x-api-key", &self.key);
        }
        if self.opts.fallbacks {
            r = r.header("anthropic-beta", FALLBACK_BETA);
        }
        r
    }

    /// Envía; ante un 400 por un campo opcional lo quita y reintenta.
    async fn send(&mut self, messages: &[Value], tools: &[ToolDecl], streaming: bool, max_tokens: u32, timeout: Option<u64>) -> Result<reqwest::Response, ProviderError> {
        loop {
            let body = self.body(messages, tools, streaming, max_tokens);
            let resp = stream::send(
                || {
                    let r = self.request(&body);
                    match timeout {
                        Some(t) => r.timeout(std::time::Duration::from_secs(t)),
                        None => r,
                    }
                },
                &ProviderError::net(),
            )
            .await?;
            let status = resp.status().as_u16();
            if resp.status().is_success() {
                return Ok(resp);
            }
            let text = stream::error_body(resp).await;
            if status == 400 && self.opts.downgrade(&text) {
                tracing::info!("anthropic: reintento sin un campo opcional");
                continue;
            }
            return Err(failure(status, &text));
        }
    }
}

pub struct Session {
    client: Client,
    messages: Vec<Value>,
    tools: Vec<ToolDecl>,
}

/// Quita lo que no se puede devolver: bloques de texto vacíos y, si hubo un respaldo a mitad de
/// respuesta, el razonamiento y las herramientas del modelo que declinó (antes del último `fallback`).
fn echo_blocks(blocks: Vec<Value>) -> Vec<Value> {
    let boundary = blocks.iter().rposition(|b| b["type"] == "fallback");
    blocks
        .into_iter()
        .enumerate()
        .filter(|(i, b)| {
            let kind = b["type"].as_str().unwrap_or("");
            if kind == "text" && b["text"].as_str().map(|t| t.is_empty()).unwrap_or(true) {
                return false;
            }
            match boundary {
                Some(at) if *i < at => kind == "text",
                _ => true,
            }
        })
        .map(|(_, b)| b)
        .collect()
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub fn new(url: &str, key: &str, model: &str, system: String, turns: &[Turn], tools: &[ToolDecl], effort: &'static str) -> Self {
        let model = if model.trim().is_empty() { crate::settings::DEFAULT_ANTHROPIC_MODEL } else { model.trim() };
        Self {
            client: Client { url: url.into(), key: key.trim().into(), model: model.into(), system, effort, opts: Opts::for_model(model) },
            messages: history(turns),
            tools: tools.to_vec(),
        }
    }

    pub async fn step(&mut self, sink: TextSink<'_>) -> Result<Step, ProviderError> {
        let resp = self.client.send(&self.messages, &self.tools, true, MAX_TOKENS, None).await?;
        let mut lines = Lines::new(resp, ProviderError::net());
        let mut blocks: Vec<Option<Value>> = Vec::new();
        let mut partial: HashMap<usize, String> = HashMap::new();
        let mut invalid: HashMap<String, String> = HashMap::new();
        let mut text = String::new();
        let mut stop_reason: Option<String> = None;
        let mut finished = false;
        while let Some(line) = lines.next().await? {
            let Some(data) = stream::sse_data(&line) else { continue };
            let Ok(event) = serde_json::from_str::<Value>(data) else { continue };
            match event["type"].as_str().unwrap_or("") {
                "content_block_start" => {
                    let index = event["index"].as_u64().unwrap_or(0) as usize;
                    if blocks.len() <= index {
                        blocks.resize(index + 1, None);
                    }
                    let mut block = event["content_block"].clone();
                    if block["type"] == "tool_use" {
                        partial.insert(index, String::new());
                        if !block["input"].is_object() {
                            block["input"] = json!({});
                        }
                    }
                    blocks[index] = Some(block);
                }
                "content_block_delta" => {
                    let index = event["index"].as_u64().unwrap_or(0) as usize;
                    let delta = &event["delta"];
                    let Some(Some(block)) = blocks.get_mut(index) else { continue };
                    match delta["type"].as_str().unwrap_or("") {
                        "text_delta" => {
                            let piece = delta["text"].as_str().unwrap_or("");
                            if !piece.is_empty() {
                                let cur = block["text"].as_str().unwrap_or("").to_string();
                                block["text"] = json!(cur + piece);
                                text.push_str(piece);
                                sink(piece);
                            }
                        }
                        "input_json_delta" => {
                            partial.entry(index).or_default().push_str(delta["partial_json"].as_str().unwrap_or(""));
                        }
                        "thinking_delta" => {
                            let cur = block["thinking"].as_str().unwrap_or("").to_string();
                            block["thinking"] = json!(cur + delta["thinking"].as_str().unwrap_or(""));
                        }
                        "signature_delta" => {
                            let cur = block["signature"].as_str().unwrap_or("").to_string();
                            block["signature"] = json!(cur + delta["signature"].as_str().unwrap_or(""));
                        }
                        _ => {}
                    }
                }
                "content_block_stop" => {
                    let index = event["index"].as_u64().unwrap_or(0) as usize;
                    if let (Some(raw), Some(Some(block))) = (partial.remove(&index), blocks.get_mut(index)) {
                        let raw = raw.trim();
                        if raw.is_empty() {
                            block["input"] = json!({});
                        } else {
                            match serde_json::from_str::<Value>(raw) {
                                Ok(Value::Object(m)) => block["input"] = Value::Object(m),
                                Ok(_) => {
                                    block["input"] = json!({});
                                    invalid.insert(block["id"].as_str().unwrap_or("").to_string(), "La entrada de la herramienta no era un objeto JSON.".into());
                                }
                                Err(e) => {
                                    block["input"] = json!({});
                                    invalid.insert(block["id"].as_str().unwrap_or("").to_string(), format!("El JSON de entrada de la herramienta no era válido ({e}). Vuelve a llamarla con un objeto JSON correcto."));
                                }
                            }
                        }
                    }
                }
                "message_delta" => {
                    if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                        stop_reason = Some(reason.to_string());
                    }
                }
                "message_stop" => {
                    finished = true;
                    break;
                }
                "error" => {
                    let kind = event["error"]["type"].as_str().unwrap_or("");
                    let message = event["error"]["message"].as_str().unwrap_or("").to_lowercase();
                    tracing::warn!("anthropic stream error: {kind} {message}");
                    return Err(by_kind(kind, &message).unwrap_or_else(ProviderError::net));
                }
                _ => {}
            }
        }
        if !finished && stop_reason.is_none() {
            return Err(ProviderError::net());
        }
        // Un tool_use que quedó abierto (corte) no se puede devolver.
        for (index, _) in partial {
            if let Some(Some(block)) = blocks.get_mut(index) {
                block["input"] = json!({});
                invalid.insert(block["id"].as_str().unwrap_or("").to_string(), "La llamada quedó cortada.".into());
            }
        }
        let content = echo_blocks(blocks.into_iter().flatten().collect());
        let calls: Vec<ToolCall> = content
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| {
                let id = b["id"].as_str().unwrap_or("").to_string();
                ToolCall { invalid: invalid.get(&id).cloned(), id, name: b["name"].as_str().unwrap_or("").to_string(), args: b["input"].clone() }
            })
            .collect();
        match stop_reason.as_deref().unwrap_or("end_turn") {
            "refusal" => Ok(Step { text, calls: vec![], finish: Finish::Refusal }),
            "pause_turn" => {
                if content.is_empty() {
                    return Ok(Step { text, calls: vec![], finish: Finish::Done });
                }
                self.messages.push(json!({"role": "assistant", "content": content}));
                Ok(Step { text, calls: vec![], finish: Finish::Continue })
            }
            "max_tokens" | "model_context_window_exceeded" => {
                let mut kept: Vec<Value> = content.into_iter().filter(|b| b["type"] != "tool_use").collect();
                while kept.last().map(|b| b["type"] != "text").unwrap_or(false) {
                    kept.pop();
                }
                if kept.is_empty() || stop_reason.as_deref() == Some("model_context_window_exceeded") {
                    return Ok(Step { text, calls: vec![], finish: Finish::TooLong });
                }
                self.messages.push(json!({"role": "assistant", "content": kept}));
                self.messages.push(json!({"role": "user", "content": CONTINUE_NOTE}));
                Ok(Step { text, calls: vec![], finish: Finish::Continue })
            }
            _ if !calls.is_empty() => {
                // Todo el contenido (razonamiento con firma incluido) va antes de los resultados.
                self.messages.push(json!({"role": "assistant", "content": content}));
                Ok(Step { text, calls, finish: Finish::Tools })
            }
            _ => Ok(Step { text, calls: vec![], finish: Finish::Done }),
        }
    }

    /// Todos los resultados de un turno van en un solo mensaje `user`.
    pub fn add_results(&mut self, results: Vec<ToolResult>) {
        let blocks: Vec<Value> = results
            .iter()
            .map(|r| {
                let mut content = vec![json!({"type": "text", "text": r.payload_text(60000)})];
                if let Some(img) = &r.image {
                    content.push(json!({"type": "image", "source": {"type": "base64", "media_type": img.mime, "data": img.data}}));
                }
                let mut block = json!({"type": "tool_result", "tool_use_id": r.id, "content": content});
                if r.is_error {
                    block["is_error"] = json!(true);
                }
                block
            })
            .collect();
        self.messages.push(json!({"role": "user", "content": blocks}));
    }
}

/// Completa un texto sin herramientas (esfuerzo bajo para que sea rápido).
pub async fn complete(url: &str, key: &str, model: &str, system: &str, prompt: &str) -> Result<String, ProviderError> {
    let model = if model.trim().is_empty() { crate::settings::DEFAULT_ANTHROPIC_MODEL } else { model.trim() };
    let mut client = Client { url: url.into(), key: key.trim().into(), model: model.into(), system: system.into(), effort: "low", opts: Opts::for_model(model) };
    let messages = vec![json!({"role": "user", "content": prompt})];
    let resp = client.send(&messages, &[], false, 16000, Some(180)).await?;
    let data: Value = resp.json().await.map_err(|_| ProviderError::net())?;
    if data["stop_reason"] == "refusal" {
        return Err(ProviderError::new("rechazo", "Claude no quiso responder a eso."));
    }
    let text = data["content"]
        .as_array()
        .map(|blocks| blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>())
        .unwrap_or_default();
    Ok(text.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(messages_url("https://gw.example.com/"), "https://gw.example.com/v1/messages");
        assert_eq!(messages_url("https://gw.example.com/v1"), "https://gw.example.com/v1/messages");
        assert_eq!(messages_url("https://gw.example.com/v1/messages"), "https://gw.example.com/v1/messages");
    }

    #[test]
    fn history_starts_with_user_and_merges() {
        let turns = vec![
            Turn { role: Role::Assistant, text: "hola".into() },
            Turn { role: Role::User, text: "a".into() },
            Turn { role: Role::User, text: "b".into() },
        ];
        let h = history(&turns);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0]["content"], "a\n\nb");
    }

    #[test]
    fn echo_drops_before_fallback() {
        let blocks = vec![
            json!({"type": "thinking", "thinking": "", "signature": "s"}),
            json!({"type": "text", "text": "parcial"}),
            json!({"type": "tool_use", "id": "x", "name": "f", "input": {}}),
            json!({"type": "fallback", "from": {"model": "a"}, "to": {"model": "b"}}),
            json!({"type": "thinking", "thinking": "", "signature": "t"}),
            json!({"type": "text", "text": ""}),
            json!({"type": "tool_use", "id": "y", "name": "f", "input": {}}),
        ];
        let out = echo_blocks(blocks);
        let kinds: Vec<&str> = out.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, vec!["text", "fallback", "thinking", "tool_use"]);
    }

    #[test]
    fn downgrade_order() {
        let mut o = Opts::for_model("claude-opus-5-5");
        assert!(o.fallbacks);
        assert!(o.downgrade("unknown field: fallbacks"));
        assert!(!o.fallbacks);
        assert!(!o.downgrade("something else"));
    }
}
