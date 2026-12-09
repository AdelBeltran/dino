//! Isla dinámica: `/api/isla-extra`, `/api/aviso-isla`, `/api/archivo-isla` y la herramienta `ir_a_isla`.
//! También guarda la "frase de apertura" de la próxima llamada (aviso o archivo soltado) y los avisos
//! que hay que decir dentro de una llamada abierta (`take_call_opening`, `take_call_notices`), que lee
//! el módulo de llamadas en tiempo real.

use super::notes::{blocking, body_map, opt_truthy, py_str};
use crate::error::{ApiError, ApiResult};
use crate::events::{self, DesktopEvent};
use crate::paths;
use crate::state::AppState;
use axum::body::Bytes;
use axum::routing::{get, post};
use axum::{Json, Router};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- estado de llamada / isla

struct Opening {
    text: String,
    contexto: String,
    at: Option<Instant>,
}

static OPENING: Lazy<Mutex<Opening>> = Lazy::new(|| Mutex::new(Opening { text: String::new(), contexto: String::new(), at: None }));
static NOTICES: Lazy<Mutex<Vec<String>>> = Lazy::new(|| Mutex::new(Vec::new()));
static CALL_LIVE: AtomicBool = AtomicBool::new(false);
static LAST_ISLAND: Lazy<Mutex<Value>> = Lazy::new(|| Mutex::new(Value::Null));
static LISTENING: AtomicBool = AtomicBool::new(false);

/// Lo que dirá la próxima llamada al abrirse (aviso de tarea, archivo soltado…).
pub fn queue_call_opening(text: &str, contexto: &str) {
    let mut o = OPENING.lock();
    o.text = text.trim().to_string();
    o.contexto = contexto.trim().to_string();
    o.at = Some(Instant::now());
}

/// ¿Hay una apertura de llamada pendiente (menos de 60 s)?
pub fn call_opening_pending() -> bool {
    let o = OPENING.lock();
    !o.text.is_empty() && o.at.map(|t| t.elapsed() < Duration::from_secs(60)).unwrap_or(false)
}

/// Toma (y borra) la apertura pendiente: `(texto, contexto)`; vacíos si caducó (20 s).
pub fn take_call_opening() -> (String, String) {
    let mut o = OPENING.lock();
    let text = o.text.trim().to_string();
    let contexto = o.contexto.trim().to_string();
    let at = o.at.take();
    o.text.clear();
    o.contexto.clear();
    if text.is_empty() || at.map(|t| t.elapsed() > Duration::from_secs(20)).unwrap_or(true) {
        return (String::new(), String::new());
    }
    (text, contexto)
}

fn clean_notice(text: &str) -> String {
    super::notes::clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), 600)
}

/// Aviso para decir dentro de la llamada abierta.
pub fn push_call_notice(text: &str) {
    let clean = clean_notice(text);
    if !clean.is_empty() {
        NOTICES.lock().push(clean);
    }
}

pub fn take_call_notices() -> Vec<String> {
    std::mem::take(&mut *NOTICES.lock())
}

pub fn call_notice_waiting(text: &str) -> bool {
    let clean = clean_notice(text);
    NOTICES.lock().contains(&clean)
}

pub fn drop_call_notice(text: &str) -> bool {
    let clean = clean_notice(text);
    let mut list = NOTICES.lock();
    if let Some(i) = list.iter().position(|t| *t == clean) {
        list.remove(i);
        return true;
    }
    false
}

/// El módulo de llamadas marca aquí si hay una llamada de voz abierta.
pub fn set_call_live(live: bool) {
    CALL_LIVE.store(live, Ordering::SeqCst);
}

/// ¿Hay una llamada abierta? (marcada por el módulo de llamadas o vista en el último estado de la isla).
pub fn call_live() -> bool {
    CALL_LIVE.load(Ordering::SeqCst) || opt_truthy(LAST_ISLAND.lock().get("llamada"))
}

/// Pose actual de la mascota según el último estado de la isla (`talking`, `thinking`…).
pub fn island_pose() -> String {
    py_str(LAST_ISLAND.lock().get("pose"))
}

