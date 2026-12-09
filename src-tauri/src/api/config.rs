//! Configuración: salud, identidad, claves/proveedores, configuración inicial e ID del equipo.
//! Port de /api/health, /api/identidad, /api/claves*, /api/inicio*, /api/integridad de server.py,
//! ampliado con Claude (Anthropic) y "Tu servidor" (OpenAI-compatible, Ollama o Anthropic).

use crate::error::{ApiError, ApiResult};
use crate::paths;
use crate::settings::{self, Keys};
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::time::Duration;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/identidad", get(get_identity).put(put_identity))
        .route("/api/claves", get(get_keys).put(put_keys))
        .route("/api/claves/probar", post(probe_keys))
        .route("/api/claves/activar", post(activate_cloud))
        .route("/api/servidor/modelos", get(server_models_saved).post(server_models_posted))
        .route("/api/integridad", get(integrity).post(integrity))
        .route("/api/inicio", get(get_setup))
        .route("/api/inicio/terminar", post(finish_setup))
        .route("/api/inicio/otro-pc", post(reset_other_pc))
}

/// Trabajo de arranque: migra instalaciones ya usables y calienta el ID del equipo.
pub fn on_startup(_state: AppState) {
    if let Err(e) = migrate_setup_flag() {
        tracing::warn!("inicio migracion: {}", e.detail);
    }
    settings::ensure_user_layout();
    std::thread::spawn(|| {
        let _ = detect_pc_id();
        if paths::user_dir().exists() {
            persist_pc_id(None);
        }
    });
}

// ---------------------------------------------------------------- utilidades

fn s(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

fn body_map(body: &Bytes) -> ApiResult<Map<String, Value>> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(Value::Null) => Ok(Map::new()),
        _ => Err(ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, "JSON inválido.")),
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiError::internal(e.to_string()))
}

/// Detiene los motores locales cuando se elige un proveedor en la nube (stop_local_engines de Python).
fn stop_local_engines() {
    crate::api::local_llm::stop();
}

// ---------------------------------------------------------------- sistema operativo

static OS_INFO: Lazy<Value> = Lazy::new(compute_os_info);

pub fn os_info() -> Value {
    OS_INFO.clone()
}

fn bits() -> &'static str {
    if cfg!(target_pointer_width = "64") { "64" } else { "32" }
}

fn compute_os_info() -> Value {
    let arch = std::env::consts::ARCH;
    #[cfg(target_os = "windows")]
    {
        let machine = match arch {
            "x86_64" => "AMD64",
            "aarch64" => "ARM64",
            "x86" => "x86",
            other => other,
        };
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let edition = win_reg::string(key, "ProductName").unwrap_or_default();
        let display = win_reg::string(key, "DisplayVersion")
            .filter(|v| !v.is_empty())
            .or_else(|| win_reg::string(key, "ReleaseId"))
            .unwrap_or_default();
        let build: u32 = win_reg::string(key, "CurrentBuildNumber")
            .or_else(|| win_reg::string(key, "CurrentBuild"))
            .and_then(|b| b.trim().parse().ok())
            .unwrap_or(0);
        let mut build_text = if build > 0 { build.to_string() } else { String::new() };
        if build > 0 {
            if let Some(ubr) = win_reg::dword(key, "UBR") {
                build_text = format!("{build}.{ubr}");
            }
        }
        let major = if build >= 22000 { "11" } else { "10" };
        // ProductName sigue diciendo "Windows 10" en Windows 11: se corrige con la compilación.
        let name = if edition.is_empty() {
            format!("Windows {major}")
        } else {
            regex::Regex::new(r"^Windows\s+\d+")
                .map(|re| re.replace(&edition, format!("Windows {major}").as_str()).into_owned())
                .unwrap_or(edition)
        };
        json!({"id": "windows", "nombre": name, "version": display, "compilacion": build_text, "bits": bits(), "arquitectura": machine})
    }
    #[cfg(target_os = "macos")]
    {
        let release = command_line("sw_vers", &["-productVersion"]);
        let build = command_line("sw_vers", &["-buildVersion"]);
        let machine = if arch == "aarch64" { "arm64" } else { arch };
        json!({"id": "mac", "nombre": format!("macOS {release}").trim().to_string(), "version": release, "compilacion": build, "bits": bits(), "arquitectura": machine})
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let field = |name: &str| {
            release
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{name}=")))
                .map(|v| v.trim().trim_matches('"').to_string())
                .unwrap_or_default()
        };
        let mut nombre = field("PRETTY_NAME");
        if nombre.is_empty() {
            nombre = field("NAME");
        }
        if nombre.is_empty() {
            nombre = "Linux".into();
        }
        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string();
        json!({"id": "linux", "nombre": nombre, "version": field("VERSION_ID"), "compilacion": kernel, "bits": bits(), "arquitectura": arch})
    }
}

