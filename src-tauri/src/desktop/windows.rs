//! Creación y manejo nativo de la ventana principal y de la isla flotante.

use super::shell::{self, Drag, ISLAND, MAIN, STATE};
use serde_json::json;
use tauri::webview::{PageLoadEvent, PermissionKind, PermissionResponse};
use tauri::window::Color;
use tauri::{AppHandle, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const ISLAND_W: f64 = 440.0;
pub const ISLAND_H: f64 = 72.0;
pub const ISLAND_TASKS_H: f64 = 440.0;
pub const ISLAND_TITLE: &str = "Luna isla";

/// HWND de la isla, guardado al crearla (lo leen el brillo y el arrastre sin ir al hilo principal).
#[cfg(target_os = "windows")]
static ISLAND_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(target_os = "windows")]
pub fn island_hwnd() -> Option<isize> {
    Some(ISLAND_HWND.load(std::sync::atomic::Ordering::SeqCst)).filter(|h| *h != 0)
}

/// Mismos ajustes de WebView2 que el original: sin throttling en segundo plano para que el
/// micrófono y los temporizadores sigan vivos con la ventana escondida. Ambas ventanas deben
/// compartir los mismos argumentos (mismo entorno WebView2). Se conservan los de Tauri.
#[cfg(target_os = "windows")]
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,ElasticOverscroll,CalculateNativeWinOcclusion \
--disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows";

fn base_url(port: u16) -> String {
    if cfg!(debug_assertions) {
        "http://127.0.0.1:5173/".to_string()
    } else {
        format!("http://127.0.0.1:{port}/")
    }
}

fn external(url: &str) -> tauri::Result<WebviewUrl> {
    let parsed = url.parse().map_err(|e| tauri::Error::Anyhow(anyhow::anyhow!("url {url}: {e}")))?;
    Ok(WebviewUrl::External(parsed))
}

/// Micrófono y cámara sin preguntar, sólo para nuestras páginas locales.
fn allow_media(webview: tauri::Webview, kind: PermissionKind) -> PermissionResponse {
    let local = webview
        .url()
        .ok()
        .and_then(|u| u.host_str().map(|h| h == "127.0.0.1" || h == "localhost"))
        .unwrap_or(false);
    match kind {
        PermissionKind::Microphone | PermissionKind::Camera if local => PermissionResponse::Allow,
        _ => PermissionResponse::Default,
    }
}

fn mascot_background(mascot: &str) -> Color {
    match mascot {
        "dino" => Color(0x0b, 0x10, 0x0d, 255),
        "panter" => Color(0x0d, 0x0b, 0x12, 255),
        "atlas" => Color(0x07, 0x14, 0x18, 255),
        _ => Color(0x0a, 0x0d, 0x1a, 255),
    }
}

pub fn create_main(app: &AppHandle, port: u16, start_away: bool) -> tauri::Result<WebviewWindow> {
    let (mascot, name) = shell::window_title();
    {
        let mut st = STATE.lock();
        st.mascot = mascot.clone();
        st.name = name.clone();
    }
    let mut builder = WebviewWindowBuilder::new(app, MAIN, external(&base_url(port))?)
        .title(&name)
        .inner_size(1180.0, 800.0)
        .min_inner_size(560.0, 620.0)
        .center()
        .visible(!start_away)
        .focused(!start_away)
        .background_color(mascot_background(&mascot))
        .on_permission_request(allow_media);
    #[cfg(target_os = "windows")]
    {
        builder = builder.additional_browser_args(BROWSER_ARGS);
    }
    if let Some(icon) = super::icons::mascot_icon(&mascot) {
        builder = builder.icon(icon)?;
    }
    let window = builder.build()?;
    window.on_window_event(|event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if !shell::quitting() {
                // Cerrar no sale: la ventana se esconde y queda la isla / bandeja.
                api.prevent_close();
                shell::go_background();
            }
        }
    });
    Ok(window)
}

pub fn create_island(app: &AppHandle, port: u16) -> tauri::Result<WebviewWindow> {
    let url = format!("{}?isla=1", base_url(port));
    let mut builder = WebviewWindowBuilder::new(app, ISLAND, external(&url)?)
        .title(ISLAND_TITLE)
        .inner_size(ISLAND_W, ISLAND_H)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .background_color(Color(0x0b, 0x09, 0x07, 255))
        .on_permission_request(allow_media)
        .on_page_load(|_window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                shell::push_island();
            }
        });
    #[cfg(target_os = "windows")]
    {
        // Como pywebview con focus=False: la isla nunca roba el foco (WS_EX_NOACTIVATE).
        builder = builder.focusable(false).additional_browser_args(BROWSER_ARGS);
    }
    let window = builder.build()?;
    window.on_window_event(|event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if !shell::quitting() {
                api.prevent_close();
            }
        }
    });
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = super::win32::hwnd_of(&window) {
        ISLAND_HWND.store(hwnd, std::sync::atomic::Ordering::SeqCst);
        super::win32::tool_window(hwnd);
    }
    place_island_start(&window);
    Ok(window)
}

/// Arriba al centro del monitor principal, o donde la dejó la persona si sigue en pantalla.
fn place_island_start(island: &WebviewWindow) {
    let (x, y) = saved_island_spot(island).unwrap_or_else(|| default_island_spot(island));
    set_island_position(island, x, y);
}

