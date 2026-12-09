//! Motor local (sherpa-onnx en memoria): carga la biblioteca una vez, mantiene abierta la voz y
//! el oído elegidos, y sintetiza / transcribe.

use super::catalog::{self, AsrSpec, Ear, TtsSpec, Voice};
use super::sherpa::{self, Api, OfflineRecognizerConfig, Recognizer, Strings, Tts, TtsConfig};
use super::text;
use super::wav::{self, Clip};
use anyhow::{anyhow, bail, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::Arc;

static API: Lazy<Mutex<Option<Arc<Api>>>> = Lazy::new(|| Mutex::new(None));

/// Biblioteca cargada (la carga la primera vez que hace falta).
pub fn api() -> Result<Arc<Api>> {
    let mut guard = API.lock();
    if let Some(api) = guard.as_ref() {
        return Ok(api.clone());
    }
    if !catalog::engine_installed() {
        bail!("el motor de voz local no está descargado");
    }
    let dir = sherpa::find_lib_dir(&catalog::engine_dir()).ok_or_else(|| anyhow!("el motor de voz local está incompleto"))?;
    let api = Api::load(&dir)?;
    tracing::info!("sherpa-onnx {} cargado", api.version());
    *guard = Some(api.clone());
    Ok(api)
}

pub fn api_loaded() -> bool {
    API.lock().is_some()
}

// ------------------------------------------------------------------ voz

struct LoadedVoice {
    id: String,
    tts: Tts,
    /// Último idioma detectado (Supertonic lee cada frase en su idioma).
    last_lang: String,
}

static VOICE: Lazy<Mutex<Option<LoadedVoice>>> = Lazy::new(|| Mutex::new(None));

pub fn voice_ready(v: &Voice) -> bool {
    catalog::engine_installed() && catalog::package_installed(catalog::Kind::Voz, &v.pkg)
}

fn need(root: &Path, name: &str) -> Result<PathBuf> {
    catalog::find(root, name).ok_or_else(|| anyhow!("falta {name} en el modelo"))
}

fn tts_config(v: &Voice, st: &mut Strings) -> Result<TtsConfig> {
    let root = catalog::package_dir(catalog::Kind::Voz, &v.pkg);
    let mut cfg: TtsConfig = sherpa::zeroed();
    cfg.model.num_threads = sherpa::threads();
    cfg.model.provider = st.s("cpu");
    cfg.max_num_sentences = 1;
    cfg.silence_scale = 0.2;
    match &v.spec {
        TtsSpec::Piper => {
            let model = catalog::find_by(&root, |n| n.ends_with(".onnx")).ok_or_else(|| anyhow!("falta el modelo .onnx"))?;
            cfg.model.vits.model = st.path(&model);
            cfg.model.vits.tokens = st.path(&need(&root, "tokens.txt")?);
            let data = catalog::find_dir(&root, "espeak-ng-data").ok_or_else(|| anyhow!("falta espeak-ng-data"))?;
            cfg.model.vits.data_dir = st.path(&data);
            cfg.model.vits.noise_scale = 0.667;
            cfg.model.vits.noise_scale_w = 0.8;
            cfg.model.vits.length_scale = 1.0;
        }
        TtsSpec::Kokoro { lang, lexicon, .. } => {
            let model = catalog::find_by(&root, |n| n.starts_with("model") && n.ends_with(".onnx")).ok_or_else(|| anyhow!("falta el modelo Kokoro"))?;
            cfg.model.kokoro.model = st.path(&model);
            cfg.model.kokoro.voices = st.path(&need(&root, "voices.bin")?);
            cfg.model.kokoro.tokens = st.path(&need(&root, "tokens.txt")?);
            let data = catalog::find_dir(&root, "espeak-ng-data").ok_or_else(|| anyhow!("falta espeak-ng-data"))?;
            cfg.model.kokoro.data_dir = st.path(&data);
            cfg.model.kokoro.length_scale = 1.0;
            if !lexicon.is_empty() {
                cfg.model.kokoro.lexicon = st.path(&need(&root, lexicon)?);
            }
            cfg.model.kokoro.lang = st.opt(lang);
        }
        TtsSpec::Matcha => {
            let model = catalog::find_by(&root, |n| n.starts_with("model-steps") && n.ends_with(".onnx")).ok_or_else(|| anyhow!("falta el modelo Matcha"))?;
            cfg.model.matcha.acoustic_model = st.path(&model);
            cfg.model.matcha.vocoder = st.path(&need(&root, "vocos-22khz-univ.onnx")?);
            cfg.model.matcha.tokens = st.path(&need(&root, "tokens.txt")?);
            let data = catalog::find_dir(&root, "espeak-ng-data").ok_or_else(|| anyhow!("falta espeak-ng-data"))?;
            cfg.model.matcha.data_dir = st.path(&data);
            cfg.model.matcha.noise_scale = 0.667;
            cfg.model.matcha.length_scale = 1.0;
        }
        TtsSpec::Supertonic { .. } => {
            let s = &mut cfg.model.supertonic;
            s.duration_predictor = st.path(&catalog::find_by(&root, |n| n.starts_with("duration_predictor")).ok_or_else(|| anyhow!("falta duration_predictor"))?);
            s.text_encoder = st.path(&catalog::find_by(&root, |n| n.starts_with("text_encoder")).ok_or_else(|| anyhow!("falta text_encoder"))?);
            s.vector_estimator = st.path(&catalog::find_by(&root, |n| n.starts_with("vector_estimator")).ok_or_else(|| anyhow!("falta vector_estimator"))?);
            s.vocoder = st.path(&catalog::find_by(&root, |n| n.starts_with("vocoder")).ok_or_else(|| anyhow!("falta vocoder"))?);
            s.tts_json = st.path(&need(&root, "tts.json")?);
            s.unicode_indexer = st.path(&need(&root, "unicode_indexer.bin")?);
            s.voice_style = st.path(&need(&root, "voice.bin")?);
        }
    }
    Ok(cfg)
}

/// Sintetiza `text` con la voz local `v` (bloqueante: llamar desde un hilo de trabajo).
/// `default_lang` es el idioma de la interfaz (es/en/hi), para Supertonic.
pub fn synthesize(v: &Voice, text_in: &str, default_lang: &str) -> Result<Clip> {
    let text_in = text_in.trim();
    if text_in.is_empty() || !text_in.chars().any(|c| c.is_alphanumeric()) {
        return Ok(Clip { rate: 22050, pcm: Vec::new() });
    }
    let api = api()?;
    let mut guard = VOICE.lock();
    if guard.as_ref().map(|l| l.id != v.id).unwrap_or(true) {
        *guard = None; // libera la anterior antes de abrir otra
        let mut st = Strings::default();
        let cfg = tts_config(v, &mut st)?;
        let tts = Tts::new(api, &cfg)?;
        *guard = Some(LoadedVoice { id: v.id.clone(), tts, last_lang: String::new() });
    }
    let loaded = guard.as_mut().expect("voz cargada");
    let (samples, rate) = match &v.spec {
        TtsSpec::Supertonic { sid } => {
            let fallback = if loaded.last_lang.is_empty() { default_lang.to_string() } else { loaded.last_lang.clone() };
            let lang = text::sentence_language(text_in, &fallback);
            if text::latin_words(text_in) > 3 || lang == "hi" {
                loaded.last_lang = lang.clone();
            }
            let extra = serde_json::json!({ "lang": lang }).to_string();
            loaded.tts.generate(text_in, *sid, 1.05, 8, &extra)?
        }
        TtsSpec::Kokoro { sid, lang, .. } => {
            let extra = if lang.is_empty() { String::new() } else { serde_json::json!({ "lang": lang }).to_string() };
            loaded.tts.generate(text_in, *sid, 1.0, 0, &extra)?
        }
        _ => loaded.tts.generate(text_in, 0, 1.0, 0, "")?,
    };
    let clip = Clip::from_f32(&samples, rate);
    Ok(Clip { rate, pcm: wav::trim_pcm(&clip.pcm, rate) })
}

/// Cierra la voz abierta (al borrar el modelo o cambiar de voz).
pub fn drop_voice() {
    *VOICE.lock() = None;
}

pub fn voice_loaded_id() -> Option<String> {
    VOICE.lock().as_ref().map(|l| l.id.clone())
}

// ------------------------------------------------------------------ oído

struct LoadedEar {
    key: String,
    rec: Recognizer,
}

static EAR: Lazy<Mutex<Option<LoadedEar>>> = Lazy::new(|| Mutex::new(None));
/// apagado | cargando | listo | error
static EAR_STATE: Lazy<Mutex<&'static str>> = Lazy::new(|| Mutex::new("apagado"));

pub fn ear_state() -> &'static str {
    *EAR_STATE.lock()
}