#[cfg(target_os = "macos")]
fn command_line(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string())
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
mod win_reg {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn string(key: &str, value: &str) -> Option<String> {
        let k = wide(key);
        let v = wide(value);
        let mut size: u32 = 0;
        unsafe {
            let first = RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut size));
            if first.is_err() || size == 0 {
                return None;
            }
            let mut buf = vec![0u16; (size as usize / 2) + 1];
            let mut len = (buf.len() * 2) as u32;
            let res = RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(k.as_ptr()),
                PCWSTR(v.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                Some(&mut len),
            );
            if res.is_err() {
                return None;
            }
            let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]).trim().to_string())
        }
    }

    pub fn dword(key: &str, value: &str) -> Option<u32> {
        let k = wide(key);
        let v = wide(value);
        let mut data: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        unsafe {
            let res = RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(k.as_ptr()),
                PCWSTR(v.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut data as *mut u32 as *mut core::ffi::c_void),
                Some(&mut len),
            );
            if res.is_err() {
                return None;
            }
        }
        Some(data)
    }
}

// ---------------------------------------------------------------- ID del equipo

static PC_ID_CACHE: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));
static DETECTED_PC_ID: Lazy<Mutex<Option<String>>> = Lazy::new(|| Mutex::new(None));

const PC_ID_BAD: &[&str] = &[
    "", "none", "null", "n/a", "na", "0", "default string", "defaultstring", "to be filled by o.e.m.",
    "to be filled by oem", "system serial number", "system manufacturer", "o.e.m.", "oem",
];

fn clean_pc_token(value: &str) -> String {
    let text = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if PC_ID_BAD.contains(&text.to_lowercase().as_str()) {
        return String::new();
    }
    clip(&text, 128)
}

#[cfg(target_os = "windows")]
fn wmi_value(query: &str) -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let child = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", query])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn();
    let Ok(child) = child else { return String::new() };
    let (tx, rx) = std::sync::mpsc::channel();
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(Duration::from_secs(8)) {
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string(),
        Ok(Err(_)) => String::new(),
        Err(_) => {
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
            String::new()
        }
    }
}

