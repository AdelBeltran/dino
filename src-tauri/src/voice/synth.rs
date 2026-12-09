//! Qué voz lee cada frase (port de `synthesize_wav`):
//! - proveedor OpenAI / Gemini con clave → su voz en la nube;
//! - si no (o si falla) → la voz local elegida si está descargada (sherpa-onnx);
//! - y si tampoco → la voz del sistema (SAPI, `say`, espeak-ng / pico2wave).

use super::catalog;
use super::engine;
use super::system;
use super::wav::Clip;
use crate::settings;
use anyhow::{anyhow, Result};

#[derive(Clone, Debug)]
pub enum Source {
    /// La voz que toca según el proveedor y lo elegido.
    Auto,
    /// Una voz local concreta del catálogo (para probarla).
    Voice(String),
    /// Sólo voces locales (local elegida o del sistema), sin salir a la nube.
    Local,
}

/// Idioma de la interfaz (es | en | hi).
pub fn ui_lang() -> String {
    settings::read_identity().get("idioma").and_then(|v| v.as_str()).unwrap_or("es").to_string()
}

async fn local_voice(id: &str, text: &str, lang: &str) -> Result<Clip> {
    let v = catalog::voice(id).ok_or_else(|| anyhow!("esa voz no existe"))?;
    if !engine::voice_ready(v) {
        return Err(anyhow!("la voz {} no está descargada", v.nombre));
    }
    let (text, lang) = (text.to_string(), lang.to_string());
    tokio::task::spawn_blocking(move || engine::synthesize(v, &text, &lang)).await?
}

async fn system_voice(text: &str, lang: &str, male: bool) -> Result<Clip> {
    let (text, lang) = (text.to_string(), lang.to_string());
    tokio::task::spawn_blocking(move || system::synthesize(&text, &lang, male)).await?
}

/// ¿La voz local elegida está lista para leer?
pub fn chosen_local_ready() -> bool {
    catalog::voice(&settings::read_keys().voz).map(engine::voice_ready).unwrap_or(false)
}

pub async fn synthesize(text: &str, source: &Source) -> Result<Clip> {
    let lang = ui_lang();
    let keys = settings::read_keys();
    let male = keys.genero == "hombre";
    if let Source::Voice(id) = source {
        return local_voice(id, text, &lang).await;
    }
    if matches!(source, Source::Auto) {
        let (provider, key) = settings::resolve_provider();
        let cloud = match provider.as_str() {
            "openai" if !key.is_empty() => Some(super::cloud::openai_speech(&key, text, &keys.voz_openai).await),
            "gemini" if !keys.gemini.is_empty() => Some(super::cloud::gemini_speech(&keys.gemini, text, &keys.voz_gemini).await),
            _ => None,
        };
        match cloud {
            Some(Ok(clip)) if !clip.is_empty() => return Ok(clip),
            Some(Ok(_)) => {}
            Some(Err(e)) => tracing::warn!("voz nube: {e}"),
            None => {}
        }
    }
    if chosen_local_ready() {
        match local_voice(&keys.voz, text, &lang).await {
            Ok(clip) => return Ok(clip),
            Err(e) => tracing::warn!("voz local: {e}"),
        }
    }
    system_voice(text, &lang, male).await
}
