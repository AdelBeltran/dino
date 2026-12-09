//! Oído local (voz a texto) con sherpa-onnx.

use super::{catalog, engine, wav};
use anyhow::{anyhow, Result};

/// Modelo de oído elegido (o el predeterminado).
pub fn chosen() -> &'static catalog::Ear {
    catalog::ear(&crate::settings::read_keys().oido)
        .or_else(|| catalog::ear(catalog::DEFAULT_EAR))
        .expect("catálogo de oído")
}

/// ¿El oído elegido está descargado (motor incluido)?
pub fn installed() -> bool {
    engine::ear_ready(chosen())
}

/// Transcribe un WAV (PCM, cualquier frecuencia y canales) con el oído local elegido.
/// `lang`: es | en | hi… (Whisper y Canary lo usan; vacío = automático).
pub async fn transcribe(wav: Vec<u8>, lang: &str) -> Result<String> {
    let ear = chosen();
    if !engine::ear_ready(ear) {
        return Err(anyhow!("El oído local no está descargado."));
    }
    let clip = wav::parse_wav(&wav)?;
    let lang = lang.to_string();
    tokio::task::spawn_blocking(move || engine::transcribe(ear, &clip, &lang)).await?
}

/// Abre el oído elegido en segundo plano (la primera frase no espera la carga del modelo).
pub async fn warm(lang: &str) -> Result<()> {
    let ear = chosen();
    if !engine::ear_ready(ear) {
        return Ok(());
    }
    let lang = lang.to_string();
    tokio::task::spawn_blocking(move || engine::warm_ear(ear, &lang)).await?
}