/// Escucha el bus para recordar el último estado de la isla (`PushIsland`).
pub fn ensure_listener() {
    if LISTENING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut rx = events::subscribe();
    tokio::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(DesktopEvent::PushIsland(info)) => *LAST_ISLAND.lock() = info,
                Ok(_) => {}
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
}

// ---------------------------------------------------------------- ir_a_isla

/// Herramienta `ir_a_isla`.
pub async fn go_to_island(_args: &serde_json::Value) -> serde_json::Value {
    let done = tokio::task::spawn_blocking(|| -> Result<(), String> {
        let ident = crate::settings::read_identity();
        if ident.get("configurado").and_then(|v| v.as_str()) != Some("si") {
            return Err("Todavía falta la configuración inicial. No puedo ir a la isla todavía.".into());
        }
        let mut up = Map::new();
        up.insert("isla".into(), json!("si"));
        crate::settings::write_identity(&up).map_err(|e| e.detail)?;
        Ok(())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    if let Err(msg) = done {
        return json!({"ok": false, "texto": msg});
    }
    events::emit(DesktopEvent::EvalMain("window.dispatchEvent(new CustomEvent('dino-isla-on'))".into()));
    events::emit(DesktopEvent::IslandVisible(true));
    events::emit(DesktopEvent::TuckAway);
    json!({"ok": true, "texto": "La isla dinámica quedó activada y ya estoy ahí. La ventana grande se ocultó."})
}

// ---------------------------------------------------------------- archivos soltados en la isla

fn human_size(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if value < 1024.0 || unit == "GB" {
            return if unit == "bytes" { format!("{} {unit}", value as u64) } else { format!("{value:.1} {unit}") };
        }
        value /= 1024.0;
    }
    format!("{n} bytes")
}

const TEXT_EXT: &[&str] = &[
    "txt", "md", "log", "srt", "vtt", "py", "js", "ts", "tsx", "jsx", "rs", "go", "java", "c", "h", "cpp", "hpp", "cs", "rb",
    "php", "sh", "ps1", "bat", "cmd", "toml", "yaml", "yml", "ini", "cfg", "conf", "sql", "css", "scss", "kt", "swift", "lua",
    "r", "m", "pl", "dart", "vue", "svelte",
];
const IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "ico", "heic"];
const AUDIO_EXT: &[&str] = &["mp3", "wav", "ogg", "m4a", "flac", "aac", "opus", "wma"];
const VIDEO_EXT: &[&str] = &["mp4", "mov", "avi", "mkv", "webm", "wmv", "m4v"];

static TAGS: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"<[^>]+>").unwrap());

fn zip_xml_text(path: &Path, prefix: &str) -> Result<(usize, String), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.starts_with(prefix) && n.ends_with(".xml"))
        .collect();
    names.sort();
    let mut text = String::new();
    for name in &names {
        if text.len() > 20_000 {
            break;
        }
        if let Ok(mut f) = zip.by_name(name) {
            let mut raw = String::new();
            use std::io::Read;
            let _ = f.read_to_string(&mut raw);
            let raw = raw.replace("</w:p>", "\n").replace("</a:p>", "\n").replace("</text:p>", "\n");
            text.push_str(&html_escape::decode_html_entities(&TAGS.replace_all(&raw, " ")));
            text.push('\n');
        }
    }
    Ok((names.len(), text))
}

