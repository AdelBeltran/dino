//! Visión con el proveedor activo (pantalla, imágenes y archivos): Gemini, OpenAI, Claude
//! (Anthropic) y "tu servidor" (OpenAI-compatible / Ollama / Anthropic). Llamadas HTTP directas.

use anyhow::{anyhow, bail, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const ANTHROPIC_VERSION: &str = "2026-10-21";
const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com";
/// Hasta aquí el archivo va dentro de la petición; más grande se sube a la API de archivos.
const GEMINI_INLINE: u64 = 18 * 1024 * 1024;

/// Imágenes que entienden OpenAI, Claude y los servidores compatibles.
pub const PORTABLE_IMAGES: &[&str] = &["image/jpeg", "image/png", "image/gif", "image/webp"];

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn http() -> &'static reqwest::Client {
    crate::state::global().http()
}

fn status_error(status: reqwest::StatusCode, body: &str) -> anyhow::Error {
    tracing::warn!("visión http {status}: {}", body.chars().take(300).collect::<String>());
    match status.as_u16() {
        401 | 403 => anyhow!("La clave no sirve o no tiene permiso para ver imágenes."),
        429 => anyhow!("El servicio está sin cupo en este momento. Espera un poco e inténtalo otra vez."),
        404 => anyhow!("No encontré un modelo compatible con esa clave."),
        _ => anyhow!("No pude hablar con el servicio. Revisa la conexión."),
    }
}

async fn post_json(req: reqwest::RequestBuilder, body: &Value, timeout: u64) -> Result<Value> {
    let resp = req
        .json(body)
        .timeout(Duration::from_secs(timeout))
        .send()
        .await
        .map_err(|_| anyhow!("No pude hablar con el servicio. Revisa la conexión."))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(status_error(status, &text));
    }
    serde_json::from_str(&text).map_err(|e| anyhow!("Respuesta inválida del servicio: {e}"))
}

fn gemini_text(data: &Value) -> String {
    data["candidates"][0]["content"]["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p["thought"] != Value::Bool(true))
                .filter_map(|p| p["text"].as_str())
                .collect::<String>()
        })
        .unwrap_or_default()
}

fn openai_text(data: &Value) -> String {
    match &data["choices"][0]["message"]["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
        _ => String::new(),
    }
}

fn anthropic_text(data: &Value) -> String {
    data["content"]
        .as_array()
        .map(|blocks| blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect())
        .unwrap_or_default()
}

/// Ajusta el payload para los modelos de OpenAI que no aceptan `temperature` (igual que Python).
pub fn openai_cloud_payload(mut payload: Value) -> Value {
    let model = payload["model"].as_str().unwrap_or("").to_string();
    if !(model.starts_with("gpt-5") || model.starts_with("gpt-6")) {
        return payload;
    }
    if let Some(obj) = payload.as_object_mut() {
        obj.remove("temperature");
        if model == "gpt-6.1-sol" || model == "gpt-6-astra" {
            obj.remove("tools");
            obj.remove("tool_choice");
            obj.insert("reasoning_effort".into(), json!("low"));
        } else {
            obj.entry("reasoning_effort").or_insert(json!("none"));
        }
    }
    payload
}

async fn gemini_generate(key: &str, parts: Value, json_mode: bool, temperature: f64, timeout: u64) -> Result<String> {
    let model = crate::settings::chat_model("gemini");
    let mut config = json!({"temperature": temperature});
    if json_mode {
        config["responseMimeType"] = json!("application/json");
    }
    let body = json!({"contents": [{"role": "user", "parts": parts}], "generationConfig": config});
    let url = format!("{GEMINI_BASE}/v1beta/models/{model}:generateContent");
    let data = post_json(http().post(url).header("x-goog-api-key", key), &body, timeout).await?;
    Ok(gemini_text(&data))
}

fn chat_completions_url(base: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.ends_with("/chat/completions") {
        b.to_string()
    } else if b.ends_with("/v1") || b.contains("/v1/") || b.ends_with("/openai") {
        format!("{b}/chat/completions")
    } else {
        format!("{b}/v1/chat/completions")
    }
}

fn messages_url(base: &str) -> String {
    let b = base.trim_end_matches('/');
    if b.ends_with("/messages") {
        b.to_string()
    } else if b.ends_with("/v1") {
        format!("{b}/messages")
    } else {
        format!("{b}/v1/messages")
    }
}

