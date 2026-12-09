//! Oído local (voz a texto).

/// Transcribe un WAV (PCM 16 bits) con el modelo de oído local elegido.
pub async fn transcribe(_wav: Vec<u8>, _lang: &str) -> anyhow::Result<String> {
    anyhow::bail!("oído local sin implementar")
}
