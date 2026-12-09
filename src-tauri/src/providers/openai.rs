//! API compatible con OpenAI (`/v1/chat/completions` en streaming con herramientas).
//! La usan: OpenAI en la nube, "tu servidor" tipo openai (LM Studio, vLLM, llama.cpp, LocalAI,
//! OpenRouter…) y el modelo local (llama-server). Port de openai_request/openai_chunks/
//! absorb_tool_call/openai_history/run_openai_turn.

use super::stream::{self, Lines};
use super::{clip_chars, http_failure, model_failure, Finish, ProviderError, Role, Step, TextSink, ToolCall, ToolResult, Turn};
use crate::tools::ToolDecl;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    Cloud,
    Server,
    Local,
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    /// URL completa de chat/completions.
    pub url: String,
    pub key: String,
    pub flavor: Flavor,
}

/// Normaliza la dirección de un servidor compatible con OpenAI a su base `/v1`
/// (acepta `host:puerto`, `.../v1`, `.../v1/chat/completions`, `.../api/v1`…).
pub fn v1_base(url: &str) -> String {
    let mut u = url.trim().trim_end_matches('/').to_string();
    if !u.contains("://") {
        u = format!("http://{u}");
    }
    for suffix in ["/chat/completions", "/completions", "/models"] {
        if let Some(rest) = u.strip_suffix(suffix) {
            u = rest.trim_end_matches('/').to_string();
        }
    }
    let last = u.rsplit('/').next().unwrap_or("");
    let versioned = last.len() >= 2 && last.starts_with('v') && last[1..2].chars().all(|c| c.is_ascii_digit());
    if versioned && u.matches('/').count() > 2 {
        u
    } else {
        format!("{u}/v1")
    }
}

impl Endpoint {
    pub fn cloud(key: &str) -> Self {
        Self { url: "https://api.openai.com/v1/chat/completions".into(), key: key.into(), flavor: Flavor::Cloud }
    }
    pub fn server(url: &str, key: &str) -> Self {
        Self { url: format!("{}/chat/completions", v1_base(url)), key: key.trim().into(), flavor: Flavor::Server }
    }
    /// Arranca (si hace falta) llama-server con el modelo elegido.
    pub async fn local() -> Result<Self, ProviderError> {
        match crate::api::local_llm::ensure_running().await {
            Ok(base) => Ok(Self { url: format!("{}/chat/completions", base.trim_end_matches('/')), key: String::new(), flavor: Flavor::Local }),
            Err(e) => {
                tracing::warn!("motor local: {e}");
                Err(ProviderError::new("local_cargando", "El modelo local todavía se está cargando en memoria. Espera un momento."))
            }
        }
    }

    fn net_error(&self) -> ProviderError {
        match self.flavor {
            Flavor::Local => ProviderError::new("local", "El modelo local dejó de responder. Vuelve a elegirlo en Ajustes."),
            Flavor::Server => ProviderError::new("servidor", "No pude conectar con tu servidor. Revisa la dirección y que esté encendido."),
            Flavor::Cloud => ProviderError::net(),
        }
    }

    fn http_error(&self, status: u16, body: &str) -> ProviderError {
        tracing::warn!("chat/completions http {status}: {}", clip_chars(body, 300));
        match self.flavor {
            Flavor::Local => ProviderError::new("local", "El modelo local no pudo responder esta vez."),
            Flavor::Server if status == 404 => ProviderError::new("modelo", "Tu servidor no tiene ese modelo. Revisa el nombre en Ajustes."),
            _ => http_failure(status),
        }
    }

    fn request(&self, payload: &Value) -> reqwest::RequestBuilder {
        let mut r = crate::state::global().http().post(&self.url).json(payload);
        if !self.key.is_empty() {
            r = r.bearer_auth(&self.key);
        }
        r
    }

    /// Manda el payload y devuelve la respuesta con estado 2xx o el error traducido.
    async fn post(&self, payload: &Value, timeout: Option<std::time::Duration>) -> Result<reqwest::Response, ProviderError> {
        let payload = if self.flavor == Flavor::Cloud { cloud_payload(payload.clone()) } else { payload.clone() };
        let resp = stream::send(
            || {
                let r = self.request(&payload);
                match timeout {
                    Some(t) => r.timeout(t),
                    None => r,
                }
            },
            &self.net_error(),
        )
        .await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = stream::error_body(resp).await;
            return Err(self.http_error(status, &body));
        }
        Ok(resp)
    }
}