#[cfg(target_os = "macos")]
fn ioreg_value(key: &str) -> String {
    let out = std::process::Command::new("/usr/sbin/ioreg").args(["-rd1", "-c", "IOPlatformExpertDevice"]).output();
    let Ok(out) = out else { return String::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    let pattern = format!(r#""{}"\s*=\s*"([^"]+)""#, regex::escape(key));
    regex::Regex::new(&pattern)
        .ok()
        .and_then(|re| re.captures(&text).map(|c| c[1].trim().to_string()))
        .unwrap_or_default()
}

fn detect_pc_id_uncached() -> String {
    #[cfg(target_os = "windows")]
    {
        let board = clean_pc_token(&wmi_value("(Get-CimInstance Win32_BaseBoard).SerialNumber"));
        if !board.is_empty() {
            return board;
        }
        let uuid = clean_pc_token(&wmi_value("(Get-CimInstance Win32_ComputerSystemProduct).UUID"));
        if !uuid.is_empty() {
            return uuid;
        }
        clean_pc_token(&wmi_value("(Get-CimInstance Win32_BIOS).SerialNumber"))
    }
    #[cfg(target_os = "macos")]
    {
        let serial = clean_pc_token(&ioreg_value("IOPlatformSerialNumber"));
        if !serial.is_empty() {
            return serial;
        }
        clean_pc_token(&ioreg_value("IOPlatformUUID"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
            if let Ok(text) = std::fs::read_to_string(path) {
                let token = clean_pc_token(&text);
                if !token.is_empty() {
                    return token;
                }
            }
        }
        String::new()
    }
}

/// Identificador del hardware de este equipo (placa base / UUID / machine-id). Bloqueante.
pub fn detect_pc_id() -> String {
    if let Some(found) = DETECTED_PC_ID.lock().clone() {
        return found;
    }
    let found = detect_pc_id_uncached();
    if !found.is_empty() {
        *DETECTED_PC_ID.lock() = Some(found.clone());
    }
    found
}

pub fn load_saved_pc_id() -> String {
    clean_pc_token(&s(paths::read_json(&paths::pc_id_path()).get("pcId")))
}

/// Identificador estable del PC: archivo user/pc.json o serial del hardware.
pub fn pc_id() -> String {
    if let Some(cached) = PC_ID_CACHE.lock().clone() {
        return cached;
    }
    let saved = load_saved_pc_id();
    let value = if saved.is_empty() { detect_pc_id() } else { saved };
    *PC_ID_CACHE.lock() = Some(value.clone());
    value
}

/// Guarda el ID del PC en user/pc.json para registro y compras futuras.
pub fn persist_pc_id(value: Option<&str>) -> String {
    let mut token = clean_pc_token(value.unwrap_or(""));
    if token.is_empty() {
        token = pc_id();
    }
    if token.is_empty() {
        return String::new();
    }
    *PC_ID_CACHE.lock() = Some(token.clone());
    if !paths::user_dir().exists() {
        return token;
    }
    let payload = json!({
        "pcId": token,
        "nota": "Es el identificador del usuario. Pertenece solo a este PC.",
    });
    let _ = paths::write_json_atomic(&paths::pc_id_path(), &payload);
    token
}

/// ID guardado en user (pc.json o identidad), sin leer hardware.
pub fn bound_pc_id() -> String {
    let saved = load_saved_pc_id();
    if !saved.is_empty() {
        return saved;
    }
    let stored = settings::raw_identity();
    let mut v = s(stored.get("pcId"));
    if v.trim().is_empty() {
        v = s(stored.get("registroPcId"));
    }
    clean_pc_token(&v)
}

/// True si user/ ya tiene un pcId y el hardware de este equipo no coincide.
pub fn pc_bound_mismatch() -> bool {
    let saved = bound_pc_id();
    if saved.is_empty() {
        return false;
    }
    let current = detect_pc_id();
    if current.is_empty() {
        return false;
    }
    saved.to_lowercase() != current.to_lowercase()
}

/// Borra por completo user/ para forzar la configuración inicial.
pub fn wipe_user_dir() -> ApiResult<()> {
    *PC_ID_CACHE.lock() = None;
    let dir = paths::user_dir();
    if !dir.exists() {
        return Ok(());
    }
    let mut last = String::new();
    for _ in 0..10 {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last = e.to_string();
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    let detail = if last.is_empty() { "No pude borrar la carpeta user.".to_string() } else { last };
    Err(ApiError::internal(clip(&detail, 280)))
}

/// Instalaciones anteriores ya usables no vuelven a la pantalla inicial.
pub fn migrate_setup_flag() -> ApiResult<()> {
    let stored = settings::raw_identity();
    if !s(stored.get("configurado")).trim().is_empty() {
        return Ok(());
    }
    if !settings::keys_ready() || !paths::identity_path().exists() {
        return Ok(());
    }
    let mut up = Map::new();
    up.insert("configurado".into(), json!("si"));
    up.insert("terminos".into(), json!("si"));
    up.insert("sinMicrofono".into(), json!(settings::flag(stored.get("sinMicrofono"), "no")));
    settings::write_identity(&up)?;
    Ok(())
}

// ---------------------------------------------------------------- salud e identidad

async fn health() -> Json<Value> {
    let (provider, _) = settings::resolve_provider();
    let model = if provider == "local" {
        "local".to_string()
    } else {
        settings::chat_model(if provider.is_empty() { "gemini" } else { &provider })
    };
    let sistema = blocking(os_info).await.unwrap_or_else(|_| json!({}));
    Json(json!({
        "ok": true,
        "version": crate::VERSION,
        "model": model,
        "proveedor": provider,
        "home": paths::home().to_string_lossy(),
        "sistema": sistema,
    }))
}

fn identity_out(mut data: Map<String, Value>) -> Json<Value> {
    data.insert("archivo".into(), json!(paths::identity_path().to_string_lossy()));
    Json(Value::Object(data))
}

async fn get_identity() -> Json<Value> {
    identity_out(settings::read_identity())
}

const IDENTITY_FIELDS: &[&str] = &[
    "mascota", "microfono", "microfonoNombre", "camara", "camaraNombre", "sensibilidad", "idioma", "mudo", "isla",
    "animacionesIsla", "inicio", "alertaTareas", "configurado", "terminos", "sinMicrofono", "sinCamara",
    "registroNombre", "registroTelefono", "registroCorreo", "registroId", "registroPcId", "pcId", "umbralActivacion",
];

/// Igual que write_identity de Python: además de guardar, fija el ID del PC en user/pc.json.
fn write_identity_bound(updates: &Map<String, Value>) -> ApiResult<Map<String, Value>> {
    let mut cur = settings::write_identity(updates)?;
    let pick = |m: &Map<String, Value>, k: &str| s(m.get(k)).trim().to_string();
    let wanted = [pick(updates, "pcId"), pick(updates, "registroPcId"), pick(&cur, "pcId"), pick(&cur, "registroPcId")]
        .into_iter()
        .find(|v| !v.is_empty());
    let token = persist_pc_id(wanted.as_deref());
    if !token.is_empty() {
        let mut fix = Map::new();
        if pick(&cur, "pcId") != token {
            fix.insert("pcId".into(), json!(token));
        }
        if s(settings::raw_identity().get("registroPcId")).trim().is_empty() {
            fix.insert("registroPcId".into(), json!(token));
        }
        if !fix.is_empty() {
            cur = settings::write_identity(&fix)?;
        }
    }
    Ok(cur)
}

async fn put_identity(body: Bytes) -> ApiResult<Json<Value>> {
    let raw = body_map(&body)?;
    let updates: Map<String, Value> = raw
        .into_iter()
        .filter(|(k, v)| IDENTITY_FIELDS.contains(&k.as_str()) && !v.is_null())
        .collect();
    if updates.is_empty() {
        return Err(ApiError::bad("No hay nada que guardar."));
    }
    let data = blocking(move || write_identity_bound(&updates)).await??;
    Ok(identity_out(data))
}

// ---------------------------------------------------------------- claves

const KEY_FIELDS: &[&str] = &[
    "gemini", "openai", "anthropic", "activa", "modeloGemini", "modeloOpenai", "modeloAnthropic", "modeloLlamada",
    "modeloLlamadaOpenai", "voz", "oido", "genero", "vozGemini", "vozOpenai", "servidorUrl", "servidorClave",
    "servidorModelo", "servidorTipo", "servidorNombre",
];

fn keys_response(k: &Keys) -> Value {
    let mut data = settings::keys_json(k);
    data.insert("lista".into(), json!(settings::keys_ready()));
    data.insert("opciones".into(), settings::catalog());
    Value::Object(data)
}

async fn get_keys() -> Json<Value> {
    Json(keys_response(&settings::read_keys()))
}

/// Las claves que no vienen en el cuerpo se conservan (clientes viejos no mandan Claude ni servidor).
fn merged_keys(body: &Map<String, Value>) -> Map<String, Value> {
    let mut merged = settings::keys_json(&settings::read_keys());
    for k in KEY_FIELDS {
        if let Some(v) = body.get(*k) {
            if !v.is_null() {
                merged.insert((*k).into(), Value::String(s(Some(v))));
            }
        }
    }
    merged
}

async fn put_keys(body: Bytes) -> ApiResult<Json<Value>> {
    let raw = body_map(&body)?;
    let merged = merged_keys(&raw);
    let data = settings::write_keys(&merged)?;
    if data.activa != "local" {
        stop_local_engines();
    }
    Ok(Json(keys_response(&data)))
}

// ---------------------------------------------------------------- comprobación de proveedores

const ANTHROPIC_VERSION: &str = "2026-10-21";
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

fn http() -> reqwest::Client {
    crate::state::GLOBAL
        .get()
        .map(|st| st.http().clone())
        .unwrap_or_else(reqwest::Client::new)
}

async fn get_json(req: reqwest::RequestBuilder, who: &str) -> Result<Value, String> {
    let res = req.timeout(PROBE_TIMEOUT).send().await.map_err(|e| {
        if e.is_timeout() {
            format!("{who} tardó demasiado en responder.")
        } else if e.is_connect() {
            format!("No pude conectar con {who}: {e}")
        } else {
            e.to_string()
        }
    })?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let detail = text.trim();
        return Err(if detail.is_empty() {
            format!("{who} respondió {}.", status.as_u16())
        } else {
            format!("{who} respondió {}: {detail}", status.as_u16())
        });
    }
    serde_json::from_str(&text).map_err(|_| format!("{who} respondió algo que no es JSON."))
}

fn ids_from(rows: Option<&Value>, field: &str) -> Vec<String> {
    rows.and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| item.get(field).and_then(|v| v.as_str()))
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub async fn probe_gemini(key: &str) -> Result<Value, String> {
    let req = http()
        .get("https://generativelanguage.googleapis.com/v1beta/models?pageSize=50")
        .header("x-goog-api-key", key);
    let payload = get_json(req, "Gemini").await?;
    let names: Vec<String> = ids_from(payload.get("models"), "name")
        .into_iter()
        .take(12)
        .map(|n| n.rsplit('/').next().unwrap_or(&n).to_string())
        .collect();
    if names.is_empty() {
        return Err("La clave de Gemini conectó, pero no devolvió modelos disponibles.".into());
    }
    Ok(json!({"proveedor": "gemini", "modelos": names.into_iter().take(6).collect::<Vec<_>>(), "saldo": true}))
}

pub async fn probe_openai(key: &str) -> Result<Value, String> {
    let req = http().get("https://api.openai.com/v1/models").bearer_auth(key);
    let payload = get_json(req, "OpenAI").await?;
    let names = ids_from(payload.get("data"), "id");
    if names.is_empty() {
        return Err("La clave de ChatGPT conectó, pero no devolvió modelos disponibles.".into());
    }
    Ok(json!({"proveedor": "openai", "modelos": names.into_iter().take(6).collect::<Vec<_>>(), "saldo": true}))
}

pub async fn probe_anthropic(key: &str) -> Result<Value, String> {
    let req = http()
        .get("https://api.anthropic.com/v1/models?limit=100")
        .header("x-api-key", key)
        .header("anthropic-version", ANTHROPIC_VERSION);
    let payload = get_json(req, "Anthropic").await?;
    let names = ids_from(payload.get("data"), "id");
    if names.is_empty() {
        return Err("La clave de Claude conectó, pero no devolvió modelos disponibles.".into());
    }
    Ok(json!({"proveedor": "anthropic", "modelos": names.into_iter().take(6).collect::<Vec<_>>(), "saldo": true}))
}

/// Normaliza la URL de "tu servidor": agrega http:// si falta y quita la barra final.
pub fn server_base(url: &str) -> Result<String, String> {
    let t = url.trim().trim_end_matches('/');
    if t.is_empty() {
        return Err("Escribe la dirección de tu servidor.".into());
    }
    let full = if t.starts_with("http://") || t.starts_with("https://") { t.to_string() } else { format!("http://{t}") };
    match reqwest::Url::parse(&full) {
        Ok(u) if u.host_str().is_some() => Ok(full),
        _ => Err("Esa dirección de servidor no es válida.".into()),
    }
}

fn strip_suffix_ci<'a>(text: &'a str, suffix: &str) -> &'a str {
    if text.len() >= suffix.len() && text[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix) {
        &text[..text.len() - suffix.len()]
    } else {
        text
    }
}

/// Lista los modelos de "tu servidor" (OpenAI `/v1/models`, Ollama `/api/tags`, Anthropic `/v1/models`).
pub async fn probe_servidor(url: &str, key: &str, tipo: &str) -> Result<Value, String> {
    let base = server_base(url)?;
    let name = "tu servidor";
    let key = key.trim();
    let mut names: Vec<String> = match tipo {
        "ollama" => {
            let root = strip_suffix_ci(strip_suffix_ci(&base, "/api"), "/v1").to_string();
            let mut req = http().get(format!("{root}/api/tags"));
            if !key.is_empty() {
                req = req.bearer_auth(key);
            }
            let payload = get_json(req, name).await?;
            let mut found = ids_from(payload.get("models"), "name");
            if found.is_empty() {
                found = ids_from(payload.get("models"), "model");
            }
            found
        }
        "anthropic" => {
            let root = strip_suffix_ci(&base, "/v1").to_string();
            let mut req = http().get(format!("{root}/v1/models?limit=100")).header("anthropic-version", ANTHROPIC_VERSION);
            if !key.is_empty() {
                req = req.header("x-api-key", key).bearer_auth(key);
            }
            let payload = get_json(req, name).await?;
            ids_from(payload.get("data"), "id")
        }
        _ => {
            let has_version = regex::Regex::new(r"/v\d+[a-z]*$").map(|re| re.is_match(&base)).unwrap_or(false);
            let first = if has_version { format!("{base}/models") } else { format!("{base}/v1/models") };
            let build = |u: &str| {
                let mut req = http().get(u);
                if !key.is_empty() {
                    req = req.bearer_auth(key);
                }
                req
            };
            let payload = match get_json(build(&first), name).await {
                Ok(p) => p,
                Err(e) if !has_version => match get_json(build(&format!("{base}/models")), name).await {
                    Ok(p) => p,
                    Err(_) => return Err(e),
                },
                Err(e) => return Err(e),
            };
            let mut found = ids_from(payload.get("data"), "id");
            if found.is_empty() {
                found = ids_from(payload.get("models"), "id");
            }
            if found.is_empty() {
                found = ids_from(payload.get("models"), "name");
            }
            found
        }
    };
    names.dedup();
    if names.is_empty() {
        return Err("Tu servidor respondió, pero no tiene modelos disponibles.".into());
    }
    names.truncate(300);
    Ok(json!({"proveedor": "servidor", "tipo": tipo, "url": base, "modelos": names, "saldo": true}))
}

fn probe_message(message: &str) -> String {
    let m = message.trim();
    if m.is_empty() { "No pude comprobar esa clave.".into() } else { m.to_string() }
}

fn looks_no_credit(lowered: &str) -> bool {
    lowered.contains("quota") || lowered.contains("billing") || lowered.contains("insufficient") || lowered.contains("credit balance")
}

fn looks_invalid(lowered: &str) -> bool {
    lowered.contains("401") || lowered.contains("permission") || lowered.contains("invalid") || lowered.contains("unauthenticated")
}

/// Errores de /api/claves/probar (mensajes en español, como Python).
fn probe_error_text(message: &str) -> ApiError {
    let message = probe_message(message);
    let lowered = message.to_lowercase();
    if looks_no_credit(&lowered) {
        return ApiError::bad("La clave conectó, pero no tiene saldo o cuota disponible.");
    }
    if looks_invalid(&lowered) {
        return ApiError::bad("Esa clave no es válida.");
    }
    ApiError::bad(clip(&message, 280))
}

/// Errores de /api/claves/activar (códigos para la interfaz).
fn probe_failure(message: &str) -> ApiError {
    let message = probe_message(message);
    let lowered = message.to_lowercase();
    if looks_no_credit(&lowered) {
        return ApiError::bad("sin-saldo");
    }
    if looks_invalid(&lowered) {
        return ApiError::bad("clave-invalida");
    }
    ApiError::bad(clip(&message, 280))
}

const CLOUD: &[&str] = &["gemini", "openai", "anthropic", "servidor"];

/// Campo de la "clave" de cada proveedor (para tu servidor, la URL es lo obligatorio).
fn key_field(provider: &str) -> &'static str {
    match provider {
        "openai" => "openai",
        "anthropic" => "anthropic",
        "servidor" => "servidorUrl",
        _ => "gemini",
    }
}