pub fn ear_ready(e: &Ear) -> bool {
    catalog::engine_installed() && catalog::package_installed(catalog::Kind::Oido, &e.pkg)
}

/// Idioma que usa el modelo (Whisper y Canary lo necesitan; los demás lo ignoran).
fn ear_lang(e: &Ear, lang: &str) -> String {
    let lang = lang.trim().to_lowercase();
    let lang = lang.split(['-', '_']).next().unwrap_or("").to_string();
    match e.spec {
        AsrSpec::Whisper { .. } => lang,
        AsrSpec::Canary => {
            if ["en", "es", "de", "fr"].contains(&lang.as_str()) { lang } else { "es".into() }
        }
        _ => String::new(),
    }
}

fn ear_config(e: &Ear, lang: &str, st: &mut Strings) -> Result<OfflineRecognizerConfig> {
    let root = catalog::package_dir(catalog::Kind::Oido, &e.pkg);
    let mut c: OfflineRecognizerConfig = sherpa::zeroed();
    c.feat_config.sample_rate = 16000;
    c.feat_config.feature_dim = 80;
    c.decoding_method = st.s("greedy_search");
    c.model_config.num_threads = sherpa::threads();
    c.model_config.provider = st.s("cpu");
    let m = &mut c.model_config;
    match e.spec {
        AsrSpec::Whisper { prefix } => {
            m.whisper.encoder = st.path(&need(&root, &format!("{prefix}-encoder.int8.onnx"))?);
            m.whisper.decoder = st.path(&need(&root, &format!("{prefix}-decoder.int8.onnx"))?);
            m.whisper.language = st.opt(lang);
            m.whisper.task = st.s("transcribe");
            m.whisper.tail_paddings = -1;
            m.tokens = st.path(&need(&root, &format!("{prefix}-tokens.txt"))?);
        }
        AsrSpec::SenseVoice => {
            m.sense_voice.model = st.path(&catalog::find_by(&root, |n| n.starts_with("model") && n.ends_with(".onnx")).ok_or_else(|| anyhow!("falta model.onnx"))?);
            m.sense_voice.language = st.s("auto");
            m.sense_voice.use_itn = 1;
            m.tokens = st.path(&need(&root, "tokens.txt")?);
        }
        AsrSpec::NemoTransducer => {
            m.transducer.encoder = st.path(&need(&root, "encoder.int8.onnx")?);
            m.transducer.decoder = st.path(&need(&root, "decoder.int8.onnx")?);
            m.transducer.joiner = st.path(&need(&root, "joiner.int8.onnx")?);
            m.tokens = st.path(&need(&root, "tokens.txt")?);
            m.model_type = st.s("nemo_transducer");
        }
        AsrSpec::Canary => {
            m.canary.encoder = st.path(&need(&root, "encoder.int8.onnx")?);
            m.canary.decoder = st.path(&need(&root, "decoder.int8.onnx")?);
            m.canary.src_lang = st.s(lang);
            m.canary.tgt_lang = st.s(lang);
            m.canary.use_pnc = 1;
            m.tokens = st.path(&need(&root, "tokens.txt")?);
        }
        AsrSpec::Moonshine => {
            m.moonshine.encoder = st.path(&catalog::find_by(&root, |n| n.starts_with("encoder_model")).ok_or_else(|| anyhow!("falta encoder_model"))?);
            m.moonshine.merged_decoder = st.path(&catalog::find_by(&root, |n| n.starts_with("decoder_model_merged")).ok_or_else(|| anyhow!("falta decoder_model_merged"))?);
            m.tokens = st.path(&need(&root, "tokens.txt")?);
        }
        AsrSpec::Qwen3 => {
            m.qwen3_asr.conv_frontend = st.path(&need(&root, "conv_frontend.onnx")?);
            m.qwen3_asr.encoder = st.path(&catalog::find_by(&root, |n| n.starts_with("encoder") && n.ends_with(".onnx")).ok_or_else(|| anyhow!("falta encoder"))?);
            m.qwen3_asr.decoder = st.path(&catalog::find_by(&root, |n| n.starts_with("decoder") && n.ends_with(".onnx")).ok_or_else(|| anyhow!("falta decoder"))?);
            let vocab = need(&root, "vocab.json")?;
            m.qwen3_asr.tokenizer = st.path(vocab.parent().unwrap_or(&root));
        }
    }
    Ok(c)
}