fn default_island_spot(island: &WebviewWindow) -> (i32, i32) {
    match island.primary_monitor().ok().flatten() {
        Some(m) => {
            let scale = m.scale_factor();
            let pos = m.position();
            let size = m.size();
            let w = (ISLAND_W * scale).round() as i32;
            (pos.x + ((size.width as i32 - w) / 2).max(0), pos.y + (6.0 * scale).round() as i32)
        }
        None => (600, 6),
    }
}

fn spot_path() -> std::path::PathBuf {
    crate::paths::user_dir().join("isla.json")
}

fn saved_island_spot(island: &WebviewWindow) -> Option<(i32, i32)> {
    let data = crate::paths::read_json(&spot_path());
    let x = data.get("x")?.as_f64()? as i32;
    let y = data.get("y")?.as_f64()? as i32;
    let monitors = island.available_monitors().unwrap_or_default();
    if monitors.is_empty() {
        return Some((x, y));
    }
    let (px, py) = (x + 40, y + 20);
    monitors
        .iter()
        .any(|m| {
            let p = m.position();
            let s = m.size();
            px >= p.x && px < p.x + s.width as i32 && py >= p.y && py < p.y + s.height as i32
        })
        .then_some((x, y))
}

fn save_island_spot(x: i32, y: i32) {
    if let Err(e) = crate::paths::write_json_atomic(&spot_path(), &json!({"x": x, "y": y})) {
        tracing::warn!("no pude guardar la posición de la isla: {e}");
    }
}

fn island_position(island: &WebviewWindow) -> (i32, i32) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = island_hwnd() {
        let (l, t, _, _) = super::win32::rect(hwnd);
        return (l, t);
    }
    island.outer_position().map(|p| (p.x, p.y)).unwrap_or((0, 0))
}

fn set_island_position(island: &WebviewWindow, x: i32, y: i32) {
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = island_hwnd() {
        // Directo con Win32: la isla se muestra sin activar y tao no debe re-aplicar su estado.
        super::win32::place(hwnd, x, y);
        return;
    }
    let _ = island.set_position(PhysicalPosition::new(x, y));
}

pub fn show_island() {
    let Some(island) = shell::island_window() else { return };
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = island_hwnd() {
        super::win32::tool_window(hwnd);
        super::win32::show_no_activate(hwnd);
        return;
    }
    let _ = island.show();
    let _ = island.set_always_on_top(true);
}

pub fn hide_island() {
    let Some(island) = shell::island_window() else { return };
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = island_hwnd() {
        super::win32::hide(hwnd);
        return;
    }
    let _ = island.hide();
}

/// Alto de la isla para los paneles (tareas, notas, reunión).
pub fn resize_island(alto: f64) {
    let Some(island) = shell::island_window() else { return };
    let alto = if alto.is_finite() && alto > 0.0 { alto } else { ISLAND_H };
    let height = alto.clamp(ISLAND_H, ISLAND_TASKS_H).round();
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = island_hwnd() {
        let scale = island.scale_factor().unwrap_or(1.0);
        super::win32::resize(hwnd, (ISLAND_W * scale).round() as i32, (height * scale).round() as i32);
        return;
    }
    let scale = island.scale_factor().unwrap_or(1.0);
    let _ = island.set_size(PhysicalSize::new((ISLAND_W * scale).round() as u32, (height * scale).round() as u32));
}

/// Recorta la isla a la píldora visible (`shape_island`). En Windows con una región de ventana
/// redondeada (los clics fuera de la píldora pasan al escritorio); en macOS/Linux se recuerda.
pub fn shape_island(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    if !(w > 0.0 && h > 0.0) || !x.is_finite() || !y.is_finite() {
        return;
    }
    let scale = if scale > 0.0 && scale.is_finite() { scale } else { 1.0 };
    let left = (x * scale).round() as i32;
    let top = (y * scale).round() as i32;
    let right = ((x + w) * scale).round() as i32;
    let bottom = ((y + h) * scale).round() as i32;
    STATE.lock().pill = Some((left, top, right - left, bottom - top));
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = island_hwnd() {
        let radius = if h <= 80.0 { bottom - top } else { (52.0 * scale).round() as i32 };
        super::win32::shape(hwnd, left, top, right, bottom, radius);
    }
}

fn cursor() -> Option<(f64, f64)> {
    #[cfg(target_os = "windows")]
    {
        let (x, y) = super::win32::cursor();
        return Some((x as f64, y as f64));
    }
    #[allow(unreachable_code)]
    shell::app()?.cursor_position().ok().map(|p| (p.x, p.y))
}

pub fn start_drag() {
    let Some(island) = shell::island_window() else {
        STATE.lock().drag = None;
        return;
    };
    let drag = cursor().map(|c| Drag { cursor: c, window: island_position(&island) });
    STATE.lock().drag = drag;
}

pub fn drag_island() {
    let Some(drag) = STATE.lock().drag else { return };
    let Some(island) = shell::island_window() else { return };
    let Some((cx, cy)) = cursor() else { return };
    let x = drag.window.0 + (cx - drag.cursor.0).round() as i32;
    let y = drag.window.1 + (cy - drag.cursor.1).round() as i32;
    set_island_position(&island, x, y);
}

pub fn drop_island() {
    drag_island();
    let had = STATE.lock().drag.take().is_some();
    if !had {
        return;
    }
    if let Some(island) = shell::island_window() {
        let (x, y) = island_position(&island);
        save_island_spot(x, y);
    }
}