fn typed(body: &Map<String, Value>, field: &str, max: usize) -> String {
    clip(s(body.get(field)).trim(), max)
}

async fn run_probe(choice: &str, body: &Map<String, Value>) -> Result<Value, String> {
    let saved = settings::read_keys();
    match choice {
        "openai" => probe_openai(&typed(body, "openai", 300)).await,
        "anthropic" => probe_anthropic(&typed(body, "anthropic", 300)).await,
        "servidor" => {
            let tipo = {
                let t = typed(body, "servidorTipo", 20).to_lowercase();
                if t.is_empty() { saved.servidor_tipo.clone() } else { t }
            };
            let clave = if body.contains_key("servidorClave") { typed(body, "servidorClave", 400) } else { saved.servidor_clave.clone() };
            probe_servidor(&typed(body, "servidorUrl", 300), &clave, &tipo).await
        }
        _ => probe_gemini(&typed(body, "gemini", 300)).await,
    }
}

/// Guarda lo comprobado: claves escritas (o las actuales), proveedor elegido y modelos del proveedor.
fn save_probed(choice: &str, body: &Map<String, Value>, result: &Value) -> std::io::Result<Keys> {
    let mut merged = settings::keys_json(&settings::read_keys());
    for f in ["gemini", "openai", "anthropic"] {
        let v = typed(body, f, 300);
        if !v.is_empty() {
            merged.insert(f.into(), json!(v));
        }
    }
    merged.insert("activa".into(), json!(choice));
    let model_fields: &[&str] = match choice {
        "openai" => &["modeloOpenai", "modeloLlamadaOpenai"],
        "anthropic" => &["modeloAnthropic"],
        "gemini" => &["modeloGemini", "modeloLlamada"],
        _ => &[],
    };
    for f in model_fields {
        let v = typed(body, f, 80);
        if !v.is_empty() {
            merged.insert((*f).into(), json!(v));
        }
    }
    if choice == "servidor" {
        if let Some(url) = result.get("url").and_then(|v| v.as_str()) {
            merged.insert("servidorUrl".into(), json!(url));
        }
        if body.contains_key("servidorClave") {
            merged.insert("servidorClave".into(), json!(typed(body, "servidorClave", 400)));
        }
        for f in ["servidorTipo", "servidorNombre"] {
            if body.contains_key(f) {
                merged.insert(f.into(), json!(typed(body, f, 160)));
            }
        }
        let mut modelo = typed(body, "servidorModelo", 160);
        if modelo.is_empty() {
            modelo = s(merged.get("servidorModelo"));
        }
        let list: Vec<String> = result
            .get("modelos")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        if modelo.trim().is_empty() {
            modelo = list.first().cloned().unwrap_or_default();
        }
        merged.insert("servidorModelo".into(), json!(modelo));
    }
    settings::write_keys(&merged)
}

