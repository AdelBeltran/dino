//! Palabra de activación (`/ws/despertar`) con Vosk (Kaldi), igual que la versión Python:
//! gramática cerrada (nombre + señuelos + palabras comunes), palabras parciales y umbral de confianza.
//! libvosk se carga en tiempo de ejecución (libloading) desde los binarios oficiales de vosk-api,
//! descargados a `user/motor/vosk`, y el modelo pequeño en español a `user/modelos/vosk`.

use super::deps;
use crate::download;
use crate::paths;
use crate::settings;
use anyhow::{anyhow, bail, Context, Result};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::Query;
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::{c_char, c_float, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MODEL_NAME: &str = "vosk-model-small-es-0.42";
const MODEL_URL: &str = "https://alphacephei.com/vosk/models/vosk-model-small-es-0.42.zip";

/// (url del zip, nombre de la biblioteca) para esta plataforma.
fn lib_asset() -> Option<(&'static str, &'static str)> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(("https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-win64-0.3.45.zip", "libvosk.dll"))
    } else if cfg!(target_os = "macos") {
        // Binario universal (x86_64 + arm64).
        Some(("https://github.com/alphacep/vosk-api/releases/download/v0.3.42/vosk-osx-0.3.42.zip", "libvosk.dylib"))
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(("https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-linux-x86_64-0.3.45.zip", "libvosk.so"))
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(("https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-linux-aarch64-0.3.45.zip", "libvosk.so"))
    } else {
        None
    }
}

pub const WAKE_WORDS: &[(&str, &[&str])] = &[("luna", &["luna", "lunas"]), ("dino", &["dino", "dina"]), ("panter", &["panther"]), ("atlas", &["atlas"])];
const WAKE_DECOYS: &[(&str, &[&str])] = &[
    ("luna", &["una", "lunes", "cuna", "tuna"]),
    ("dino", &["vino", "digno", "lino", "tino", "fino", "divino", "dinero", "di"]),
    ("panter", &["antes", "pantera", "planta", "pan", "tener"]),
    ("atlas", &["altas", "atrás", "hasta", "salas", "latas", "las", "talas", "atas"]),
];
const WAKE_COMMON: &[&str] = &[
    "hola", "oye", "ayer", "hoy", "mi", "tu", "que", "el", "la", "de", "y", "a", "en", "un", "es", "se", "me", "lo", "no", "si", "bien",
    "vine", "hermano", "casa", "por", "favor", "abre", "pon", "dime", "[unk]",
];

fn lookup(table: &[(&str, &'static [&'static str])], key: &str) -> Option<Vec<String>> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| v.iter().map(|s| s.to_string()).collect())
}

pub fn wake_words(mascot: &str) -> Vec<String> {
    lookup(WAKE_WORDS, mascot).unwrap_or_else(|| vec![mascot.to_string()])
}

pub fn wake_grammar(mascot: &str) -> String {
    let mut words = wake_words(mascot);
    words.extend(lookup(WAKE_DECOYS, mascot).unwrap_or_default());
    words.extend(WAKE_COMMON.iter().map(|s| s.to_string()));
    let mut seen = std::collections::HashSet::new();
    words.retain(|w| seen.insert(w.clone()));
    serde_json::to_string(&words).unwrap_or_else(|_| "[]".into())
}

/// Mejor confianza de una palabra de activación dentro del resultado de Vosk.
pub fn wake_confidence(payload: &Value, words: &[String]) -> Option<f64> {
    let list = payload
        .get("result")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .or_else(|| payload.get("partial_result").and_then(Value::as_array))?;
    let mut best: Option<f64> = None;
    for item in list {
        let word = item.get("word").and_then(Value::as_str).unwrap_or("");
        if !words.iter().any(|w| w == word) {
            continue;
        }
        let conf = item.get("conf").and_then(Value::as_f64).unwrap_or(0.0);
        best = Some(best.map_or(conf, |b: f64| b.max(conf)));
    }
    best
}

// ------------------------------------------------------------ libvosk

