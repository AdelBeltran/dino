//! Estado del escritorio y comportamiento de las ventanas (port de `state`, `push_island`,
//! `bring_back`, `go_background`, `hands_aside`… de desktop.py).

use super::{tray, windows};
use once_cell::sync::{Lazy, OnceCell};
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::time::Instant;
use tauri::{AppHandle, Manager, WebviewWindow};

pub const MAIN: &str = "main";
pub const ISLAND: &str = "isla";

/// Arrastre manual de la isla (cursor y ventana al agarrar, en píxeles físicos).
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub cursor: (f64, f64),
    pub window: (i32, i32),
}

#[derive(Default)]
pub struct Shell {
    /// La ventana grande está escondida (isla o bandeja).
    pub away: bool,
    pub quitting: bool,
    pub tampered: bool,
    /// Último estado que mandó la ventana principal (`estado`).
    pub last: Map<String, Value>,
    pub alerta: String,
    pub alerta_tipo: String,
    pub alerta_hasta: Option<Instant>,
    pub mascot: String,
    pub name: String,
    /// Píldora visible dentro de la isla (x, y, w, h) en píxeles físicos del cliente.
    pub pill: Option<(i32, i32, i32, i32)>,
    pub drag: Option<Drag>,
}

pub static STATE: Lazy<Mutex<Shell>> = Lazy::new(|| Mutex::new(Shell::default()));
static APP: OnceCell<AppHandle> = OnceCell::new();
static PORT: OnceCell<u16> = OnceCell::new();

pub fn set_app(app: AppHandle) {
    let _ = APP.set(app);
}
pub fn app() -> Option<&'static AppHandle> {
    APP.get()
}
pub fn set_port(port: u16) {
    let _ = PORT.set(port);
}
pub fn port() -> u16 {
    PORT.get().copied().unwrap_or(crate::server::DEFAULT_PORT)
}
pub fn quitting() -> bool {
    STATE.lock().quitting
}
pub fn away() -> bool {
    STATE.lock().away
}

pub fn main_window() -> Option<WebviewWindow> {
    app()?.get_webview_window(MAIN)
}
pub fn island_window() -> Option<WebviewWindow> {
    app()?.get_webview_window(ISLAND)
}

pub fn eval_main(js: &str) {
    if let Some(w) = main_window() {
        if let Err(e) = w.eval(js) {
            tracing::warn!("eval principal: {e}");
        }
    }
}
pub fn eval_island(js: &str) {
    if let Some(w) = island_window() {
        if let Err(e) = w.eval(js) {
            tracing::warn!("eval isla: {e}");
        }
    }
}

/// Bandera de la identidad ("si"/"no"); si no existe, cuenta como activada.
pub fn identity_flag(key: &str) -> bool {
    let raw = crate::settings::raw_identity();
    crate::settings::flag(raw.get(key), "si") == "si"
}

/// La isla se usa si ya terminó la configuración inicial y la preferencia `isla` está activa.
pub fn island_enabled() -> bool {
    if crate::settings::setup_needed() {
        return false;
    }
    crate::settings::read_identity().get("isla").and_then(|v| v.as_str()) != Some("no")
}

pub fn lang_en() -> bool {
    STATE.lock().last.get("idioma").and_then(|v| v.as_str()) == Some("en")
}

pub fn merge_last(map: Map<String, Value>) {
    let mut st = STATE.lock();
    for (k, v) in map {
        st.last.insert(k, v);
    }
}

/// Manda el último estado a la isla (`window.__lunaIsla(info)`), con la alerta encima si la hay.
pub fn push_island() {
    let payload = {
        let st = STATE.lock();
        if !st.away {
            return;
        }
        island_payload(&st)
    };
    eval_island(&format!("window.__lunaIsla && window.__lunaIsla({payload})"));
}