async fn probe_keys(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    let has = |p: &str| !typed(&body, key_field(p), 300).is_empty();
    let asked = s(body.get("activa")).trim().to_lowercase();
    let mut choice = if CLOUD.contains(&asked.as_str()) { asked } else { "gemini".to_string() };
    if !has(&choice) {
        if let Some(other) = CLOUD.iter().find(|p| has(p)) {
            choice = (*other).to_string();
        }
    }
    if !has(&choice) {
        return Err(ApiError::bad("Coloca por lo menos una clave API."));
    }
    let mut result = run_probe(&choice, &body).await.map_err(|e| probe_error_text(&e))?;
    let saved = save_probed(&choice, &body, &result)?;
    stop_local_engines();
    if let Value::Object(m) = &mut result {
        m.insert("lista".into(), json!(settings::keys_ready()));
        m.insert("activa".into(), json!(saved.activa));
        if choice == "servidor" {
            m.insert("servidorModelo".into(), json!(saved.servidor_modelo));
        }
    }
    Ok(Json(result))
}

async fn activate_cloud(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    let choice = s(body.get("activa")).trim().to_lowercase();
    if !CLOUD.contains(&choice.as_str()) {
        return Err(ApiError::bad("fail"));
    }
    if typed(&body, key_field(&choice), 300).is_empty() {
        return Err(ApiError::bad(format!("falta-{choice}")));
    }
    let result = run_probe(&choice, &body).await.map_err(|e| probe_failure(&e))?;
    let saved = save_probed(&choice, &body, &result)?;
    stop_local_engines();
    Ok(Json(json!({"ok": true, "activa": saved.activa})))
}