type ModelNew = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type RecNewGrm = unsafe extern "C" fn(*mut c_void, c_float, *const c_char) -> *mut c_void;
type RecSetInt = unsafe extern "C" fn(*mut c_void, c_int);
type RecAccept = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_int;
type RecResult = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type RecFree = unsafe extern "C" fn(*mut c_void);
type SetLog = unsafe extern "C" fn(c_int);

struct Engine {
    _lib: libloading::Library,
    model: *mut c_void,
    rec_new_grm: RecNewGrm,
    set_words: RecSetInt,
    set_partial_words: RecSetInt,
    accept: RecAccept,
    result: RecResult,
    partial: RecResult,
    rec_free: RecFree,
}

// El modelo de Vosk es de solo lectura y se comparte entre reconocedores (así lo documenta vosk-api).
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

fn load_library(path: &Path) -> Result<libloading::Library> {
    #[cfg(windows)]
    {
        // Busca las DLL que acompañan a libvosk (libstdc++, libgcc, winpthread) en su misma carpeta.
        let lib = unsafe { libloading::os::windows::Library::load_with_flags(path, libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH) }?;
        Ok(lib.into())
    }
    #[cfg(not(windows))]
    {
        Ok(unsafe { libloading::Library::new(path) }?)
    }
}

impl Engine {
    fn load(lib_path: &Path, model_dir: &Path) -> Result<Self> {
        let lib = load_library(lib_path).context("no pude cargar libvosk")?;
        unsafe {
            let set_log: SetLog = *lib.get::<SetLog>(b"vosk_set_log_level\0")?;
            set_log(-1);
            let model_new: ModelNew = *lib.get::<ModelNew>(b"vosk_model_new\0")?;
            let engine = Engine {
                rec_new_grm: *lib.get::<RecNewGrm>(b"vosk_recognizer_new_grm\0")?,
                set_words: *lib.get::<RecSetInt>(b"vosk_recognizer_set_words\0")?,
                set_partial_words: *lib.get::<RecSetInt>(b"vosk_recognizer_set_partial_words\0")?,
                accept: *lib.get::<RecAccept>(b"vosk_recognizer_accept_waveform\0")?,
                result: *lib.get::<RecResult>(b"vosk_recognizer_result\0")?,
                partial: *lib.get::<RecResult>(b"vosk_recognizer_partial_result\0")?,
                rec_free: *lib.get::<RecFree>(b"vosk_recognizer_free\0")?,
                model: std::ptr::null_mut(),
                _lib: lib,
            };
            let dir = CString::new(model_dir.to_string_lossy().as_bytes()).map_err(|_| anyhow!("ruta inválida"))?;
            let model = model_new(dir.as_ptr());
            if model.is_null() {
                bail!("Falta el oído para despertar.");
            }
            Ok(Engine { model, ..engine })
        }
    }
}

/// Reconocedor de una conexión (vive en su propio hilo: Kaldi no es asíncrono).
struct Recognizer {
    engine: Arc<Engine>,
    ptr: *mut c_void,
}

impl Recognizer {
    fn new(engine: Arc<Engine>, rate: f32, grammar: &str) -> Result<Self> {
        let g = CString::new(grammar).map_err(|_| anyhow!("gramática inválida"))?;
        let ptr = unsafe { (engine.rec_new_grm)(engine.model, rate, g.as_ptr()) };
        if ptr.is_null() {
            bail!("No pude preparar el oído para despertar.");
        }
        unsafe {
            (engine.set_words)(ptr, 1);
            (engine.set_partial_words)(ptr, 1);
        }
        Ok(Self { engine, ptr })
    }

    /// Devuelve (frase terminada, JSON del resultado).
    fn accept(&mut self, chunk: &[u8]) -> (bool, String) {
        let even = &chunk[..chunk.len() / 2 * 2];
        unsafe {
            let code = (self.engine.accept)(self.ptr, even.as_ptr() as *const c_char, even.len() as c_int);
            let done = code == 1;
            let raw = if done { (self.engine.result)(self.ptr) } else { (self.engine.partial)(self.ptr) };
            let text = if raw.is_null() { String::new() } else { CStr::from_ptr(raw).to_string_lossy().into_owned() };
            (done, text)
        }
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { (self.engine.rec_free)(self.ptr) }
    }
}