/// Ficha rápida de un archivo: (detalles, texto del comienzo).
fn profile(path: &Path) -> (String, String) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let upper = ext.to_uppercase();
    match ext.as_str() {
        "pdf" => match pdf_extract::extract_text(path) {
            Ok(t) => ("PDF".into(), t),
            Err(e) => (format!("PDF (no pude leer el texto: {e})"), String::new()),
        },
        "docx" | "docm" => match zip_xml_text(path, "word/document") {
            Ok((_, t)) => ("Documento de Word".into(), t),
            Err(e) => (format!("No pude abrirlo por dentro: {e}"), String::new()),
        },
        "xlsx" | "xlsm" => match zip_xml_text(path, "xl/sharedStrings") {
            Ok((_, t)) => ("Libro de Excel".into(), t),
            Err(e) => (format!("No pude abrirlo por dentro: {e}"), String::new()),
        },
        "pptx" | "pptm" => match zip_xml_text(path, "ppt/slides/slide") {
            Ok((n, t)) => (format!("Presentación de PowerPoint con {n} diapositivas"), t),
            Err(e) => (format!("No pude abrirlo por dentro: {e}"), String::new()),
        },
        "odt" | "ods" | "odp" => match zip_xml_text(path, "content") {
            Ok((_, t)) => ("OpenDocument".into(), t),
            Err(e) => (format!("No pude abrirlo por dentro: {e}"), String::new()),
        },
        e if IMAGE_EXT.contains(&e) => {
            let details = image::ImageReader::open(path)
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| {
                    let fmt = r.format().map(|f| format!("{f:?}").to_uppercase()).unwrap_or_else(|| upper.clone());
                    r.into_dimensions().ok().map(|(w, h)| format!("Imagen {fmt} de {w} x {h} píxeles"))
                })
                .unwrap_or_else(|| "Imagen".into());
            (details, String::new())
        }
        e if AUDIO_EXT.contains(&e) => (format!("Audio {upper}"), String::new()),
        e if VIDEO_EXT.contains(&e) => (format!("Video {upper}"), String::new()),
        "zip" => match std::fs::File::open(path).map_err(|e| e.to_string()).and_then(|f| zip::ZipArchive::new(f).map_err(|e| e.to_string())) {
            Ok(mut z) => {
                let mut total = 0u64;
                let mut lines = Vec::new();
                for i in 0..z.len() {
                    if let Ok(f) = z.by_index(i) {
                        total += f.size();
                        if lines.len() < 300 {
                            lines.push(format!("{}\t{}", f.name(), human_size(f.size())));
                        }
                    }
                }
                (format!("Comprimido con {} elementos, {} sin comprimir", z.len(), human_size(total)), lines.join("\n"))
            }
            Err(e) => (format!("No pude abrirlo por dentro: {e}"), String::new()),
        },
        _ => {
            use std::io::Read;
            let mut data = Vec::new();
            if let Ok(f) = std::fs::File::open(path) {
                let _ = f.take(8 * 1024 * 1024).read_to_end(&mut data);
            }
            let sample = &data[..data.len().min(8192)];
            let looks_text = !sample.contains(&0) && std::str::from_utf8(sample).is_ok()
                || (!sample.contains(&0) && sample.iter().filter(|b| b.is_ascii_graphic() || b.is_ascii_whitespace()).count() * 10 >= sample.len() * 9);
            if TEXT_EXT.contains(&ext.as_str()) || ["json", "csv", "tsv", "xml", "html", "htm", "svg", "rtf"].contains(&ext.as_str()) || looks_text {
                let text = String::from_utf8_lossy(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data)).into_owned();
                let lines = text.matches('\n').count() + 1;
                let label = match ext.as_str() {
                    "json" => "JSON".to_string(),
                    "csv" | "tsv" => "Tabla".to_string(),
                    "html" | "htm" => "Página HTML".to_string(),
                    "xml" | "svg" => "Archivo XML/SVG".to_string(),
                    "rtf" => "Documento RTF".to_string(),
                    e if TEXT_EXT.contains(&e) && !["txt", "md", "log", "srt", "vtt"].contains(&e) => format!("Código {e}"),
                    e => format!("Texto {}", if e.is_empty() { "plano" } else { e }),
                };
                (format!("{label}, {lines} líneas"), text)
            } else {
                let head = &data[..data.len().min(16)];
                let kind = if head.starts_with(b"MZ") {
                    "Programa o biblioteca de Windows (ejecutable)"
                } else if head.starts_with(b"\x7fELF") {
                    "Programa de Linux"
                } else if head.starts_with(b"Rar!") {
                    "Comprimido RAR"
                } else if head.starts_with(b"7z\xbc\xaf") {
                    "Comprimido 7z"
                } else if head.starts_with(b"\xd0\xcf\x11\xe0") {
                    "Documento antiguo de Office (.doc, .xls o .ppt)"
                } else if head.starts_with(b"SQLite format 3") {
                    "Base de datos SQLite"
                } else {
                    "Archivo binario"
                };
                (kind.into(), String::new())
            }
        }
    }
}