async fn server_models(url: String, key: String, tipo: String) -> ApiResult<Json<Value>> {
    let tipo = if settings::SERVER_KINDS.iter().any(|(k, _)| *k == tipo) { tipo } else { "openai".to_string() };
    let result = probe_servidor(&url, &key, &tipo).await.map_err(|e| probe_error_text(&e))?;
    Ok(Json(result))
}

async fn server_models_saved() -> ApiResult<Json<Value>> {
    let k = settings::read_keys();
    if k.servidor_url.trim().is_empty() {
        return Err(ApiError::bad("Escribe la dirección de tu servidor."));
    }
    server_models(k.servidor_url, k.servidor_clave, k.servidor_tipo).await
}

async fn server_models_posted(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    let k = settings::read_keys();
    let url = { let u = typed(&body, "servidorUrl", 300); if u.is_empty() { k.servidor_url.clone() } else { u } };
    let key = if body.contains_key("servidorClave") { typed(&body, "servidorClave", 400) } else { k.servidor_clave.clone() };
    let tipo = { let t = typed(&body, "servidorTipo", 20).to_lowercase(); if t.is_empty() { k.servidor_tipo.clone() } else { t } };
    server_models(url, key, tipo).await
}

// ---------------------------------------------------------------- integridad e inicio

async fn integrity() -> Json<Value> {
    // La protección por crédito quedó fuera; el vínculo queda en el ID del PC.
    Json(json!({"ok": true}))
}

