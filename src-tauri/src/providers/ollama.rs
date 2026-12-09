//! Ollama (`/api/chat` en streaming NDJSON con herramientas) para "tu servidor".

use super::stream::{self, Lines};
use super::{http_failure, model_failure, Finish, ProviderError, Role, Step, TextSink, ToolCall, ToolResult, Turn};
use crate::tools::ToolDecl;
use serde_json::{json, Value};

/// Base `http://host:11434` sin `/api` ni `/v1`.
pub fn base_url(url: &str) -> String {
    let mut u = url.trim().trim_end_matches('/').to_string();
    if !u.contains("://") {
        u = format!("http://{u}");
    }
    for suffix in ["/api/chat", "/api", "/v1"] {
        if let Some(rest) = u.strip_suffix(suffix) {
            u = rest.trim_end_matches('/').to_string();
        }
    }
    u
}

fn net_error() -> ProviderError {
    ProviderError::new("servidor", "No pude conectar con tu servidor. Revisa la dirección y que esté encendido.")
}

fn failure(status: u16, body: &str) -> ProviderError {
    tracing::warn!("ollama http {status}: {}", super::clip_chars(body, 300));
    if status == 404 || body.to_lowercase().contains("not found") {
        return ProviderError::new("modelo", "Tu servidor no tiene ese modelo. Revisa el nombre en Ajustes.");
    }
    http_failure(status)
}

fn request(base: &str, key: &str, body: &Value) -> reqwest::RequestBuilder {
    let mut r = crate::state::global().http().post(format!("{base}/api/chat")).json(body);
    if !key.is_empty() {
        r = r.bearer_auth(key);
    }
    r
}

pub struct Session {
    base: String,
    key: String,
    model: String,
    messages: Vec<Value>,
    tools: Vec<Value>,
}

impl Session {
    pub fn new(url: &str, key: &str, model: &str, system: String, turns: &[Turn], tools: &[ToolDecl]) -> Self {
        let mut messages = vec![json!({"role": "system", "content": system})];
        for t in turns {
            messages.push(json!({"role": if t.role == Role::Assistant { "assistant" } else { "user" }, "content": t.text}));
        }
        Self {
            base: base_url(url),
            key: key.trim().into(),
            model: model.trim().into(),
            messages,
            tools: super::openai::tools_json(tools),
        }
    }

    pub async fn step(&mut self, sink: TextSink<'_>) -> Result<Step, ProviderError> {
        let mut body = json!({
            "model": self.model,
            "messages": self.messages,
            "stream": true,
            "options": {"temperature": 0.4},
        });
        if !self.tools.is_empty() {
            body["tools"] = Value::Array(self.tools.clone());
        }
        let resp = stream::send(|| request(&self.base, &self.key, &body), &net_error()).await?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            return Err(failure(status, &stream::error_body(resp).await));
        }
        let mut lines = Lines::new(resp, net_error());
        let mut text = String::new();
        let mut raw_calls: Vec<Value> = Vec::new();
        while let Some(line) = lines.next().await? {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(line) else { continue };
            if let Some(err) = chunk["error"].as_str() {
                tracing::warn!("ollama: {err}");
                return Err(if err.to_lowercase().contains("not found") { failure(404, err) } else { model_failure(err) });
            }
            let message = &chunk["message"];
            if let Some(piece) = message["content"].as_str() {
                if !piece.is_empty() {
                    text.push_str(piece);
                    sink(piece);
                }
            }
            if let Some(calls) = message["tool_calls"].as_array() {
                raw_calls.extend(calls.iter().cloned());
            }
            if chunk["done"].as_bool().unwrap_or(false) {
                break;
            }
        }
        if raw_calls.is_empty() {
            return Ok(Step { text, calls: vec![], finish: Finish::Done });
        }
        let mut calls = Vec::new();
        let mut wire = Vec::new();
        for (i, c) in raw_calls.iter().enumerate() {
            let f = &c["function"];
            let name = f["name"].as_str().unwrap_or("").to_string();
            let args = match &f["arguments"] {
                Value::Object(m) => Value::Object(m.clone()),
                Value::String(s) => match serde_json::from_str::<Value>(s) {
                    Ok(Value::Object(m)) => Value::Object(m),
                    _ => json!({}),
                },
                _ => json!({}),
            };
            let id = c["id"].as_str().map(String::from).unwrap_or_else(|| format!("call_{i}"));
            wire.push(json!({"function": {"name": name, "arguments": args}}));
            calls.push(ToolCall { id, name, args, invalid: None });
        }
        self.messages.push(json!({"role": "assistant", "content": text, "tool_calls": wire}));
        Ok(Step { text, calls, finish: Finish::Tools })
    }

    pub fn add_results(&mut self, results: Vec<ToolResult>) {
        let mut images = Vec::new();
        for r in &results {
            self.messages.push(json!({"role": "tool", "tool_name": r.name, "content": r.payload_text(12000)}));
            if let Some(img) = &r.image {
                images.push((r.image_caption(), img.data.clone()));
            }
        }
        for (caption, data) in images {
            self.messages.push(json!({"role": "user", "content": caption, "images": [data]}));
        }
    }
}

pub async fn complete(url: &str, key: &str, model: &str, system: &str, prompt: &str) -> Result<String, ProviderError> {
    let base = base_url(url);
    let mut messages = Vec::new();
    if !system.trim().is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    messages.push(json!({"role": "user", "content": prompt}));
    let body = json!({"model": model.trim(), "messages": messages, "stream": false, "options": {"temperature": 0.2}});
    let resp = stream::send(|| request(&base, key.trim(), &body).timeout(std::time::Duration::from_secs(180)), &net_error()).await?;
    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        return Err(failure(status, &stream::error_body(resp).await));
    }
    let data: Value = resp.json().await.map_err(|_| net_error())?;
    Ok(data["message"]["content"].as_str().unwrap_or("").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bases() {
        assert_eq!(base_url("192.168.1.10:11434"), "http://192.168.1.10:11434");
        assert_eq!(base_url("http://h:11434/api/"), "http://h:11434");
    }
}