async fn openai_style(url: &str, key: &str, model: &str, prompt: &str, mime: &str, data: &[u8], json_mode: bool, cloud: bool) -> Result<String> {
    let mut payload = json!({
        "model": model,
        "temperature": 0.1,
        "messages": [{
            "role": "user",
            "content": [
                {"type": "text", "text": prompt},
                {"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{}", b64(data))}}
            ]
        }]
    });
    if json_mode && cloud {
        payload["response_format"] = json!({"type": "json_object"});
    }
    if cloud {
        payload = openai_cloud_payload(payload);
    }
    let mut req = http().post(url);
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let out = post_json(req, &payload, 90).await?;
    Ok(openai_text(&out))
}

async fn anthropic_style(url: &str, key: &str, model: &str, prompt: &str, mime: &str, data: &[u8]) -> Result<String> {
    let body = json!({
        "model": model,
        "max_tokens": 2048,
        "messages": [{
            "role": "user",
            "content": [
                {"type": "image", "source": {"type": "base64", "media_type": mime, "data": b64(data)}},
                {"type": "text", "text": prompt}
            ]
        }]
    });
    let mut req = http().post(url).header("anthropic-version", ANTHROPIC_VERSION);
    if !key.is_empty() {
        req = req.header("x-api-key", key);
    }
    let out = post_json(req, &body, 90).await?;
    Ok(anthropic_text(&out))
}

/// Pregunta al modelo activo sobre una imagen. `json_mode` pide la respuesta como JSON
/// cuando el proveedor lo permite.
pub async fn ask_image(prompt: &str, mime: &str, data: &[u8], json_mode: bool) -> Result<String> {
    let keys = crate::settings::read_keys();
    let (provider, key) = crate::settings::resolve_provider();
    match provider.as_str() {
        "local" => bail!("Con el modelo local no puedo ver la pantalla."),
        "gemini" => {
            let parts = json!([{"text": prompt}, {"inlineData": {"mimeType": mime, "data": b64(data)}}]);
            gemini_generate(&key, parts, json_mode, 0.1, 90).await
        }
        "openai" => {
            let model = crate::settings::chat_model("openai");
            openai_style("https://api.openai.com/v1/chat/completions", &key, &model, prompt, mime, data, json_mode, true).await
        }
        "anthropic" => {
            let model = crate::settings::chat_model("anthropic");
            anthropic_style("https://api.anthropic.com/v1/messages", &key, &model, prompt, mime, data).await
        }
        "servidor" => {
            let model = keys.servidor_modelo.clone();
            if keys.servidor_tipo == "anthropic" {
                anthropic_style(&messages_url(&keys.servidor_url), &keys.servidor_clave, &model, prompt, mime, data).await
            } else {
                openai_style(&chat_completions_url(&keys.servidor_url), &keys.servidor_clave, &model, prompt, mime, data, json_mode, false).await
            }
        }
        _ => {
            if !keys.gemini.is_empty() {
                let parts = json!([{"text": prompt}, {"inlineData": {"mimeType": mime, "data": b64(data)}}]);
                return gemini_generate(&keys.gemini, parts, json_mode, 0.1, 90).await;
            }
            bail!("Falta una clave para ver la pantalla.")
        }
    }
}

/// Pregunta al modelo activo sobre una captura JPEG (lo usa `controlar_pantalla`).
pub async fn vision_ask(prompt: &str, jpeg: &[u8]) -> Result<String> {
    ask_image(prompt, "image/jpeg", jpeg, false).await
}

// ---------------------------------------------------------------- archivos

/// ¿Puede el proveedor activo mirar un archivo de este tipo? Gemini ve imágenes, audio, video y
/// PDF; los demás proveedores de nube, imágenes comunes. El modelo local no ve.
pub fn file_vision_allowed(mime: &str) -> bool {
    let (provider, _key) = crate::settings::resolve_provider();
    match provider.as_str() {
        "gemini" => true,
        "openai" | "anthropic" | "servidor" => PORTABLE_IMAGES.contains(&mime),
        _ => false,
    }
}