fn setup_snapshot() -> ApiResult<Value> {
    let needed = settings::setup_needed();
    let mismatch = pc_bound_mismatch();
    let user_exists = paths::user_dir().exists();
    let identity = if user_exists { settings::read_identity() } else { Map::new() };
    let current = detect_pc_id();
    let saved = bound_pc_id();
    if user_exists && !mismatch {
        // Solo persiste/refresca si este PC coincide (o aún no hay vínculo).
        let wanted = if saved.is_empty() { current.clone() } else { saved.clone() };
        let token = persist_pc_id(Some(&wanted));
        if !token.is_empty() && !needed && saved.is_empty() {
            let mut up = Map::new();
            up.insert("pcId".into(), json!(token));
            let _ = settings::write_identity(&up);
        }
    }
    let get = |k: &str| s(identity.get(k));
    let idioma = { let v = get("idioma"); if v.is_empty() { "es".into() } else { v } };
    let mascota = { let v = get("mascota"); if v.is_empty() { settings::DEFAULT_MASCOT.into() } else { v } };
    let pc = if (needed && saved.is_empty()) || mismatch {
        current.clone()
    } else if saved.is_empty() {
        current.clone()
    } else {
        saved.clone()
    };
    Ok(json!({
        "necesario": needed && !mismatch,
        "version": crate::VERSION,
        "configurado": get("configurado") == "si",
        "terminos": get("terminos") == "si",
        "idioma": idioma,
        "mascota": mascota,
        "sinMicrofono": get("sinMicrofono") == "si",
        "microfono": get("microfono"),
        "claves": settings::keys_ready(),
        "integridad": true,
        "pcId": pc,
        "pcIdGuardado": saved,
        "pcAjeno": mismatch,
    }))
}