/// Abre el oído (sin transcribir nada), para que la primera frase no espere la carga.
pub fn warm_ear(e: &Ear, lang: &str) -> Result<()> {
    let lang = ear_lang(e, lang);
    let key = format!("{}|{lang}", e.id);
    let mut guard = EAR.lock();
    if guard.as_ref().map(|l| l.key == key).unwrap_or(false) {
        return Ok(());
    }
    *guard = None;
    *EAR_STATE.lock() = "cargando";
    let result = (|| -> Result<Recognizer> {
        let api = api()?;
        let mut st = Strings::default();
        let cfg = ear_config(e, &lang, &mut st)?;
        Recognizer::new(api, &cfg)
    })();
    match result {
        Ok(rec) => {
            *guard = Some(LoadedEar { key, rec });
            *EAR_STATE.lock() = "listo";
            Ok(())
        }
        Err(err) => {
            *EAR_STATE.lock() = "error";
            Err(err)
        }
    }
}

/// Transcribe audio mono (bloqueante).
pub fn transcribe(e: &Ear, clip: &Clip, lang: &str) -> Result<String> {
    warm_ear(e, lang)?;
    let guard = EAR.lock();
    let loaded = guard.as_ref().ok_or_else(|| anyhow!("oído sin abrir"))?;
    if clip.pcm.is_empty() {
        return Ok(String::new());
    }
    let res = loaded.rec.decode(&clip.to_f32(), clip.rate)?;
    Ok(clean_transcript(res["text"].as_str().unwrap_or("")))
}