/// Ajustes de OpenAI en la nube para la familia gpt-5 / gpt-6 (como `openai_cloud_payload`).
pub fn cloud_payload(mut payload: Value) -> Value {
    let model = payload["model"].as_str().unwrap_or("").to_string();
    if !(model.starts_with("gpt-5") || model.starts_with("gpt-6")) {
        return payload;
    }
    if let Some(obj) = payload.as_object_mut() {
        obj.remove("temperature");
        // Sol 6.1 y Astra no aceptan herramientas en chat/completions: ni con none ni con low.
        if model == "gpt-6.1-sol" || model == "gpt-6-astra" {
            obj.remove("tools");
            obj.remove("tool_choice");
            obj.insert("reasoning_effort".into(), json!("low"));
        } else if !obj.contains_key("reasoning_effort") {
            obj.insert("reasoning_effort".into(), json!("none"));
        }
    }
    payload
}

pub fn tools_json(tools: &[ToolDecl]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
        .collect()
}

/// Historial en formato OpenAI con el mensaje de sistema al principio (como `openai_history`).
pub fn history(system: &str, turns: &[Turn]) -> Vec<Value> {
    let mut messages = vec![json!({"role": "system", "content": system})];
    for t in turns {
        let role = if t.role == Role::Assistant { "assistant" } else { "user" };
        messages.push(json!({"role": role, "content": t.text}));
    }
    messages
}

#[derive(Default)]
struct Slot {
    id: String,
    name: String,
    arguments: String,
}

fn absorb_tool_calls(slots: &mut BTreeMap<i64, Slot>, raw: Option<&Value>) {
    let Some(calls) = raw.and_then(|v| v.as_array()) else { return };
    for (pos, call) in calls.iter().enumerate() {
        let index = call["index"].as_i64().unwrap_or(pos as i64);
        let slot = slots.entry(index).or_default();
        if let Some(id) = call["id"].as_str() {
            if !id.is_empty() {
                slot.id = id.into();
            }
        }
        let f = &call["function"];
        if let Some(name) = f["name"].as_str() {
            if !name.is_empty() {
                slot.name = name.into();
            }
        }
        match &f["arguments"] {
            Value::String(s) => slot.arguments.push_str(s),
            Value::Object(_) => slot.arguments = f["arguments"].to_string(),
            _ => {}
        }
    }
}

pub struct Session {
    endpoint: Endpoint,
    model: String,
    messages: Vec<Value>,
    tools: Vec<Value>,
    steps: usize,
}

impl Session {
    pub fn new(endpoint: Endpoint, model: &str, system: String, turns: &[Turn], tools: &[ToolDecl]) -> Self {
        Self { endpoint, model: model.into(), messages: history(&system, turns), tools: tools_json(tools), steps: 0 }
    }