/// Resumen corto para la llamada: tipo, tamaño y cómo empieza (vacío si tarda más de `wait`).
async fn short_summary(path: PathBuf, wait: Duration) -> String {
    let job = tokio::task::spawn_blocking(move || {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let (details, text) = profile(&path);
        (details, human_size(size), text)
    });
    match tokio::time::timeout(wait, job).await {
        Ok(Ok((details, peso, text))) => {
            let start: String = super::notes::clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), 900);
            let mut line = format!("{details}, {peso}.");
            if !start.is_empty() {
                line.push_str(&format!(" Empieza así: {start}"));
            }
            line
        }
        _ => String::new(),
    }
}

/// Contexto para la llamada con los archivos soltados (sólo los que están dentro de `user/adjuntos`).
pub async fn dropped_files_context(rutas: &[String]) -> String {
    let base = paths::attachments_dir();
    let base = std::fs::canonicalize(&base).unwrap_or(base);
    let mut found: Vec<PathBuf> = Vec::new();
    for raw in rutas.iter().take(10) {
        let Ok(path) = std::fs::canonicalize(raw) else { continue };
        if path.is_file() && path.starts_with(&base) {
            found.push(path);
        }
    }
    if found.is_empty() {
        return String::new();
    }
    let wait = Duration::from_secs_f64(if found.len() == 1 { 4.0 } else { 1.5 });
    let summaries = futures::future::join_all(found.iter().map(|p| short_summary(p.clone(), wait))).await;
    let lines: Vec<String> = found
        .iter()
        .zip(summaries)
        .map(|(p, s)| {
            let shown = display_path(p);
            if s.is_empty() { format!("- {shown}") } else { format!("- {shown}\n  {s}") }
        })
        .collect();
    format!(
        "La persona acaba de soltar estos archivos sobre la isla de Dino y ya están guardados aquí:\n{}\nYa tienes un primer vistazo de cada uno. Todavía no sabes qué quiere hacer con ellos. Pregúntaselo. Cuando te lo diga, llama analizar_archivo con esa ruta exacta para ver el contenido completo y responde. No digas las rutas en voz alta.",
        lines.join("\n")
    )
}

/// Ruta legible (sin el prefijo `\\?\` que deja `canonicalize` en Windows).
fn display_path(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
}

// ---------------------------------------------------------------- rutas

async fn isla_extra() -> ApiResult<Json<Value>> {
    let timer = blocking(super::timer::current).await?;
    Ok(Json(json!({"temporizador": timer, "reunion": super::meeting::state()})))
}

async fn aviso_isla(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    queue_call_opening(&py_str(body.get("texto")), "");
    Ok(Json(json!({"ok": true})))
}

async fn archivo_isla(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    let rutas: Vec<String> = body
        .get("rutas")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let contexto = dropped_files_context(&rutas).await;
    if contexto.is_empty() {
        return Err(ApiError::bad("No encontré el archivo que soltaste."));
    }
    let texto = {
        let t = py_str(body.get("texto"));
        if t.is_empty() { "¿Qué quieres hacer con el archivo?".to_string() } else { t }
    };
    queue_call_opening(&texto, &contexto);
    Ok(Json(json!({"ok": true, "contexto": contexto})))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/isla-extra", get(isla_extra))
        .route("/api/aviso-isla", post(aviso_isla))
        .route("/api/archivo-isla", post(archivo_isla))
}

pub fn on_startup(_state: AppState) {
    ensure_listener();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(human_size(10), "10 bytes");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn opening_and_notices() {
        queue_call_opening("  hola ", " ctx ");
        assert!(call_opening_pending());
        assert_eq!(take_call_opening(), ("hola".to_string(), "ctx".to_string()));
        assert!(!call_opening_pending());
        push_call_notice("a   b");
        assert!(call_notice_waiting("a b"));
        assert!(drop_call_notice("a b"));
        assert!(!drop_call_notice("a b"));
        push_call_notice("x");
        assert_eq!(take_call_notices(), vec!["x".to_string()]);
    }
}
