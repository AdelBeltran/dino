//! Modelo de texto local: descarga modelos GGUF y arranca `llama-server` (llama.cpp),
//! que expone una API compatible con OpenAI en 127.0.0.1.
//! Port de server.py (LOCAL_MODELS, descargas, calentado, pasos del motor y `/api/local/*`).

pub mod engine;
pub mod found;

use crate::download::{self, Control, Outcome};
use crate::error::{ApiError, ApiResult};
use crate::paths;
use crate::settings;
use crate::state::AppState;
use axum::body::Bytes;
use axum::routing::{get, post};
use axum::{Json, Router};
use engine::{BRAIN, EAR};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ catálogo

/// Un modelo de texto local (GGUF Q4_K_M). Tamaños comprobados con HEAD en Hugging Face.
#[derive(Debug, Clone, Copy)]
pub struct LocalModel {
    pub id: &'static str,
    pub nombre: &'static str,
    pub archivo: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    /// Memoria RAM total mínima recomendada.
    pub ram: u64,
    pub descripcion: &'static str,
    pub idiomas: &'static [&'static str],
}

const MULTI: &[&str] = &["es", "en", "hi", "pt", "fr", "de", "it", "zh", "ja"];

/// El primero es el predeterminado.
pub const LOCAL_MODELS: &[LocalModel] = &[
    LocalModel {
        id: "qwen3.5:4b",
        nombre: "Qwen3.5 4B",
        archivo: "Qwen3.5-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
        bytes: 2_740_937_888,
        ram: 8_000_000_000,
        descripcion: "Equilibrado: rápido, usa herramientas y habla bien español. El recomendado para la mayoría.",
        idiomas: MULTI,
    },
    LocalModel {
        id: "qwen3.5:2b",
        nombre: "Qwen3.5 2B",
        archivo: "Qwen3.5-2B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/resolve/main/Qwen3.5-2B-Q4_K_M.gguf",
        bytes: 1_280_835_840,
        ram: 4_000_000_000,
        descripcion: "Muy ligero, para PCs con poca memoria. Responde rápido pero razona menos.",
        idiomas: MULTI,
    },
    LocalModel {
        id: "gemma4:e2b",
        nombre: "Gemma 4 E2B",
        archivo: "gemma-4-E2B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/main/gemma-4-E2B-it-Q4_K_M.gguf",
        bytes: 3_106_738_272,
        ram: 6_000_000_000,
        descripcion: "De Google, pensado para portátiles: ligero y con buen español.",
        idiomas: &["es", "en", "hi", "pt", "fr", "de", "it", "ja", "ko"],
    },
    LocalModel {
        id: "gemma4:e4b",
        nombre: "Gemma 4 E4B",
        archivo: "gemma-4-E4B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E4B-it-GGUF/resolve/main/gemma-4-E4B-it-Q4_K_M.gguf",
        bytes: 4_977_171_584,
        ram: 12_000_000_000,
        descripcion: "De Google, más capaz que E2B y todavía ágil. Muy bueno escribiendo y traduciendo.",
        idiomas: &["es", "en", "hi", "pt", "fr", "de", "it", "ja", "ko"],
    },
    LocalModel {
        id: "qwen3.5:9b",
        nombre: "Qwen3.5 9B",
        archivo: "Qwen3.5-9B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf",
        bytes: 5_680_522_464,
        ram: 12_000_000_000,
        descripcion: "Más inteligente que el 4B, con mejores respuestas largas. Pide un PC mediano.",
        idiomas: MULTI,
    },
    LocalModel {
        id: "gemma4:12b",
        nombre: "Gemma 4 12B",
        archivo: "gemma-4-12b-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-12b-it-GGUF/resolve/main/gemma-4-12b-it-Q4_K_M.gguf",
        bytes: 7_121_861_440,
        ram: 16_000_000_000,
        descripcion: "De Google, conversación muy natural y gran nivel en muchos idiomas.",
        idiomas: &["es", "en", "hi", "pt", "fr", "de", "it", "ja", "ko", "zh", "ar"],
    },
    LocalModel {
        id: "gpt-oss:20b",
        nombre: "gpt-oss 20B",
        archivo: "gpt-oss-20b-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gpt-oss-20b-GGUF/resolve/main/gpt-oss-20b-Q4_K_M.gguf",
        bytes: 11_624_759_488,
        ram: 20_000_000_000,
        descripcion: "De OpenAI, abierto. Razona bien y es rápido para su tamaño (mezcla de expertos).",
        idiomas: &["en", "es", "pt", "fr", "de", "it"],
    },
    LocalModel {
        id: "qwen3.6:27b",
        nombre: "Qwen3.6 27B",
        archivo: "Qwen3.6-27B-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.6-27B-GGUF/resolve/main/Qwen3.6-27B-Q4_K_M.gguf",
        bytes: 16_817_244_384,
        ram: 32_000_000_000,
        descripcion: "Muy capaz para tareas difíciles. Va mejor con una tarjeta gráfica potente.",
        idiomas: MULTI,
    },
    LocalModel {
        id: "qwen3-coder:30b",
        nombre: "Qwen3 Coder 30B-A3B",
        archivo: "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF/resolve/main/Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf",
        bytes: 18_556_689_568,
        ram: 32_000_000_000,
        descripcion: "Especialista en programación y comandos. Rápido porque sólo activa una parte (3B).",
        idiomas: &["en", "es", "zh", "pt", "fr", "de"],
    },
    LocalModel {
        id: "qwen3.6:35b-a3b",
        nombre: "Qwen3.6 35B-A3B",
        archivo: "Qwen3.6-35B-A3B-UD-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3.6-35B-A3B-GGUF/resolve/main/Qwen3.6-35B-A3B-UD-Q4_K_M.gguf",
        bytes: 22_134_528_992,
        ram: 32_000_000_000,
        descripcion: "El más fuerte del catálogo: multilingüe, usa herramientas y sigue rápido (mezcla de expertos).",
        idiomas: MULTI,
    },
];