/// Quita marcas que algunos modelos dejan (`<|es|>`, etiquetas de SenseVoice) y espacios de más.
pub fn clean_transcript(text: &str) -> String {
    static TAGS: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"<\|[^|]*\|>").expect("regex"));
    TAGS.replace_all(text, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn drop_ear() {
    *EAR.lock() = None;
    *EAR_STATE.lock() = "apagado";
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Con DINO_HOME apuntando a una carpeta con el motor, Supertonic 3, Piper carlfm y
    /// Whisper tiny ya descargados (marcados con `.listo`).
    #[test]
    #[ignore]
    fn real_voices_and_ear() {
        let st = catalog::voice("supertonic-f1").unwrap();
        assert!(voice_ready(st));
        let clip = synthesize(st, "Hola, ¿cómo estás? Hoy hace un buen día.", "es").unwrap();
        println!("supertonic: {:.2}s a {} Hz", clip.seconds(), clip.rate);
        assert!(clip.seconds() > 1.0);
        let piper = catalog::voice("piper-es_ES-carlfm-x_low").unwrap();
        let clip2 = synthesize(piper, "Buenos días, señor.", "es").unwrap();
        assert!(clip2.seconds() > 0.5);
        let ear = catalog::ear("whisper-tiny").unwrap();
        let text = transcribe(ear, &clip, "es").unwrap();
        println!("oído: {text}");
        assert!(text.to_lowercase().contains("hola"));
    }

    #[test]
    fn transcript_cleanup() {
        assert_eq!(clean_transcript("<|es|><|NEUTRAL|>  hola   mundo "), "hola mundo");
    }
}
