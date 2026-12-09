//! Enlace con la API C de sherpa-onnx (v1.13.8), cargada en tiempo de ejecución desde la
//! carpeta del motor descargado. Se usa la API C y no los programas de consola porque:
//! - en Windows los programas de consola reciben el texto en la página de códigos ANSI y
//!   rompen los acentos (y el hindi no llega);
//! - el modelo queda cargado en memoria y cada frase sale en milisegundos, sin recargarlo.
//!
//! Las estructuras `#[repr(C)]` copian campo a campo `sherpa-onnx/c-api/c-api.h` de la v1.13.8.
//! La v2.x quitó espeak-ng (sin él las voces Piper/Kokoro no leen español), por eso se fija la 1.13.8.

#![allow(non_snake_case)]

use anyhow::{anyhow, bail, Context, Result};
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::Arc;

pub const VERSION: &str = "1.13.8";

type P = *const c_char;

// ------------------------------------------------------------------ ASR

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FeatureConfig {
    pub sample_rate: i32,
    pub feature_dim: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HomophoneReplacerConfig {
    pub dict_dir: P,
    pub lexicon: P,
    pub rule_fsts: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineTransducerModelConfig {
    pub encoder: P,
    pub decoder: P,
    pub joiner: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OneModel {
    pub model: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineWhisperModelConfig {
    pub encoder: P,
    pub decoder: P,
    pub language: P,
    pub task: P,
    pub tail_paddings: i32,
    pub enable_token_timestamps: i32,
    pub enable_segment_timestamps: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineCanaryModelConfig {
    pub encoder: P,
    pub decoder: P,
    pub src_lang: P,
    pub tgt_lang: P,
    pub use_pnc: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineCohereTranscribeModelConfig {
    pub encoder: P,
    pub decoder: P,
    pub language: P,
    pub use_punct: i32,
    pub use_itn: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineFireRedAsrModelConfig {
    pub encoder: P,
    pub decoder: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineMoonshineModelConfig {
    pub preprocessor: P,
    pub encoder: P,
    pub uncached_decoder: P,
    pub cached_decoder: P,
    pub merged_decoder: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineLMConfig {
    pub model: P,
    pub scale: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineSenseVoiceModelConfig {
    pub model: P,
    pub language: P,
    pub use_itn: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineFunASRNanoModelConfig {
    pub encoder_adaptor: P,
    pub llm: P,
    pub embedding: P,
    pub tokenizer: P,
    pub system_prompt: P,
    pub user_prompt: P,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub language: P,
    pub itn: i32,
    pub hotwords: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineQwen3ASRModelConfig {
    pub conv_frontend: P,
    pub encoder: P,
    pub decoder: P,
    pub tokenizer: P,
    pub max_total_len: i32,
    pub max_new_tokens: i32,
    pub temperature: f32,
    pub top_p: f32,
    pub seed: i32,
    pub hotwords: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineModelConfig {
    pub transducer: OfflineTransducerModelConfig,
    pub paraformer: OneModel,
    pub nemo_ctc: OneModel,
    pub whisper: OfflineWhisperModelConfig,
    pub tdnn: OneModel,
    pub tokens: P,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: P,
    pub model_type: P,
    pub modeling_unit: P,
    pub bpe_vocab: P,
    pub telespeech_ctc: P,
    pub sense_voice: OfflineSenseVoiceModelConfig,
    pub moonshine: OfflineMoonshineModelConfig,
    pub fire_red_asr: OfflineFireRedAsrModelConfig,
    pub dolphin: OneModel,
    pub zipformer_ctc: OneModel,
    pub canary: OfflineCanaryModelConfig,
    pub wenet_ctc: OneModel,
    pub omnilingual: OneModel,
    pub medasr: OneModel,
    pub funasr_nano: OfflineFunASRNanoModelConfig,
    pub fire_red_asr_ctc: OneModel,
    pub qwen3_asr: OfflineQwen3ASRModelConfig,
    pub cohere_transcribe: OfflineCohereTranscribeModelConfig,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OfflineModelConfig,
    pub lm_config: OfflineLMConfig,
    pub decoding_method: P,
    pub max_active_paths: i32,
    pub hotwords_file: P,
    pub hotwords_score: f32,
    pub rule_fsts: P,
    pub rule_fars: P,
    pub blank_penalty: f32,
    pub hr: HomophoneReplacerConfig,
}

// ------------------------------------------------------------------ TTS

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsVitsModelConfig {
    pub model: P,
    pub lexicon: P,
    pub tokens: P,
    pub data_dir: P,
    pub noise_scale: f32,
    pub noise_scale_w: f32,
    pub length_scale: f32,
    pub dict_dir: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsMatchaModelConfig {
    pub acoustic_model: P,
    pub vocoder: P,
    pub lexicon: P,
    pub tokens: P,
    pub data_dir: P,
    pub noise_scale: f32,
    pub length_scale: f32,
    pub dict_dir: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsKokoroModelConfig {
    pub model: P,
    pub voices: P,
    pub tokens: P,
    pub data_dir: P,
    pub length_scale: f32,
    pub dict_dir: P,
    pub lexicon: P,
    pub lang: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsKittenModelConfig {
    pub model: P,
    pub voices: P,
    pub tokens: P,
    pub data_dir: P,
    pub length_scale: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsZipvoiceModelConfig {
    pub tokens: P,
    pub encoder: P,
    pub decoder: P,
    pub vocoder: P,
    pub data_dir: P,
    pub lexicon: P,
    pub feat_scale: f32,
    pub t_shift: f32,
    pub target_rms: f32,
    pub guidance_scale: f32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsPocketModelConfig {
    pub lm_flow: P,
    pub lm_main: P,
    pub encoder: P,
    pub decoder: P,
    pub text_conditioner: P,
    pub vocab_json: P,
    pub token_scores_json: P,
    pub voice_embedding_cache_capacity: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsSupertonicModelConfig {
    pub duration_predictor: P,
    pub text_encoder: P,
    pub vector_estimator: P,
    pub vocoder: P,
    pub tts_json: P,
    pub unicode_indexer: P,
    pub voice_style: P,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsModelConfig {
    pub vits: TtsVitsModelConfig,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: P,
    pub matcha: TtsMatchaModelConfig,
    pub kokoro: TtsKokoroModelConfig,
    pub kitten: TtsKittenModelConfig,
    pub zipvoice: TtsZipvoiceModelConfig,
    pub pocket: TtsPocketModelConfig,
    pub supertonic: TtsSupertonicModelConfig,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TtsConfig {
    pub model: TtsModelConfig,
    pub rule_fsts: P,
    pub max_num_sentences: i32,
    pub rule_fars: P,
    pub silence_scale: f32,
}
#[repr(C)]
pub struct GeneratedAudio {
    pub samples: *const f32,
    pub n: i32,
    pub sample_rate: i32,
}
#[repr(C)]
pub struct GenerationConfig {
    pub silence_scale: f32,
    pub speed: f32,
    pub sid: i32,
    pub reference_audio: *const f32,
    pub reference_audio_len: i32,
    pub reference_sample_rate: i32,
    pub reference_text: P,
    pub num_steps: i32,
    pub extra: P,
}

type ProgressCb = Option<unsafe extern "C" fn(*const f32, i32, f32, *mut c_void) -> i32>;

/// Estructura llena de ceros (punteros nulos y números en cero), como pide la API C.
pub fn zeroed<T: Copy>() -> T {
    // SAFETY: todas las estructuras de arriba son punteros, enteros y flotantes: el patrón de
    // bits cero es válido para todos (puntero nulo, 0, 0.0).
    unsafe { std::mem::zeroed() }
}

// ------------------------------------------------------------------ carga de la biblioteca

pub struct Api {
    _libs: Vec<libloading::Library>,
    create_tts: unsafe extern "C" fn(*const TtsConfig) -> *const c_void,
    destroy_tts: unsafe extern "C" fn(*const c_void),
    tts_sample_rate: unsafe extern "C" fn(*const c_void) -> i32,
    tts_num_speakers: unsafe extern "C" fn(*const c_void) -> i32,
    tts_generate: unsafe extern "C" fn(*const c_void, P, *const GenerationConfig, ProgressCb, *mut c_void) -> *const GeneratedAudio,
    destroy_audio: unsafe extern "C" fn(*const GeneratedAudio),
    create_rec: unsafe extern "C" fn(*const OfflineRecognizerConfig) -> *const c_void,
    destroy_rec: unsafe extern "C" fn(*const c_void),
    create_stream: unsafe extern "C" fn(*const c_void) -> *const c_void,
    destroy_stream: unsafe extern "C" fn(*const c_void),
    accept_waveform: unsafe extern "C" fn(*const c_void, i32, *const f32, i32),
    decode: unsafe extern "C" fn(*const c_void, *const c_void),
    result_json: unsafe extern "C" fn(*const c_void) -> P,
    destroy_json: unsafe extern "C" fn(P),
    version: unsafe extern "C" fn() -> P,
}

#[cfg(windows)]
pub const LIB_NAME: &str = "sherpa-onnx-c-api.dll";
#[cfg(target_os = "macos")]
pub const LIB_NAME: &str = "libsherpa-onnx-c-api.dylib";
#[cfg(all(unix, not(target_os = "macos")))]
pub const LIB_NAME: &str = "libsherpa-onnx-c-api.so";

#[cfg(windows)]
const ORT_NAME: &str = "onnxruntime.dll";
#[cfg(target_os = "macos")]
const ORT_NAME: &str = "libonnxruntime.dylib";
#[cfg(all(unix, not(target_os = "macos")))]
const ORT_NAME: &str = "libonnxruntime.so";

fn open_lib(path: &Path) -> Result<libloading::Library> {
    #[cfg(windows)]
    {
        // LOAD_WITH_ALTERED_SEARCH_PATH: las dependencias se buscan junto al propio archivo.
        let lib = unsafe { libloading::os::windows::Library::load_with_flags(path, 0x0000_0008) }
            .with_context(|| format!("no pude cargar {}", path.display()))?;
        Ok(lib.into())
    }
    #[cfg(unix)]
    {
        let lib = unsafe {
            libloading::os::unix::Library::open(Some(path), libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_GLOBAL)
        }
        .with_context(|| format!("no pude cargar {}", path.display()))?;
        Ok(lib.into())
    }
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {{
        let s: libloading::Symbol<_> = unsafe { $lib.get(concat!($name, "\0").as_bytes()) }
            .map_err(|e| anyhow!("falta {} en el motor: {e}", $name))?;
        *s
    }};
}

impl Api {
    /// Carga el motor desde la carpeta que contiene `sherpa-onnx-c-api` y `onnxruntime`.
    pub fn load(lib_dir: &Path) -> Result<Arc<Api>> {
        let main = lib_dir.join(LIB_NAME);
        if !main.is_file() {
            bail!("no encuentro {}", main.display());
        }
        let mut libs = Vec::new();
        // onnxruntime primero, para que la API la encuentre ya cargada.
        let ort = lib_dir.join(ORT_NAME);
        if ort.is_file() {
            libs.push(open_lib(&ort)?);
        }
        let lib = open_lib(&main)?;
        let api = Api {
            create_tts: sym!(lib, "SherpaOnnxCreateOfflineTts"),
            destroy_tts: sym!(lib, "SherpaOnnxDestroyOfflineTts"),
            tts_sample_rate: sym!(lib, "SherpaOnnxOfflineTtsSampleRate"),
            tts_num_speakers: sym!(lib, "SherpaOnnxOfflineTtsNumSpeakers"),
            tts_generate: sym!(lib, "SherpaOnnxOfflineTtsGenerateWithConfig"),
            destroy_audio: sym!(lib, "SherpaOnnxDestroyOfflineTtsGeneratedAudio"),
            create_rec: sym!(lib, "SherpaOnnxCreateOfflineRecognizer"),
            destroy_rec: sym!(lib, "SherpaOnnxDestroyOfflineRecognizer"),
            create_stream: sym!(lib, "SherpaOnnxCreateOfflineStream"),
            destroy_stream: sym!(lib, "SherpaOnnxDestroyOfflineStream"),
            accept_waveform: sym!(lib, "SherpaOnnxAcceptWaveformOffline"),
            decode: sym!(lib, "SherpaOnnxDecodeOfflineStream"),
            result_json: sym!(lib, "SherpaOnnxGetOfflineStreamResultAsJson"),
            destroy_json: sym!(lib, "SherpaOnnxDestroyOfflineStreamResultJson"),
            version: sym!(lib, "SherpaOnnxGetVersionStr"),
            _libs: {
                libs.push(lib);
                libs
            },
        };
        Ok(Arc::new(api))
    }

    pub fn version(&self) -> String {
        let p = unsafe { (self.version)() };
        if p.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

/// Guarda las cadenas C vivas mientras se crea el objeto (sherpa-onnx las copia).
#[derive(Default)]
pub struct Strings(Vec<CString>);

impl Strings {
    pub fn s(&mut self, text: &str) -> P {
        let c = CString::new(text.replace('\0', "")).unwrap_or_default();
        let p = c.as_ptr();
        self.0.push(c);
        p
    }
    pub fn path(&mut self, path: &Path) -> P {
        self.s(&path.to_string_lossy())
    }
    pub fn opt(&mut self, text: &str) -> P {
        if text.is_empty() { null() } else { self.s(text) }
    }
}

pub fn threads() -> i32 {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 4) as i32
}

// ------------------------------------------------------------------ TTS

pub struct Tts {
    api: Arc<Api>,
    ptr: *const c_void,
    pub sample_rate: u32,
    pub speakers: i32,
}

// SAFETY: el objeto de sherpa-onnx no depende del hilo que lo creó; quien lo usa lo protege
// con un Mutex para no llamarlo desde dos hilos a la vez.
unsafe impl Send for Tts {}

impl Tts {
    pub fn new(api: Arc<Api>, config: &TtsConfig) -> Result<Tts> {
        let ptr = unsafe { (api.create_tts)(config) };
        if ptr.is_null() {
            bail!("el motor no pudo abrir la voz (archivos dañados o incompletos)");
        }
        let sample_rate = unsafe { (api.tts_sample_rate)(ptr) }.max(1) as u32;
        let speakers = unsafe { (api.tts_num_speakers)(ptr) };
        Ok(Tts { api, ptr, sample_rate, speakers })
    }

    /// Lee `text` y devuelve muestras float (-1..1) y la frecuencia.
    pub fn generate(&self, text: &str, sid: i32, speed: f32, num_steps: i32, extra: &str) -> Result<(Vec<f32>, u32)> {
        let mut st = Strings::default();
        let cfg = GenerationConfig {
            silence_scale: 0.2,
            speed,
            sid,
            reference_audio: null(),
            reference_audio_len: 0,
            reference_sample_rate: 0,
            reference_text: null(),
            num_steps,
            extra: st.opt(extra),
        };
        let text_c = st.s(text);
        let audio = unsafe { (self.api.tts_generate)(self.ptr, text_c, &cfg, None, std::ptr::null_mut()) };
        if audio.is_null() {
            return Ok((Vec::new(), self.sample_rate));
        }
        let out = unsafe {
            let a = &*audio;
            let n = a.n.max(0) as usize;
            let samples = if a.samples.is_null() || n == 0 { Vec::new() } else { std::slice::from_raw_parts(a.samples, n).to_vec() };
            let rate = if a.sample_rate > 0 { a.sample_rate as u32 } else { self.sample_rate };
            (samples, rate)
        };
        unsafe { (self.api.destroy_audio)(audio) };
        Ok(out)
    }
}

impl Drop for Tts {
    fn drop(&mut self) {
        unsafe { (self.api.destroy_tts)(self.ptr) };
    }
}

// ------------------------------------------------------------------ ASR

pub struct Recognizer {
    api: Arc<Api>,
    ptr: *const c_void,
}

// SAFETY: igual que `Tts`.
unsafe impl Send for Recognizer {}

impl Recognizer {
    pub fn new(api: Arc<Api>, config: &OfflineRecognizerConfig) -> Result<Recognizer> {
        let ptr = unsafe { (api.create_rec)(config) };
        if ptr.is_null() {
            bail!("el motor no pudo abrir el modelo de oído (archivos dañados o incompletos)");
        }
        Ok(Recognizer { api, ptr })
    }

    /// Transcribe muestras mono float (-1..1) a `rate` Hz. Devuelve el JSON del resultado.
    pub fn decode(&self, samples: &[f32], rate: u32) -> Result<serde_json::Value> {
        let stream = unsafe { (self.api.create_stream)(self.ptr) };
        if stream.is_null() {
            bail!("no pude preparar el audio");
        }
        let json = unsafe {
            (self.api.accept_waveform)(stream, rate as i32, samples.as_ptr(), samples.len() as i32);
            (self.api.decode)(self.ptr, stream);
            let p = (self.api.result_json)(stream);
            let text = if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() };
            if !p.is_null() {
                (self.api.destroy_json)(p);
            }
            (self.api.destroy_stream)(stream);
            text
        };
        Ok(serde_json::from_str(&json).unwrap_or_else(|_| serde_json::json!({"text": ""})))
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { (self.api.destroy_rec)(self.ptr) };
    }
}

/// Busca la carpeta que contiene la biblioteca principal dentro de `root`.
pub fn find_lib_dir(root: &Path) -> Option<PathBuf> {
    crate_find_file(root, LIB_NAME).and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

fn crate_find_file(root: &Path, name: &str) -> Option<PathBuf> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .find(|e| e.file_type().is_file() && e.file_name().to_string_lossy() == name)
        .map(|e| e.into_path())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los tamaños deben coincidir con c-api.h (punteros de 8 bytes).
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn layout_sizes() {
        assert_eq!(std::mem::size_of::<OfflineWhisperModelConfig>(), 8 * 4 + 4 * 3 + 4);
        assert_eq!(std::mem::size_of::<TtsVitsModelConfig>(), 8 * 4 + 4 * 3 + 4 + 8);
        assert_eq!(std::mem::size_of::<GeneratedAudio>(), 16);
    }

    /// Prueba real con el motor y modelos descargados. Variables:
    /// DINO_TEST_SHERPA_LIB (carpeta con la biblioteca), DINO_TEST_PIPER (carpeta piper),
    /// DINO_TEST_WHISPER (carpeta whisper-tiny).
    #[test]
    #[ignore]
    fn real_engine() {
        let lib = std::env::var("DINO_TEST_SHERPA_LIB").expect("DINO_TEST_SHERPA_LIB");
        let api = Api::load(Path::new(&lib)).unwrap();
        println!("version {}", api.version());
        let piper = PathBuf::from(std::env::var("DINO_TEST_PIPER").unwrap());
        let model = std::fs::read_dir(&piper)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| p.extension().map(|x| x == "onnx").unwrap_or(false))
            .unwrap();
        let mut st = Strings::default();
        let mut cfg: TtsConfig = zeroed();
        cfg.model.vits.model = st.path(&model);
        cfg.model.vits.tokens = st.path(&piper.join("tokens.txt"));
        cfg.model.vits.data_dir = st.path(&piper.join("espeak-ng-data"));
        cfg.model.num_threads = 2;
        cfg.model.provider = st.s("cpu");
        cfg.max_num_sentences = 1;
        let tts = Tts::new(api.clone(), &cfg).unwrap();
        let (samples, rate) = tts.generate("Hola, ¿cómo estás? Mañana será un día soleado.", 0, 1.0, 0, "").unwrap();
        println!("tts: {} muestras a {rate} Hz", samples.len());
        assert!(samples.len() > rate as usize / 2);

        let whisper = PathBuf::from(std::env::var("DINO_TEST_WHISPER").unwrap());
        let mut st = Strings::default();
        let mut rc: OfflineRecognizerConfig = zeroed();
        rc.feat_config.sample_rate = 16000;
        rc.feat_config.feature_dim = 80;
        rc.model_config.whisper.encoder = st.path(&whisper.join("tiny-encoder.int8.onnx"));
        rc.model_config.whisper.decoder = st.path(&whisper.join("tiny-decoder.int8.onnx"));
        rc.model_config.whisper.language = st.s("es");
        rc.model_config.whisper.task = st.s("transcribe");
        rc.model_config.tokens = st.path(&whisper.join("tiny-tokens.txt"));
        rc.model_config.num_threads = 2;
        rc.model_config.provider = st.s("cpu");
        rc.decoding_method = st.s("greedy_search");
        let rec = Recognizer::new(api, &rc).unwrap();
        let res = rec.decode(&samples, rate).unwrap();
        println!("asr: {res}");
        assert!(res["text"].as_str().unwrap_or("").to_lowercase().contains("hola"));
    }
}