pub const DEFAULT_ID: &str = "qwen3.5:4b";

pub fn model_by_id(id: &str) -> Option<&'static LocalModel> {
    let wanted = id.trim();
    LOCAL_MODELS.iter().find(|m| m.id == wanted).or_else(|| found::by_id(wanted))
}

pub fn model_path(model: &LocalModel) -> PathBuf {
    paths::models_dir().join(model.archivo)
}

fn part_bytes(model: &LocalModel) -> u64 {
    std::fs::metadata(download::part_path(&model_path(model))).map(|m| m.len()).unwrap_or(0)
}

fn pause_path(model: &LocalModel) -> PathBuf {
    let safe: String = model.id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    paths::models_dir().join(format!("{safe}.pausa"))
}

fn mark_pause(model: &LocalModel) {
    let p = pause_path(model);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(p, "pausa\n");
}

fn clear_pause(model: &LocalModel) {
    let _ = std::fs::remove_file(pause_path(model));
}

pub fn progress(got: u64, expected: u64) -> u8 {
    if expected == 0 {
        return 0;
    }
    ((got as u128 * 100 / expected as u128).min(99)) as u8
}

pub fn model_installed(model: &LocalModel) -> bool {
    std::fs::metadata(model_path(model)).map(|m| m.is_file() && m.len() + 4096 >= model.bytes).unwrap_or(false)
}

fn chosen_file() -> PathBuf {
    paths::models_dir().join("elegido.json")
}

/// Id del modelo local elegido.
pub fn chosen_id() -> String {
    paths::read_json(&chosen_file()).get("id").and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn write_chosen_id(id: &str) -> std::io::Result<()> {
    let p = chosen_file();
    if id.is_empty() {
        let _ = std::fs::remove_file(p);
        return Ok(());
    }
    paths::write_json_atomic(&p, &json!({ "id": id }))
}

pub fn chosen_model() -> Option<&'static LocalModel> {
    model_by_id(&chosen_id())
}

/// ¿El modelo local elegido está descargado?
pub fn chosen_installed() -> bool {
    chosen_model().map(model_installed).unwrap_or(false)
}