pub fn island_payload(st: &Shell) -> Value {
    let mut data = st.last.clone();
    if !st.alerta.is_empty() {
        data.insert("pose".into(), json!("alert"));
        data.insert("status".into(), json!(st.alerta));
        data.insert("alerta".into(), json!(true));
        data.insert("alertaTipo".into(), json!(st.alerta_tipo));
    }
    Value::Object(data)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn open_island_tasks(resalta: &str) {
    let signal = json!({"t": now_ms(), "resalta": resalta});
    let away = {
        let mut st = STATE.lock();
        st.last.insert("tareas".into(), signal.clone());
        st.away
    };
    if away {
        eval_island(&format!("window.__lunaTareas && window.__lunaTareas({signal})"));
    }
}

pub fn open_island_notes(resalta: &str, orden: &str) {
    let signal = json!({"t": now_ms(), "resalta": resalta, "orden": orden});
    if away() {
        eval_island(&format!("window.__lunaNotas && window.__lunaNotas({signal})"));
    }
}

pub fn close_island_notes() {
    eval_island("window.__lunaNotasCerrar && window.__lunaNotasCerrar()");
}

/// Animación de contexto en la isla. Como en el original sólo se anima la copia de archivos.
pub fn emit_island_activity(kind: &str) {
    {
        let st = STATE.lock();
        let en_llamada = crate::settings::truthy(st.last.get("llamada"));
        if kind != "copy" || !st.away || en_llamada {
            return;
        }
    }
    if !identity_flag("animacionesIsla") {
        return;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let kind = json!(kind);
    eval_island(&format!("window.__lunaActividad && window.__lunaActividad({kind}, {nonce})"));
}

/// Quita la alerta de la isla. Con `hangup` además cuelga la llamada de aviso en la principal.
pub fn calm_security_alert(hangup: bool) {
    {
        let mut st = STATE.lock();
        if st.alerta.is_empty() && st.alerta_tipo.is_empty() {
            return;
        }
        st.alerta.clear();
        st.alerta_tipo.clear();
        st.alerta_hasta = None;
    }
    push_island();
    if hangup {
        eval_main("window.__lunaCancelar && window.__lunaCancelar()");
    }
}

pub fn show_island() {
    windows::show_island();
    push_island();
}

/// Esconde la ventana grande y deja la isla (o sólo la bandeja si la isla está apagada).
pub fn go_background() {
    STATE.lock().away = true;
    if let Some(main) = main_window() {
        let _ = main.hide();
    }
    if island_enabled() {
        show_island();
    } else {
        windows::hide_island();
    }
}

/// `fondo`: el asistente pidió apartarse. Sólo si la isla está activa y no estaba ya escondido.
pub fn hands_aside() -> bool {
    if !island_enabled() || away() {
        return false;
    }
    go_background();
    true
}

/// La preferencia `isla` cambió (ajustes, bandeja o la herramienta `ir_a_isla`).
pub fn island_preference_changed(on: bool) {
    if !away() {
        return;
    }
    if on && island_enabled() {
        show_island();
        eval_main("window.dispatchEvent(new CustomEvent('dino-isla-on'))");
    } else if !on {
        windows::hide_island();
    }
}

/// Trae la ventana principal al frente y esconde la isla.
pub fn bring_back() {
    calm_security_alert(true);
    STATE.lock().away = false;
    windows::hide_island();
    if let Some(main) = main_window() {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
        // Si borraron user/ o falta el setup, la ventana vieja sigue con chats en memoria.
        if crate::settings::setup_needed() {
            let _ = main.eval("window.location.replace(window.location.pathname)");
        }
    }
}

/// La isla detectó que la interfaz fue alterada: vuelve a la ventana grande.
pub fn tampered() {
    {
        let mut st = STATE.lock();
        st.tampered = true;
        st.away = false;
    }
    windows::hide_island();
    if let Some(main) = main_window() {
        let _ = main.show();
        let _ = main.unminimize();
    }
}

/// La principal mandó mascota y nombre: actualiza título, icono y bandeja.
pub fn set_mascot(mascot: &str, name: &str) {
    {
        let mut st = STATE.lock();
        if st.mascot == mascot && st.name == name {
            return;
        }
        st.mascot = mascot.to_string();
        st.name = name.to_string();
    }
    if let Some(main) = main_window() {
        let _ = main.set_title(name);
        if let Some(icon) = super::icons::mascot_icon(mascot) {
            let _ = main.set_icon(icon);
        }
    }
    tray::refresh(mascot, name);
}

pub fn quit_all() {
    STATE.lock().quitting = true;
    crate::api::local_llm::shutdown();
    if let Some(app) = app() {
        if let Some(tray) = app.remove_tray_by_id(tray::TRAY_ID) {
            let _ = tray.set_visible(false);
        }
        app.exit(0);
    }
}

/// Nombre y mascota guardados (`window_title()` del original).
pub fn window_title() -> (String, String) {
    let ident = crate::settings::read_identity();
    let mascot = ident.get("mascota").and_then(|v| v.as_str()).unwrap_or("dino").to_string();
    let raw = crate::settings::raw_identity();
    let mut name = raw.get("nombre").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if name.is_empty() || name == "Sara IA" {
        name = crate::settings::mascot_name(&mascot).to_string();
    }
    (mascot, name)
}