// ------------------------------------------------------------ descarga y carga

static ENGINE: tokio::sync::OnceCell<Arc<Engine>> = tokio::sync::OnceCell::const_new();

fn engine_dir() -> PathBuf {
    paths::engines_dir().join("vosk")
}

fn model_dir() -> PathBuf {
    paths::models_dir().join("vosk").join(MODEL_NAME)
}

fn http() -> reqwest::Client {
    crate::state::GLOBAL.get().map(|s| s.http().clone()).unwrap_or_default()
}

async fn fetch_and_extract(url: &str, into: &Path) -> Result<()> {
    let name = url.rsplit('/').next().unwrap_or("descarga.zip");
    let archive = into.join(name);
    let ctl = download::Control::new();
    match download::fetch(&http(), url, &archive, None, &ctl).await? {
        download::Outcome::Done => {}
        _ => bail!("la descarga se detuvo"),
    }
    let (a, i) = (archive.clone(), into.to_path_buf());
    tokio::task::spawn_blocking(move || download::extract(&a, &i)).await??;
    let _ = tokio::fs::remove_file(&archive).await;
    Ok(())
}

async fn ensure_files() -> Result<(PathBuf, PathBuf)> {
    let (url, lib_name) = lib_asset().ok_or_else(|| anyhow!("El oído para despertar no está disponible en este equipo."))?;
    let dir = engine_dir();
    let lib = match download::find_file(&dir, lib_name) {
        Some(p) => p,
        None => {
            tracing::info!("despertar: descargando libvosk");
            fetch_and_extract(url, &dir).await.context("no pude descargar el oído para despertar")?;
            download::find_file(&dir, lib_name).ok_or_else(|| anyhow!("Falta el oído para despertar."))?
        }
    };
    let model = model_dir();
    if !model.join("am").is_dir() {
        tracing::info!("despertar: descargando el modelo {MODEL_NAME}");
        let parent = model.parent().map(Path::to_path_buf).unwrap_or_else(|| paths::models_dir().join("vosk"));
        fetch_and_extract(MODEL_URL, &parent).await.context("no pude descargar el modelo del oído para despertar")?;
        if !model.join("am").is_dir() {
            bail!("Falta el oído para despertar.");
        }
    }
    Ok((lib, model))
}

async fn get_engine() -> Result<Arc<Engine>> {
    ENGINE
        .get_or_try_init(|| async {
            let (lib, model) = ensure_files().await?;
            let engine = tokio::task::spawn_blocking(move || Engine::load(&lib, &model)).await??;
            tracing::info!("oido local listo");
            Ok::<_, anyhow::Error>(Arc::new(engine))
        })
        .await
        .cloned()
}

/// ¿Ya está descargado el oído para despertar?
pub fn installed() -> bool {
    lib_asset().map(|(_, n)| download::find_file(&engine_dir(), n).is_some()).unwrap_or(false) && model_dir().join("am").is_dir()
}

// ------------------------------------------------------------ umbral

fn wake_threshold() -> f64 {
    static CACHE: parking_lot::Mutex<Option<(Instant, f64)>> = parking_lot::Mutex::new(None);
    let mut cache = CACHE.lock();
    if let Some((at, v)) = *cache {
        if at.elapsed() < Duration::from_secs(2) {
            return v;
        }
    }
    let identity = settings::read_identity();
    let v = identity.get("umbralActivacion").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()).unwrap_or(settings::WAKE_MIN_CONF);
    *cache = Some((Instant::now(), v));
    v
}

// ------------------------------------------------------------ websocket

