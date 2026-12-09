//! Google Gemini por la API REST (`streamGenerateContent?alt=sse`) con function calling.
//! Mismo comportamiento que el código de google-genai de Python (open_stream/pull_stream/run_turn).

use super::stream::{self, Lines};
use super::{model_failure, Finish, ProviderError, Role, Step, TextSink, ToolCall, ToolResult, Turn, TEXT_BAD_KEY};
use crate::tools::ToolDecl;
use serde_json::{json, Value};

const BASE: &str = "https://generativelanguage.googleapis.com/v1beta/models";

fn failure(status: u16, body: &str) -> ProviderError {
    tracing::warn!("gemini http {status}: {}", super::clip_chars(body, 300));
    let lowered = body.to_lowercase();
    match status {
        401 | 403 => ProviderError::new("clave_rechazada", TEXT_BAD_KEY),
        429 => model_failure("429"),
        404 => model_failure("404"),
        400 if lowered.contains("api key") || lowered.contains("api_key") => ProviderError::new("clave_rechazada", TEXT_BAD_KEY),
        _ => model_failure(body),
    }
}

fn request(key: &str, url: &str, body: &Value) -> reqwest::RequestBuilder {
    crate::state::global().http().post(url).header("x-goog-api-key", key).json(body)
}

pub struct Session {
    key: String,
    model: String,
    system: String,
    contents: Vec<Value>,
    tools: Vec<Value>,
}

impl Session {
    pub fn new(key: &str, model: &str, system: String, turns: &[Turn], tools: &[ToolDecl]) -> Self {
        let contents = turns
            .iter()
            .map(|t| json!({"role": if t.role == Role::Assistant { "model" } else { "user" }, "parts": [{"text": t.text}]}))
            .collect();
        let tools = tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parametersJsonSchema": t.parameters}))
            .collect();
        Self { key: key.into(), model: model.into(), system, contents, tools }
    }

    fn body(&self) -> Value {
        let mut body = json!({
            "contents": self.contents,
            "systemInstruction": {"parts": [{"text": self.system}]},
            "generationConfig": {"temperature": 0.4, "thinkingConfig": {"includeThoughts": false}},
        });
        if !self.tools.is_empty() {
            body["tools"] = json!([{"functionDeclarations": self.tools}]);
        }
        body
    }

    pub async fn step(&mut self, sink: TextSink<'_>) -> Result<Step, ProviderError> {
        let url = format!("{BASE}/{}:streamGenerateContent?alt=sse", self.model);
        let body = self.body();
        let resp = stream::send(|| request(&self.key, &url, &body), &ProviderError::net()).await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            return Err(failure(status, &stream::error_body(resp).await));
        }
        let mut lines = Lines::new(resp, ProviderError::net());
        let mut parts: Vec<Value> = Vec::new();
        let mut text = String::new();
        while let Some(line) = lines.next().await? {
            let Some(data) = stream::sse_data(&line) else { continue };
            let Ok(chunk) = serde_json::from_str::<Value>(data) else { continue };
            if let Some(err) = chunk.get("error") {
                let msg = err["message"].as_str().map(String::from).unwrap_or_else(|| err.to_string());
                let status = err["status"].as_str().unwrap_or("");
                return Err(model_failure(&format!("{status} {msg}")));
            }
            let Some(chunk_parts) = chunk["candidates"][0]["content"]["parts"].as_array() else { continue };
            for part in chunk_parts {
                let thought = part["thought"].as_bool().unwrap_or(false);
                if !thought && part.get("functionCall").is_none() {
                    if let Some(piece) = part["text"].as_str() {
                        if !piece.is_empty() {
                            text.push_str(piece);
                            sink(piece);
                        }
                    }
                }
                parts.push(part.clone());
            }
        }
        let calls: Vec<ToolCall> = parts
            .iter()
            .filter_map(|p| p.get("functionCall"))
            .filter(|c| c["name"].as_str().map(|n| !n.is_empty()).unwrap_or(false))
            .map(|c| ToolCall {
                id: c["id"].as_str().unwrap_or("").to_string(),
                name: c["name"].as_str().unwrap_or("").to_string(),
                args: if c["args"].is_object() { c["args"].clone() } else { json!({}) },
                invalid: None,
            })
            .collect();
        if calls.is_empty() {
            return Ok(Step { text, calls, finish: Finish::Done });
        }
        // Se devuelven las partes tal cual (con thoughtSignature) para que el modelo siga su razonamiento.
        self.contents.push(json!({"role": "model", "parts": parts}));
        Ok(Step { text, calls, finish: Finish::Tools })
    }

    pub fn add_results(&mut self, results: Vec<ToolResult>) {
        let parts: Vec<Value> = results
            .into_iter()
            .map(|r| {
                let response = if r.payload.is_object() { r.payload } else { json!({"result": r.payload}) };
                let mut fr = json!({"name": r.name, "response": response});
                if !r.id.is_empty() {
                    fr["id"] = json!(r.id);
                }
                if let Some(img) = r.image {
                    fr["parts"] = json!([{"inlineData": {"mimeType": img.mime, "data": img.data}}]);
                }
                json!({"functionResponse": fr})
            })
            .collect();
        self.contents.push(json!({"role": "user", "parts": parts}));
    }
}

/// Completa un texto sin herramientas (temperatura 0.2, como `complete_text` de Python).
pub async fn complete(key: &str, model: &str, system: &str, prompt: &str) -> Result<String, ProviderError> {
    let url = format!("{BASE}/{model}:generateContent");
    let mut body = json!({
        "contents": [{"role": "user", "parts": [{"text": prompt}]}],
        "generationConfig": {"temperature": 0.2},
    });
    if !system.trim().is_empty() {
        body["systemInstruction"] = json!({"parts": [{"text": system}]});
    }
    let resp = stream::send(|| request(key, &url, &body).timeout(std::time::Duration::from_secs(120)), &ProviderError::net()).await?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        return Err(failure(status, &stream::error_body(resp).await));
    }
    let data: Value = resp.json().await.map_err(|_| ProviderError::net())?;
    let text = data["candidates"][0]["content"]["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|p| !p["thought"].as_bool().unwrap_or(false))
                .filter_map(|p| p["text"].as_str())
                .collect::<String>()
        })
        .unwrap_or_default();
    Ok(text.trim().to_string())
}