fn assert_local_file(model: &LocalModel) -> ApiResult<()> {
    use std::io::Read;
    let path = model_path(model);
    if !path.is_file() {
        return Err(ApiError::bad("falta-modelo"));
    }
    let size = std::fs::metadata(&path).map_err(|_| ApiError::bad("modelo-invalido"))?.len();
    let mut magic = [0u8; 4];
    std::fs::File::open(&path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map_err(|_| ApiError::bad("modelo-invalido"))?;
    if size + 4096 < model.bytes {
        return Err(ApiError::bad("modelo-incompleto"));
    }
    if &magic != b"GGUF" {
        return Err(ApiError::bad("modelo-invalido"));
    }
    Ok(())
}

// ------------------------------------------------------------------ estado de descarga

#[derive(Default)]
struct DlState {
    id: String,
    /// idle | descargando | pausado | error | listo
    estado: String,
    detalle: String,
    recibidos: u64,
    /// "" | pausar | cancelar
    orden: String,
    ctl: Option<Arc<Control>>,
}

static DL: Lazy<Mutex<DlState>> = Lazy::new(|| Mutex::new(DlState { estado: "idle".into(), ..Default::default() }));

fn dl_set(id: &str, estado: &str, detalle: &str, recibidos: u64) {
    let mut g = DL.lock();
    g.id = id.to_string();
    g.estado = estado.to_string();
    g.detalle = detalle.to_string();
    g.recibidos = recibidos;
    g.orden.clear();
    g.ctl = None;
}

fn downloading() -> bool {
    DL.lock().estado == "descargando"
}

fn model_row(model: &LocalModel, chosen: &str) -> Value {
    let installed = model_installed(model);
    let expected = model.bytes;
    let (mut estado, mut detalle, mut porcentaje, mut recibidos, mut orden) = ("idle".to_string(), String::new(), 0u8, 0u64, String::new());
    {
        let g = DL.lock();
        if g.id == model.id {
            orden = g.orden.clone();
            let live = g.ctl.as_ref().map(|c| c.got.load(Ordering::Relaxed)).unwrap_or(0);
            match g.estado.as_str() {
                "descargando" | "pausado" => {
                    estado = g.estado.clone();
                    recibidos = g.recibidos.max(live).max(part_bytes(model));
                    porcentaje = progress(recibidos, expected);
                }
                "error" => {
                    estado = "error".into();
                    detalle = if g.detalle.is_empty() { "fail".into() } else { g.detalle.clone() };
                }
                _ => {}
            }
        }
    }
    if installed && estado != "descargando" && estado != "pausado" {
        estado = "listo".into();
        porcentaje = 100;
        recibidos = expected;
        detalle.clear();
        orden.clear();
    } else if estado == "idle" && !installed && pause_path(model).is_file() {
        estado = "pausado".into();
        recibidos = part_bytes(model);
        porcentaje = progress(recibidos, expected);
    }
    json!({
        "id": model.id,
        "nombre": model.nombre,
        "bytes": model.bytes,
        "ram": model.ram,
        "recibidos": recibidos,
        "instalado": installed,
        "estado": estado,
        "detalle": detalle,
        "porcentaje": porcentaje,
        "orden": orden,
        "elegido": installed && model.id == chosen,
        "descripcion": model.descripcion,
        "idiomas": model.idiomas,
        "externo": found::is_external(model),
        "origen": if found::is_external(model) { found::origin(model) } else { "" },
        "ruta": if found::is_external(model) { model.archivo } else { "" },
    })
}

/// `{"modelos": [...], ...campos del primero}` como en Python.
pub fn local_model_status() -> Value {
    let chosen = chosen_id();
    let own: Vec<Value> = LOCAL_MODELS.iter().map(|m| model_row(m, &chosen)).collect();
    // Los que ya están en el PC (Ollama, LM Studio…) van primero: se usan sin descargar nada.
    let rows: Vec<Value> = found::list().into_iter().map(|m| model_row(m, &chosen)).chain(own.iter().cloned()).collect();
    let mut out = match own.first() {
        Some(Value::Object(first)) => first.clone(),
        _ => Map::new(),
    };
    out.insert("modelos".into(), Value::Array(rows));
    Value::Object(out)
}

/// Descarga (o reanuda) un modelo. Pausa/cancela con la `orden` del estado.
async fn pull_model(model: &'static LocalModel) {
    let dest = model_path(model);
    let part = download::part_path(&dest);
    let expected = model.bytes;
    clear_pause(model);
    let already = part_bytes(model);
    if already >= expected && part.is_file() {
        if std::fs::rename(&part, &dest).is_ok() {
            dl_set(model.id, "listo", "", expected);
            return;
        }
    }
    let ctl = Control::new();
    {
        let mut g = DL.lock();
        g.id = model.id.to_string();
        g.estado = "descargando".into();
        g.detalle.clear();
        g.recibidos = already;
        g.ctl = Some(ctl.clone());
        // Una orden que llegó antes de arrancar se respeta.
        match g.orden.as_str() {
            "pausar" => ctl.pause.store(true, Ordering::Relaxed),
            "cancelar" => ctl.cancel.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
    // Vigilante: si la red se queda colgada 2 minutos sin datos, se corta como error.
    let stalled = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    {
        let (ctl, stalled, done) = (ctl.clone(), stalled.clone(), done.clone());
        tokio::spawn(async move {
            let mut last = ctl.got.load(Ordering::Relaxed);
            let mut since = Instant::now();
            while !done.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let now = ctl.got.load(Ordering::Relaxed);
                if now != last {
                    last = now;
                    since = Instant::now();
                } else if since.elapsed() > Duration::from_secs(120) {
                    stalled.store(true, Ordering::Relaxed);
                    ctl.pause.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
    }
    let http = crate::state::global().http().clone();
    let result = download::fetch(&http, model.url, &dest, Some(expected), &ctl).await;
    done.store(true, Ordering::Relaxed);
    let order = DL.lock().orden.clone();
    let got = part_bytes(model);
    match result {
        Ok(Outcome::Done) => dl_set(model.id, "listo", "", expected),
        _ if order == "cancelar" || matches!(result, Ok(Outcome::Cancelled)) => {
            let _ = std::fs::remove_file(&part);
            clear_pause(model);
            dl_set(model.id, "idle", "", 0);
        }
        Ok(Outcome::Paused) if !stalled.load(Ordering::Relaxed) => {
            mark_pause(model);
            dl_set(model.id, "pausado", "", got);
        }
        other => {
            if let Err(e) = other {
                tracing::warn!("descarga modelo local {}: {e}", model.id);
            }
            if got == 0 {
                let _ = std::fs::remove_file(&part);
            }
            dl_set(model.id, "error", "fail", got);
        }
    }
}

fn start_pull(model: &'static LocalModel) {
    {
        let mut g = DL.lock();
        g.id = model.id.to_string();
        g.estado = "descargando".into();
        g.detalle.clear();
        g.orden.clear();
        g.recibidos = part_bytes(model);
        g.ctl = None;
    }
    engine::spawn(pull_model(model));
}

/// Al arrancar: retoma la descarga que quedó a medias (salvo si el usuario la pausó).
pub fn resume_local_download() {
    if downloading() {
        return;
    }
    for model in LOCAL_MODELS {
        if model_installed(model) || part_bytes(model) == 0 || pause_path(model).is_file() {
            continue;
        }
        if !review_bool(model) {
            continue;
        }
        start_pull(model);
        return;
    }
}

// ------------------------------------------------------------------ requisitos

pub fn pc_memory() -> (u64, u64) {
    download::memory()
}

pub fn pc_disk_free() -> u64 {
    download::disk_free(&paths::models_dir())
}

fn review_bool(model: &LocalModel) -> bool {
    review_local_model(model).get("puede").and_then(Value::as_bool).unwrap_or(false)
}

pub fn review_local_model(model: &LocalModel) -> Value {
    let (ram_total, _) = pc_memory();
    let disk_free = pc_disk_free();
    let ram_min = model.ram;
    let disk_min = model.bytes.saturating_sub(part_bytes(model)) + 500_000_000;
    let ram_ok = ram_min > 0 && ram_total > 0 && ram_total >= ram_min;
    let disk_ok = disk_free >= disk_min;
    json!({
        "id": model.id,
        "nombre": model.nombre,
        "puede": ram_ok && disk_ok,
        "ramOk": ram_ok,
        "discoOk": disk_ok,
        "ramMin": ram_min,
        "ramTotal": ram_total,
        "discoMin": disk_min,
        "discoLibre": disk_free,
    })
}

/// El modelo más grande que cabe en este PC (Botito).
pub fn recommend_local_model() -> Value {
    let reviews: Vec<Value> = LOCAL_MODELS.iter().map(review_local_model).collect();
    let best = pick_best(&reviews);
    match best {
        Some(b) => json!({"recomendado": b["id"], "nombre": b["nombre"], "puede": true, "revisiones": reviews}),
        None => json!({"recomendado": "", "nombre": "", "puede": false, "revisiones": reviews}),
    }
}

fn pick_best(reviews: &[Value]) -> Option<&Value> {
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    reviews
        .iter()
        .filter(|r| r.get("puede").and_then(Value::as_bool).unwrap_or(false))
        .max_by_key(|r| (n(r, "ramMin"), n(r, "discoMin")))
}

// ------------------------------------------------------------------ calentado

/// Fábricas de los mensajes con que se calienta el motor (las registra el chat / la llamada):
/// así las instrucciones del sistema ya quedan procesadas antes del primer mensaje.
pub type PayloadFn = fn() -> Value;
static WARMERS: Lazy<RwLock<(Option<PayloadFn>, Option<PayloadFn>)>> = Lazy::new(|| RwLock::new((None, None)));
/// Avisos a otros módulos (oído/voz local) cuando el motor local arranca (`true`) o se apaga (`false`).
static ENGINE_HOOKS: Lazy<RwLock<Vec<fn(bool)>>> = Lazy::new(|| RwLock::new(Vec::new()));

/// Registra el payload de calentado del chat y, opcional, el de la llamada.
pub fn set_warm_payloads(chat: Option<PayloadFn>, call: Option<PayloadFn>) {
    let mut w = WARMERS.write();
    if chat.is_some() {
        w.0 = chat;
    }
    if call.is_some() {
        w.1 = call;
    }
}

/// Se llama con `true` al arrancar el motor local y `false` al apagarlo.
pub fn on_engine_change(f: fn(bool)) {
    ENGINE_HOOKS.write().push(f);
}

fn notify(on: bool) {
    let hooks = ENGINE_HOOKS.read().clone();
    for h in hooks {
        h(on);
    }
}

struct Warm {
    gen: u64,
    listo: bool,
    error: String,
    fase: String,
}

static WARM: Lazy<Mutex<Warm>> = Lazy::new(|| Mutex::new(Warm { gen: 0, listo: true, error: String::new(), fase: String::new() }));

fn warm_current(gen: u64) -> bool {
    WARM.lock().gen == gen
}

fn warm_phase(gen: u64, name: &str) {
    let mut w = WARM.lock();
    if w.gen == gen {
        w.fase = name.into();
    }
}

async fn wait_engine(server: &engine::LlamaServer, gen: u64, seconds: u64) -> bool {
    let mut deadline: Option<Instant> = None;
    while warm_current(gen) {
        let st = server.status();
        if st.estado == "listo" {
            return true;
        }
        if st.estado == "error" {
            return false;
        }
        if st.estado == "descargando-motor" || st.estado == "instalando" {
            deadline = None;
        } else {
            let d = *deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(seconds));
            if Instant::now() >= d {
                return false;
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    false
}

fn warm_fail(server: &engine::LlamaServer) -> String {
    let st = server.status();
    if st.estado == "error" {
        if st.detalle.is_empty() { "no-cargo".into() } else { st.detalle }
    } else {
        "tiempo".into()
    }
}

fn default_chat_warm() -> Value {
    json!({"messages": [{"role": "user", "content": "."}]})
}

fn warm_body(make: PayloadFn) -> Value {
    let mut body = make();
    if let Value::Object(m) = &mut body {
        m.insert("model".into(), json!("local"));
        m.insert("stream".into(), json!(false));
        m.insert("max_tokens".into(), json!(1));
        m.entry("temperature").or_insert(json!(0.4));
    }
    body
}

/// WAV PCM16 mono de silencio.
fn silent_wav(rate: u32, seconds: f32) -> Vec<u8> {
    let samples = (rate as f32 * seconds) as u32;
    let data_len = samples * 2;
    let mut v = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    v.resize(44 + data_len as usize, 0);
    v
}

/// Pasa un WAV a texto con el oído llama.cpp (Qwen3-ASR). Devuelve sólo lo que se dijo.
pub async fn transcribe(wav: &[u8]) -> anyhow::Result<String> {
    use base64::Engine as _;
    let payload = json!({
        "messages": [{"role": "user", "content": [{"type": "input_audio", "input_audio": {"data": base64::engine::general_purpose::STANDARD.encode(wav), "format": "wav"}}]}],
        "temperature": 0,
        "max_tokens": 400,
    });
    let data = EAR.post("/chat/completions", &payload, Duration::from_secs(60)).await?;
    let text = data["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string();
    Ok(clean_asr(&text))
}

fn clean_asr(text: &str) -> String {
    let t = match text.split_once("<asr_text>") {
        Some((_, rest)) => rest,
        None => text,
    };
    t.replace("</asr_text>", "").trim().to_string()
}

/// Arranca el oído llama.cpp (modelo + mmproj). Lo usa la voz local si su oído es Qwen3-ASR.
pub fn start_ear(model: PathBuf, mmproj: PathBuf) {
    EAR.start(model, "oido", vec!["--mmproj".into(), mmproj.to_string_lossy().into_owned()]);
}

pub fn stop_ear() {
    EAR.stop();
}

async fn warm_local_engines(gen: u64) {
    let mut error = String::new();
    'work: {
        warm_phase(gen, "modelo");
        if !wait_engine(&BRAIN, gen, 420).await {
            if warm_current(gen) {
                error = warm_fail(&BRAIN);
            }
            break 'work;
        }
        warm_phase(gen, "chat");
        let (chat, call) = *WARMERS.read();
        let body = warm_body(chat.unwrap_or(default_chat_warm));
        if let Err(e) = BRAIN.post("/chat/completions", &body, Duration::from_secs(180)).await {
            tracing::warn!("calentar chat local: {e}");
            error = e.to_string().trim().chars().take(240).collect();
            if error.is_empty() {
                error = "calentar".into();
            }
            break 'work;
        }
        if !crate::voice::ear_installed() {
            break 'work;
        }
        if engine::ear_in_use() {
            warm_phase(gen, "oido");
            if !wait_engine(&EAR, gen, 180).await {
                if warm_current(gen) {
                    error = warm_fail(&EAR);
                }
                break 'work;
            }
        }
        warm_phase(gen, "llamada");
        if let Some(call) = call {
            if let Err(e) = BRAIN.post("/chat/completions", &warm_body(call), Duration::from_secs(180)).await {
                tracing::warn!("calentar llamada local: {e}");
                error = e.to_string().trim().chars().take(240).collect();
                break 'work;
            }
        }
        if engine::ear_in_use() {
            if let Err(e) = transcribe(&silent_wav(16000, 1.0)).await {
                tracing::warn!("calentar oído local: {e}");
                error = e.to_string().trim().chars().take(240).collect();
                break 'work;
            }
        }
    }
    let mut w = WARM.lock();
    if w.gen == gen {
        w.listo = true;
        w.error = error;
        w.fase.clear();
    }
}

pub fn local_warm_done() -> bool {
    WARM.lock().listo
}

pub fn local_warm_error() -> String {
    let w = WARM.lock();
    if w.listo { w.error.clone() } else { String::new() }
}

/// 0..100 del tramo de instrucciones que el motor está procesando, leído de su registro.
pub fn prompt_progress(log_name: &str) -> u8 {
    let Ok(bytes) = std::fs::read(engine::log_path(log_name)) else { return 0 };
    let start = bytes.len().saturating_sub(6000);
    parse_prompt_progress(&String::from_utf8_lossy(&bytes[start..]))
}

fn parse_prompt_progress(text: &str) -> u8 {
    static RE: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"progress = ([0-9.]+)").unwrap());
    RE.captures_iter(text)
        .last()
        .and_then(|c| c[1].parse::<f64>().ok())
        .map(|v| (v * 100.0).round().clamp(0.0, 100.0) as u8)
        .unwrap_or(0)
}

/// Pasos del arranque local y un porcentaje único de lo que falta.
pub fn local_engine_steps() -> (Vec<Value>, u8) {
    let brain = BRAIN.status();
    let ear = EAR.status();
    let (fase, done) = {
        let w = WARM.lock();
        (w.fase.clone(), w.listo)
    };
    let ear_on = crate::voice::ear_installed();
    compute_steps(&brain, &ear, &fase, done, ear_on, || prompt_progress("motor.log"), || prompt_progress("oido.log"))
}

fn compute_steps(
    brain: &engine::EngineState,
    ear: &engine::EngineState,
    fase: &str,
    done: bool,
    ear_installed: bool,
    chat_progress: impl Fn() -> u8,
    call_progress: impl Fn() -> u8,
) -> (Vec<Value>, u8) {
    let mut steps: Vec<(&'static str, &'static str, u8)> = Vec::new();
    let bs = brain.estado.as_str();
    let es = ear.estado.as_str();
    if bs == "descargando-motor" {
        steps.push(("motor", "activo", brain.porcentaje));
    } else if bs == "instalando" {
        steps.push(("runtime", "activo", brain.porcentaje));
    }
    let model_ready = bs == "listo";
    match bs {
        "descargando-motor" | "instalando" | "apagado" => steps.push(("modelo", "espera", 0)),
        "error" => steps.push(("modelo", "error", 0)),
        "listo" => steps.push(("modelo", "listo", 100)),
        _ => steps.push(("modelo", "activo", 0)),
    }
    if model_ready && (done || matches!(fase, "oido" | "llamada" | "voz")) {
        steps.push(("chat", "listo", 100));
    } else if fase == "chat" && !done {
        steps.push(("chat", "activo", chat_progress()));
    } else {
        steps.push(("chat", "espera", 0));
    }
    let ear_llama = !matches!(es, "" | "apagado");
    if ear_installed || ear_llama {
        if es == "error" {
            steps.push(("oido", "error", 0));
        } else if es == "listo" || (!ear_llama && model_ready && (done || fase == "llamada")) {
            // Sin oído llama.cpp, el oído de la voz local carga en el propio Dino.
            steps.push(("oido", "listo", 100));
        } else if matches!(es, "cargando" | "descargando-motor" | "instalando") {
            steps.push(("oido", "activo", if es == "cargando" { 0 } else { ear.porcentaje }));
        } else {
            steps.push(("oido", "espera", 0));
        }
        if model_ready && (done || fase == "voz") {
            steps.push(("llamada", "listo", 100));
        } else if fase == "llamada" {
            steps.push(("llamada", "activo", if ear_llama { call_progress() } else { chat_progress() }));
        } else {
            steps.push(("llamada", "espera", 0));
        }
    }
    let weight = |id: &str| match id {
        "motor" => 30.0,
        "runtime" => 20.0,
        "modelo" => 18.0,
        "chat" => 42.0,
        "oido" => 14.0,
        _ => 16.0,
    };
    let total: f64 = steps.iter().map(|s| weight(s.0)).sum::<f64>().max(1.0);
    let loaded: f64 = steps
        .iter()
        .map(|s| match s.1 {
            "listo" => weight(s.0),
            "activo" => weight(s.0) * s.2 as f64 / 100.0,
            _ => 0.0,
        })
        .sum();
    let percent = if done && model_ready { 100 } else { ((100.0 * loaded / total).round() as u8).min(99) };
    let list = steps.into_iter().map(|(id, estado, p)| json!({"id": id, "estado": estado, "porcentaje": p})).collect();
    (list, percent)
}

// ------------------------------------------------------------------ arranque y parada

/// Arranca llama-server con el modelo elegido y calienta el chat (y la llamada).
pub fn start_local_engine() {
    let Some(model) = chosen_model().filter(|m| model_installed(m)) else {
        stop();
        return;
    };
    BRAIN.start(model_path(model), model.id, Vec::new());
    let gen = {
        let mut w = WARM.lock();
        w.gen += 1;
        w.listo = false;
        w.error.clear();
        w.fase = "modelo".into();
        w.gen
    };
    notify(true);
    engine::spawn(warm_local_engines(gen));
}

/// Apaga el motor local (cerebro y oído). Llamar también al cerrar la app.
pub fn stop() {
    {
        let mut w = WARM.lock();
        w.gen += 1;
        w.listo = true;
        w.error.clear();
        w.fase.clear();
    }
    BRAIN.stop();
    EAR.stop();
    notify(false);
}

/// Cierre de la app: mata los procesos al instante y pausa la descarga en curso
/// (el `.part` queda y se retoma en el próximo arranque).
pub fn shutdown() {
    if let Some(ctl) = DL.lock().ctl.clone() {
        ctl.pause.store(true, Ordering::Relaxed);
    }
    BRAIN.kill_now();
    EAR.kill_now();
}

/// Puerto del llama-server propio (para no confundirlo con un servidor del usuario).
pub fn engine_port() -> Option<u16> {
    Some(BRAIN.port()).filter(|p| *p != 0)
}

/// URL base OpenAI-compatible si el motor ya está listo con el modelo elegido.
pub fn base_url_if_ready() -> Option<String> {
    let model = chosen_model()?;
    let st = BRAIN.status();
    (st.estado == "listo" && st.modelo == model.id).then(|| BRAIN.base_url())
}

/// Asegura que llama-server está corriendo con el modelo elegido y devuelve su URL base
/// OpenAI-compatible (p. ej. `http://127.0.0.1:8790/v1`).
pub async fn ensure_running() -> anyhow::Result<String> {
    let Some(model) = chosen_model().filter(|m| model_installed(m)) else {
        anyhow::bail!("Elige y descarga un modelo local en Ajustes.");
    };
    if let Some(url) = base_url_if_ready() {
        return Ok(url);
    }
    let st = BRAIN.status();
    if st.modelo != model.id || matches!(st.estado.as_str(), "apagado" | "error") {
        start_local_engine();
    }
    // Espera a que cargue (la descarga del motor no cuenta para el límite).
    let mut deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let st = BRAIN.status();
        match st.estado.as_str() {
            "listo" if st.modelo == model.id => return Ok(BRAIN.base_url()),
            "error" => anyhow::bail!("El modelo local no pudo cargar ({}). Vuelve a elegirlo en Ajustes.", st.detalle),
            "apagado" => anyhow::bail!("El modelo local está apagado. Vuelve a elegirlo en Ajustes."),
            "descargando-motor" | "instalando" => deadline = Instant::now() + Duration::from_secs(180),
            _ => {}
        }
        if Instant::now() >= deadline {
            anyhow::bail!("El modelo local todavía se está cargando en memoria. Espera un momento.");
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

fn activa() -> String {
    settings::read_keys().activa
}

fn set_activa(value: &str) -> String {
    let mut m = settings::keys_json(&settings::read_keys());
    m.insert("activa".into(), json!(value));
    match settings::write_keys(&m) {
        Ok(k) => k.activa,
        Err(e) => {
            tracing::warn!("guardar claves: {e}");
            activa()
        }
    }
}

pub fn on_startup(_state: AppState) {
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        let _ = engine::RUNTIME.set(h);
    }
    resume_local_download();
    if activa() == "local" {
        if !chosen_installed() || !crate::voice::ear_installed() || !crate::voice::voice_installed() {
            set_activa("ninguna");
        } else {
            start_local_engine();
        }
    }
}

// ------------------------------------------------------------------ rutas

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/local/modelo", get(get_model))
        .route("/api/local/descargar", post(download_model))
        .route("/api/local/borrar", post(delete_model))
        .route("/api/local/pausar", post(pause_model))
        .route("/api/local/cancelar", post(cancel_model))
        .route("/api/local/requisitos", post(requirements))
        .route("/api/local/botito", post(botito))
        .route("/api/local/listo", get(ready_check))
        .route("/api/local/elegir", post(choose_model))
        .route("/api/local/motor", get(engine_status))
        .route("/api/local/activar", post(activate))
}

/// `{"id": "..."}` tolerante (sin cuerpo → modelo predeterminado).
fn body_id(body: &Bytes) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| DEFAULT_ID.into())
}

fn find(body: &Bytes) -> ApiResult<&'static LocalModel> {
    model_by_id(&body_id(body)).ok_or_else(|| ApiError::not_found("fail"))
}

async fn get_model() -> Json<Value> {
    Json(local_model_status())
}

async fn download_model(body: Bytes) -> ApiResult<Json<Value>> {
    let model = model_by_id(&body_id(&body)).unwrap_or(&LOCAL_MODELS[0]);
    if downloading() {
        return Ok(Json(local_model_status()));
    }
    if model_installed(model) {
        dl_set(model.id, "listo", "", model.bytes);
        return Ok(Json(local_model_status()));
    }
    if !review_bool(model) {
        return Err(ApiError::bad("no-requisitos"));
    }
    start_pull(model);
    Ok(Json(local_model_status()))
}

async fn delete_model(body: Bytes) -> ApiResult<Json<Value>> {
    let model = find(&body)?;
    // Los modelos de otras apps (Ollama, LM Studio…) no son de Dino: nunca se borran.
    if found::is_external(model) {
        return Err(ApiError::bad("externo"));
    }
    {
        let g = DL.lock();
        if g.estado == "descargando" && g.id == model.id {
            return Err(ApiError::bad("modelo-descargando"));
        }
    }
    let was_chosen = chosen_id() == model.id;
    if was_chosen {
        stop();
    } else if BRAIN.status().modelo == model.id {
        BRAIN.stop();
    }
    let path = model_path(model);
    // En Windows el archivo puede seguir abierto un instante tras cerrar el motor.
    let mut res = Ok(());
    for _ in 0..20 {
        res = match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        if res.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    res.map_err(|_| ApiError::bad("borrar-fail"))?;
    let _ = std::fs::remove_file(download::part_path(&path));
    clear_pause(model);
    {
        let mut g = DL.lock();
        if g.id == model.id {
            g.estado = "idle".into();
            g.detalle.clear();
            g.recibidos = 0;
        }
    }
    if was_chosen {
        write_chosen_id("").map_err(|_| ApiError::bad("borrar-fail"))?;
    }
    let mut current = activa();
    if current == "local" && was_chosen {
        current = set_activa("ninguna");
    }
    let mut status = local_model_status();
    status["activa"] = json!(current);
    Ok(Json(status))
}

async fn pause_model(body: Bytes) -> ApiResult<Json<Value>> {
    let model = find(&body)?;
    {
        let mut g = DL.lock();
        if g.estado != "descargando" || g.id != model.id {
            return Err(ApiError::bad("fail"));
        }
        g.orden = "pausar".into();
        if let Some(ctl) = &g.ctl {
            ctl.pause.store(true, Ordering::Relaxed);
        }
    }
    Ok(Json(local_model_status()))
}

async fn cancel_model(body: Bytes) -> ApiResult<Json<Value>> {
    let model = find(&body)?;
    {
        let mut g = DL.lock();
        if g.estado == "descargando" && g.id == model.id {
            g.orden = "cancelar".into();
            if let Some(ctl) = &g.ctl {
                ctl.cancel.store(true, Ordering::Relaxed);
            }
            drop(g);
            return Ok(Json(local_model_status()));
        }
    }
    match std::fs::remove_file(download::part_path(&model_path(model))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(ApiError::bad("fail")),
        _ => {}
    }
    clear_pause(model);
    dl_set(model.id, "idle", "", 0);
    Ok(Json(local_model_status()))
}

async fn requirements(body: Bytes) -> ApiResult<Json<Value>> {
    let model = find(&body)?;
    Ok(Json(review_local_model(model)))
}

async fn botito() -> Json<Value> {
    Json(recommend_local_model())
}

/// ¿Se está descargando la voz / el oído? Se pregunta a sus propias rutas (`/api/local/voz`, `/api/local/oido`).
async fn busy(path: &str) -> bool {
    let Some(state) = crate::state::GLOBAL.get() else { return false };
    let url = format!("http://127.0.0.1:{}{path}", state.port());
    match engine::LOCAL_HTTP.get(url).timeout(Duration::from_secs(2)).send().await {
        Ok(r) => r.json::<Value>().await.ok().and_then(|v| v.get("estado").and_then(Value::as_str).map(|s| s == "descargando")).unwrap_or(false),
        Err(_) => false,
    }
}

async fn ready_check() -> Json<Value> {
    let chosen = chosen_model();
    let texto_desc = downloading();
    let (voz_desc, oido_desc) = tokio::join!(busy("/api/local/voz"), busy("/api/local/oido"));
    Json(json!({
        "texto": chosen.map(model_installed).unwrap_or(false) && !texto_desc,
        "textoNombre": chosen.map(|m| m.nombre).unwrap_or(""),
        "textoDescargando": texto_desc,
        "voz": crate::voice::voice_installed() && !voz_desc,
        "vozDescargando": voz_desc,
        "oido": crate::voice::ear_installed() && !oido_desc,
        "oidoDescargando": oido_desc,
    }))
}

async fn choose_model(body: Bytes) -> ApiResult<Json<Value>> {
    let model = find(&body)?;
    assert_local_file(model)?;
    write_chosen_id(model.id)?;
    if activa() == "local" {
        start_local_engine();
    }
    Ok(Json(local_model_status()))
}

async fn engine_status() -> Json<Value> {
    let st = BRAIN.status();
    let mut estado = st.estado.clone();
    let mut detalle = st.detalle.clone();
    let warm_error = local_warm_error();
    if estado == "error" {
    } else if !warm_error.is_empty() {
        estado = "error".into();
        detalle = warm_error;
    } else if estado == "listo" && !local_warm_done() {
        estado = "cargando".into();
        detalle = "calentando".into();
    }
    let model = model_by_id(&st.modelo).or_else(chosen_model);
    let (pasos, avance) = local_engine_steps();
    let porcentaje = if matches!(estado.as_str(), "cargando" | "descargando-motor" | "instalando") { avance } else { st.porcentaje };
    Json(json!({
        "estado": estado,
        "detalle": detalle,
        "porcentaje": porcentaje,
        "modelo": st.modelo,
        "nombre": model.map(|m| m.nombre).unwrap_or(""),
        "activa": activa(),
        "pasos": pasos,
    }))
}

async fn activate() -> ApiResult<Json<Value>> {
    if downloading() {
        return Err(ApiError::bad("modelo-descargando"));
    }
    let model = chosen_model().ok_or_else(|| ApiError::bad("sin-elegido"))?;
    assert_local_file(model)?;
    if !crate::voice::ear_installed() || !crate::voice::voice_installed() {
        return Err(ApiError::bad("falta-voz"));
    }
    let saved = set_activa("local");
    let identity = settings::read_identity();
    let mascota = identity.get("mascota").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("dino").to_string();
    start_local_engine();
    Ok(Json(json!({"ok": true, "activa": saved, "mascota": mascota})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_sane() {
        assert_eq!(LOCAL_MODELS[0].id, DEFAULT_ID);
        let mut ids = std::collections::HashSet::new();
        for m in LOCAL_MODELS {
            assert!(ids.insert(m.id), "id repetido {}", m.id);
            assert!(m.url.ends_with(m.archivo), "{}", m.id);
            assert!(m.url.starts_with("https://huggingface.co/"));
            assert!(m.archivo.ends_with(".gguf"));
            assert!(m.ram > m.bytes, "{}", m.id);
            assert!(!m.idiomas.is_empty() && m.idiomas.contains(&"es") || m.idiomas.contains(&"en"));
        }
        assert!(LOCAL_MODELS.len() >= 7);
    }

    #[test]
    fn progress_caps_at_99() {
        assert_eq!(progress(0, 0), 0);
        assert_eq!(progress(50, 100), 50);
        assert_eq!(progress(100, 100), 99);
        assert_eq!(progress(u64::MAX / 2, u64::MAX / 2 + 10), 99);
    }

    #[test]
    fn parses_prompt_progress() {
        assert_eq!(parse_prompt_progress("x\nprompt processing progress, n_past = 10, progress = 0.25\nprogress = 0.731\n"), 73);
        assert_eq!(parse_prompt_progress("nada"), 0);
    }

    #[test]
    fn cleans_asr_tags() {
        assert_eq!(clean_asr("language Spanish<asr_text> hola mundo </asr_text>"), "hola mundo");
        assert_eq!(clean_asr(" hola "), "hola");
    }

    #[test]
    fn silent_wav_header() {
        let w = silent_wav(16000, 1.0);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(w.len(), 44 + 32000);
    }

    #[test]
    fn best_is_biggest_that_fits() {
        let reviews = vec![
            json!({"id": "a", "nombre": "A", "puede": true, "ramMin": 4, "discoMin": 1}),
            json!({"id": "b", "nombre": "B", "puede": true, "ramMin": 8, "discoMin": 3}),
            json!({"id": "c", "nombre": "C", "puede": false, "ramMin": 32, "discoMin": 9}),
            json!({"id": "d", "nombre": "D", "puede": true, "ramMin": 8, "discoMin": 5}),
        ];
        assert_eq!(pick_best(&reviews).unwrap()["id"], "d");
        assert!(pick_best(&reviews[2..3]).is_none());
    }

    fn st(estado: &str) -> engine::EngineState {
        engine::EngineState { estado: estado.into(), detalle: String::new(), porcentaje: 40, modelo: "m".into() }
    }

    #[test]
    fn steps_follow_python() {
        let (steps, pct) = compute_steps(&st("descargando-motor"), &st("apagado"), "modelo", false, false, || 0, || 0);
        let ids: Vec<_> = steps.iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["motor", "modelo", "chat"]);
        assert_eq!(pct, ((30.0 * 0.4) / 90.0 * 100.0_f64).round() as u8);
        let (steps, pct) = compute_steps(&st("listo"), &st("apagado"), "", true, true, || 0, || 0);
        assert!(steps.iter().all(|s| s["estado"] == "listo"));
        assert_eq!(pct, 100);
        let (steps, _) = compute_steps(&st("listo"), &st("cargando"), "oido", false, true, || 0, || 0);
        assert_eq!(steps[2]["id"], "oido");
        assert_eq!(steps[2]["estado"], "activo");
        let (_, pct) = compute_steps(&st("listo"), &st("apagado"), "chat", false, false, || 50, || 0);
        assert_eq!(pct, ((18.0 + 21.0) / 60.0 * 100.0_f64).round() as u8);
    }
}