pub async fn handler(ws: WebSocketUpgrade, Query(q): Query<HashMap<String, String>>) -> Response {
    let mascota = q.get("mascota").cloned().filter(|m| !m.is_empty()).unwrap_or_else(|| settings::DEFAULT_MASCOT.to_string());
    let rate = q.get("rate").and_then(|r| r.parse::<f32>().ok()).filter(|r| *r > 0.0).unwrap_or(48_000.0);
    let app = q.get("app").cloned().unwrap_or_default();
    ws.on_upgrade(move |socket| wake_socket(socket, mascota, rate, app))
}

async fn send(socket: &mut WebSocket, v: Value) -> bool {
    socket.send(Message::Text(v.to_string().into())).await.is_ok()
}

async fn wake_socket(mut socket: WebSocket, mascota: String, rate: f32, app: String) {
    if app != "1" {
        let _ = socket.close().await;
        return;
    }
    if settings::setup_needed() {
        send(&mut socket, json!({"error": "setup"})).await;
        let _ = socket.close().await;
        return;
    }
    if deps::pc_bound_mismatch() {
        send(&mut socket, json!({"error": "pc"})).await;
        let _ = socket.close().await;
        return;
    }
    // Carga (y si hace falta descarga) el oído. Mientras tanto se descarta el audio que llega.
    let loading = tokio::spawn(get_engine());
    tokio::pin!(loading);
    let engine = loop {
        tokio::select! {
            r = &mut loading => break r.map_err(|e| anyhow!(e.to_string())).and_then(|r| r),
            m = socket.next() => match m {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return,
                _ => {}
            },
        }
    };
    let words = wake_words(&mascota);
    let grammar = wake_grammar(&mascota);
    let engine = match engine {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("despertar: {e:#}");
            send(&mut socket, json!({"error": e.to_string()})).await;
            let _ = socket.close().await;
            return;
        }
    };

    // Hilo del reconocedor.
    let (chunk_tx, chunk_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (res_tx, mut res_rx) = tokio::sync::mpsc::unbounded_channel::<(bool, String)>();
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<Result<()>>();
    std::thread::Builder::new()
        .name("dino-despertar".into())
        .spawn(move || {
            let mut rec = match Recognizer::new(engine, rate, &grammar) {
                Ok(r) => {
                    let _ = ready_tx.send(Ok(()));
                    r
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            while let Ok(chunk) = chunk_rx.recv() {
                if res_tx.send(rec.accept(&chunk)).is_err() {
                    break;
                }
            }
        })
        .ok();
    match ready_rx.await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            send(&mut socket, json!({"error": e.to_string()})).await;
            let _ = socket.close().await;
            return;
        }
        Err(_) => {
            send(&mut socket, json!({"error": "No pude preparar el oído para despertar."})).await;
            let _ = socket.close().await;
            return;
        }
    }
    if !send(&mut socket, json!({"listo": true, "palabras": words})).await {
        return;
    }
    let mut fired = false;
    loop {
        tokio::select! {
            m = socket.next() => match m {
                Some(Ok(Message::Binary(b))) => {
                    if chunk_tx.send(b.to_vec()).is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Text(_))) | Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => {}
                _ => break,
            },
            r = res_rx.recv() => {
                let Some((done, raw)) = r else { break };
                let payload: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                let heard = link_text(&payload, if done { "text" } else { "partial" });
                let meeting = deps::meeting_active();
                if done && meeting {
                    fired = false;
                    continue;
                }
                let conf = wake_confidence(&payload, &words);
                let minimo = wake_threshold();
                match conf {
                    Some(c) if !fired && c >= minimo && !meeting => {
                        fired = true;
                        tracing::info!("despertar: {heard:?} {c:.2}");
                        if !send(&mut socket, json!({"nombre": mascota})).await {
                            break;
                        }
                    }
                    Some(c) if done && c < minimo => tracing::debug!("despertar bajo: {heard:?} {c:.2}"),
                    _ => {}
                }
                if done {
                    fired = false;
                }
            }
        }
    }
    drop(chunk_tx);
}

fn link_text(payload: &Value, key: &str) -> String {
    payload.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}