async fn get_setup() -> ApiResult<Json<Value>> {
    Ok(Json(blocking(setup_snapshot).await??))
}

fn finish_setup_sync() -> ApiResult<Value> {
    let identity = settings::read_identity();
    if !settings::keys_ready() {
        return Err(ApiError::bad("Falta una clave API válida."));
    }
    if s(identity.get("terminos")) != "si" {
        return Err(ApiError::bad("Todavía no aceptaste los términos."));
    }
    let mic = s(identity.get("microfono"));
    let no_mic = s(identity.get("sinMicrofono")) == "si";
    if !no_mic && mic.trim().is_empty() {
        // Predeterminado del sistema (en el setup el deviceId vacío se guarda así).
        let mut up = Map::new();
        up.insert("microfono".into(), json!("default"));
        settings::write_identity(&up)?;
    }
    let mut token = detect_pc_id();
    if token.is_empty() {
        token = bound_pc_id();
    }
    if token.is_empty() {
        token = pc_id();
    }
    if !token.is_empty() {
        persist_pc_id(Some(&token));
    }
    let mut up = Map::new();
    up.insert("configurado".into(), json!("si"));
    up.insert("pcId".into(), json!(token));
    let mut data = settings::write_identity(&up)?;
    data.insert("archivo".into(), json!(paths::identity_path().to_string_lossy()));
    data.insert("pcId".into(), json!(token));
    Ok(Value::Object(data))
}

async fn finish_setup() -> ApiResult<Json<Value>> {
    Ok(Json(blocking(finish_setup_sync).await??))
}

fn reset_other_pc_sync() -> ApiResult<Value> {
    if !pc_bound_mismatch() {
        if settings::setup_needed() && bound_pc_id().is_empty() {
            return Ok(json!({"ok": true, "necesario": true, "pcAjeno": false}));
        }
        return Err(ApiError::bad("Este PC coincide con la configuración guardada."));
    }
    wipe_user_dir()?;
    Ok(json!({"ok": true, "necesario": true, "pcAjeno": false}))
}

async fn reset_other_pc(State(_st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(blocking(reset_other_pc_sync).await??))
}