    pub async fn step(&mut self, sink: TextSink<'_>) -> Result<Step, ProviderError> {
        let step = self.steps;
        self.steps += 1;
        let mut payload = json!({
            "model": self.model,
            "temperature": 0.4,
            "stream": true,
            "messages": self.messages,
        });
        if !self.tools.is_empty() {
            payload["tools"] = Value::Array(self.tools.clone());
        }
        let resp = self.endpoint.post(&payload, None).await?;
        let mut lines = Lines::new(resp, self.endpoint.net_error());
        let mut text = String::new();
        let mut slots: BTreeMap<i64, Slot> = BTreeMap::new();
        while let Some(line) = lines.next().await? {
            let Some(data) = stream::sse_data(&line) else { continue };
            if data == "[DONE]" {
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else { continue };
            if let Some(err) = chunk.get("error") {
                let msg = err["message"].as_str().map(String::from).unwrap_or_else(|| err.to_string());
                tracing::warn!("chat/completions error: {msg}");
                return Err(if self.endpoint.flavor == Flavor::Local {
                    ProviderError::new("local", "El modelo local no pudo responder esta vez.")
                } else {
                    model_failure(&msg)
                });
            }
            let delta = &chunk["choices"][0]["delta"];
            if let Some(piece) = delta["content"].as_str() {
                if !piece.is_empty() {
                    text.push_str(piece);
                    sink(piece);
                }
            }
            absorb_tool_calls(&mut slots, delta.get("tool_calls"));
        }
        if slots.is_empty() {
            return Ok(Step { text, calls: vec![], finish: Finish::Done });
        }
        let mut calls = Vec::new();
        let mut wire = Vec::new();
        for (index, (_, slot)) in slots.into_iter().enumerate() {
            let id = if slot.id.is_empty() { format!("call_{step}_{index}") } else { slot.id };
            let raw = if slot.arguments.trim().is_empty() { "{}".to_string() } else { slot.arguments };
            let args = match serde_json::from_str::<Value>(&raw) {
                Ok(Value::Object(m)) => Value::Object(m),
                _ => json!({}),
            };
            wire.push(json!({"id": id, "type": "function", "function": {"name": slot.name, "arguments": raw}}));
            calls.push(ToolCall { id, name: slot.name, args, invalid: None });
        }
        self.messages.push(json!({
            "role": "assistant",
            "content": if text.is_empty() { Value::Null } else { Value::String(text.clone()) },
            "tool_calls": wire,
        }));
        Ok(Step { text, calls, finish: Finish::Tools })
    }

    pub fn add_results(&mut self, results: Vec<ToolResult>) {
        let mut images = Vec::new();
        for r in &results {
            self.messages.push(json!({"role": "tool", "tool_call_id": r.id, "content": r.payload_text(12000)}));
            if let Some(img) = &r.image {
                images.push((r.image_caption(), img.clone()));
            }
        }
        for (caption, img) in images {
            self.messages.push(json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": caption},
                    {"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", img.mime, img.data)}},
                ],
            }));
        }
    }
}

/// Completa un texto sin herramientas (como `openai_complete`, con sistema opcional).
pub async fn complete(endpoint: &Endpoint, model: &str, system: &str, prompt: &str) -> Result<String, ProviderError> {
    let mut messages = Vec::new();
    if !system.trim().is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    messages.push(json!({"role": "user", "content": prompt}));
    let payload = json!({"model": model, "temperature": 0.2, "messages": messages});
    let timeout = if endpoint.flavor == Flavor::Local { 180 } else { 90 };
    let resp = endpoint.post(&payload, Some(std::time::Duration::from_secs(timeout))).await?;
    let data: Value = resp.json().await.map_err(|_| endpoint.net_error())?;
    Ok(data["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string())
}

/// Petición sin streaming con el payload tal cual (p. ej. calentar la caché del motor local).
pub async fn raw(endpoint: &Endpoint, payload: &Value, timeout_secs: u64) -> Result<Value, ProviderError> {
    let resp = endpoint.post(payload, Some(std::time::Duration::from_secs(timeout_secs))).await?;
    resp.json().await.map_err(|_| endpoint.net_error())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases() {
        assert_eq!(v1_base("http://localhost:1234"), "http://localhost:1234/v1");
        assert_eq!(v1_base("http://localhost:1234/v1/"), "http://localhost:1234/v1");
        assert_eq!(v1_base("https://openrouter.ai/api/v1"), "https://openrouter.ai/api/v1");
        assert_eq!(v1_base("https://openrouter.ai/api"), "https://openrouter.ai/api/v1");
        assert_eq!(v1_base("192.168.1.5:8000/v1/chat/completions"), "http://192.168.1.5:8000/v1");
    }

    #[test]
    fn cloud_tweaks() {
        let p = cloud_payload(json!({"model": "gpt-6.1-sol", "temperature": 0.4, "tools": []}));
        assert!(p.get("tools").is_none() && p.get("temperature").is_none());
        assert_eq!(p["reasoning_effort"], "low");
        let p = cloud_payload(json!({"model": "gpt-5.6-luna", "temperature": 0.4}));
        assert_eq!(p["reasoning_effort"], "none");
    }

    #[test]
    fn absorbs_chunks() {
        let mut slots = BTreeMap::new();
        absorb_tool_calls(&mut slots, Some(&json!([{"index": 0, "id": "a", "function": {"name": "f", "arguments": "{\"x\""}}])));
        absorb_tool_calls(&mut slots, Some(&json!([{"index": 0, "function": {"arguments": ":1}"}}])));
        assert_eq!(slots[&0].arguments, "{\"x\":1}");
        assert_eq!(slots[&0].name, "f");
    }
}