fn vision_prompt(pregunta: &str) -> String {
    let mut ask = String::from(
        "Analiza este archivo para el asistente que lo va a explicar. Responde en español, en texto plano. \
Di qué es y describe con detalle lo que contiene. Si tiene texto, cópialo tal cual. \
Si es audio o video, transcribe lo que se dice y describe lo que pasa. Si es una tabla o un gráfico, saca los datos. \
No inventes nada que no esté en el archivo.",
    );
    if !pregunta.trim().is_empty() {
        ask.push_str(&format!("\nLa persona quiere saber: {}", pregunta.trim()));
    }
    ask
}

/// Sube un archivo grande a la API de archivos de Gemini y espera a que quede listo. Devuelve su uri.
async fn gemini_upload(key: &str, path: &Path, mime: &str) -> Result<String> {
    let size = tokio::fs::metadata(path).await?.len();
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "archivo".into());
    let start = http()
        .post(format!("{GEMINI_BASE}/upload/v1beta/files"))
        .header("x-goog-api-key", key)
        .header("X-Goog-Upload-Protocol", "resumable")
        .header("X-Goog-Upload-Command", "start")
        .header("X-Goog-Upload-Header-Content-Length", size.to_string())
        .header("X-Goog-Upload-Header-Content-Type", mime)
        .json(&json!({"file": {"display_name": name}}))
        .timeout(Duration::from_secs(60))
        .send()
        .await?;
    if !start.status().is_success() {
        let st = start.status();
        return Err(status_error(st, &start.text().await.unwrap_or_default()));
    }
    let upload_url = start
        .headers()
        .get("x-goog-upload-url")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
        .ok_or_else(|| anyhow!("Gemini no aceptó el archivo."))?;
    let file = tokio::fs::File::open(path).await?;
    let stream = tokio_util::io::ReaderStream::new(file);
    let done = http()
        .post(upload_url)
        .header("Content-Length", size.to_string())
        .header("X-Goog-Upload-Offset", "0")
        .header("X-Goog-Upload-Command", "upload, finalize")
        .body(reqwest::Body::wrap_stream(stream))
        .timeout(Duration::from_secs(900))
        .send()
        .await?;
    if !done.status().is_success() {
        let st = done.status();
        return Err(status_error(st, &done.text().await.unwrap_or_default()));
    }
    let mut info: Value = done.json().await?;
    let mut file = info["file"].take();
    drop(info);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    while file["state"].as_str() == Some("PROCESSING") && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let fname = file["name"].as_str().unwrap_or("").to_string();
        let resp = http().get(format!("{GEMINI_BASE}/v1beta/{fname}")).header("x-goog-api-key", key).send().await?;
        if !resp.status().is_success() {
            break;
        }
        file = resp.json().await?;
    }
    file["uri"].as_str().map(String::from).ok_or_else(|| anyhow!("Gemini no devolvió el archivo subido."))
}

/// Mira un archivo (imagen, audio, video, PDF escaneado) con el modelo activo y devuelve lo que contiene.
pub async fn file_vision(path: &Path, mime: &str, pregunta: &str) -> Result<String> {
    let ask = vision_prompt(pregunta);
    let (provider, key) = crate::settings::resolve_provider();
    if provider == "gemini" {
        let size = tokio::fs::metadata(path).await?.len();
        let media = if size <= GEMINI_INLINE {
            let data = tokio::fs::read(path).await?;
            json!({"inlineData": {"mimeType": mime, "data": b64(&data)}})
        } else {
            let uri = gemini_upload(&key, path, mime).await?;
            json!({"fileData": {"mimeType": mime, "fileUri": uri}})
        };
        return gemini_generate(&key, json!([{"text": ask}, media]), false, 0.2, 300).await;
    }
    if !PORTABLE_IMAGES.contains(&mime) {
        bail!("Este proveedor no puede mirar ese tipo de archivo.");
    }
    let data = tokio::fs::read(path).await?;
    ask_image(&ask, mime, &data, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(chat_completions_url("http://h:11434"), "http://h:11434/v1/chat/completions");
        assert_eq!(chat_completions_url("https://g/v1/"), "https://g/v1/chat/completions");
        assert_eq!(messages_url("https://g/v1"), "https://g/v1/messages");
    }

    #[test]
    fn cloud_payload() {
        let p = openai_cloud_payload(json!({"model": "gpt-5.6-luna", "temperature": 0.1}));
        assert!(p.get("temperature").is_none());
        assert_eq!(p["reasoning_effort"], "none");
    }
}
