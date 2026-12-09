//! Voz en la nube: Gemini TTS y OpenAI TTS (mismos modelos que la versión Python).

use super::wav::{self, Clip};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde_json::json;
use std::time::Duration;

pub const GEMINI_TTS_MODEL: &str = "gemini-2.5-flash-preview-tts";
pub const OPENAI_TTS_MODEL: &str = "gpt-4o-mini-tts";

pub fn http() -> reqwest::Client {
    crate::state::GLOBAL.get().map(|s| s.http().clone()).unwrap_or_else(|| {
        static C: once_cell::sync::Lazy<reqwest::Client> = once_cell::sync::Lazy::new(|| {
            reqwest::Client::builder().user_agent(concat!("Dino/", env!("CARGO_PKG_VERSION"))).build().expect("cliente http")
        });
        C.clone()
    })
}

/// Saca la frecuencia de un mime tipo `audio/L16;codec=pcm;rate=24000`.
pub fn mime_rate(mime: &str) -> u32 {
    mime.split(';')
        .filter_map(|p| p.trim().strip_prefix("rate="))
        .find_map(|r| r.trim().parse().ok())
        .unwrap_or(24000)
}

pub async fn gemini_speech(key: &str, text: &str, voice: &str) -> Result<Clip> {
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{GEMINI_TTS_MODEL}:generateContent");
    let body = json!({
        "contents": [{"parts": [{"text": text}]}],
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {"voiceConfig": {"prebuiltVoiceConfig": {"voiceName": voice}}}
        }
    });
    let res = http()
        .post(url)
        .header("x-goog-api-key", key)
        .json(&body)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("Gemini no respondió")?;
    if !res.status().is_success() {
        bail!("Gemini TTS respondió {}", res.status());
    }
    let data: serde_json::Value = res.json().await?;
    let part = &data["candidates"][0]["content"]["parts"][0]["inlineData"];
    let b64 = part["data"].as_str().ok_or_else(|| anyhow!("Gemini no devolvió audio"))?;
    let raw = base64::engine::general_purpose::STANDARD.decode(b64)?;
    if raw.starts_with(b"RIFF") {
        return wav::parse_wav(&raw);
    }
    let rate = mime_rate(part["mimeType"].as_str().unwrap_or(""));
    let pcm = raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    Ok(Clip { rate, pcm })
}

pub async fn openai_speech(key: &str, text: &str, voice: &str) -> Result<Clip> {
    let body = json!({
        "model": OPENAI_TTS_MODEL,
        "voice": voice,
        "input": text,
        "response_format": "wav",
        "instructions": "Habla en español latinoamericano, claro y natural.",
    });
    let res = http()
        .post("https://api.openai.com/v1/audio/speech")
        .bearer_auth(key)
        .json(&body)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .context("OpenAI no respondió")?;
    if !res.status().is_success() {
        bail!("OpenAI TTS respondió {}", res.status());
    }
    let raw = res.bytes().await?;
    wav::parse_wav(&raw)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rate_from_mime() {
        assert_eq!(super::mime_rate("audio/L16;codec=pcm;rate=24000"), 24000);
        assert_eq!(super::mime_rate("audio/L16; rate=16000"), 16000);
        assert_eq!(super::mime_rate(""), 24000);
    }
}
