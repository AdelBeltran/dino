//! Icono de la bandeja del sistema: abrir, isla flotante y salir.

use super::shell;
use once_cell::sync::OnceCell;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};

pub const TRAY_ID: &str = "dino";

static OPEN_ITEM: OnceCell<MenuItem<Wry>> = OnceCell::new();
static ISLAND_ITEM: OnceCell<CheckMenuItem<Wry>> = OnceCell::new();

fn open_label(name: &str) -> String {
    format!("Abrir {name}")
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let (mascot, name) = {
        let st = shell::STATE.lock();
        (st.mascot.clone(), st.name.clone())
    };
    let island_on = crate::settings::read_identity().get("isla").and_then(|v| v.as_str()) != Some("no");
    let open = MenuItem::with_id(app, "abrir", open_label(&name), true, None::<&str>)?;
    let island = CheckMenuItem::with_id(app, "isla", "Isla flotante", true, island_on, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "salir", "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &island, &sep, &quit])?;
    let _ = OPEN_ITEM.set(open);
    let _ = ISLAND_ITEM.set(island);

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(&name)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|_app, event| match event.id().as_ref() {
            "abrir" => shell::bring_back(),
            "isla" => toggle_island(),
            "salir" => shell::quit_all(),
            _ => {}
        })
        .on_tray_icon_event(|_tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                shell::bring_back();
            }
        });
    if let Some(icon) = super::icons::mascot_icon(&mascot) {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

fn toggle_island() {
    let on = crate::settings::read_identity().get("isla").and_then(|v| v.as_str()) != Some("no");
    let mut up = serde_json::Map::new();
    up.insert("isla".into(), serde_json::json!(if on { "no" } else { "si" }));
    // write_identity emite IslandVisible, que actualiza la marca y la isla.
    if let Err(e) = crate::settings::write_identity(&up) {
        tracing::warn!("no pude cambiar la isla: {}", e.detail);
        set_island_checked(on);
    }
}

pub fn set_island_checked(on: bool) {
    if let Some(item) = ISLAND_ITEM.get() {
        let _ = item.set_checked(on);
    }
}

/// Cambió la mascota o el nombre: icono, texto y "Abrir <nombre>".
pub fn refresh(mascot: &str, name: &str) {
    if let Some(item) = OPEN_ITEM.get() {
        let _ = item.set_text(open_label(name));
    }
    let Some(app) = shell::app() else { return };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Some(icon) = super::icons::mascot_icon(mascot) {
            let _ = tray.set_icon(Some(icon));
        }
        let _ = tray.set_tooltip(Some(name));
    }
}

/// Notificación del sistema (equivalente a `tray.notify` de pystray).
pub fn notify(title: &str, message: &str) {
    use tauri_plugin_notification::NotificationExt;
    let Some(app) = shell::app() else { return };
    if let Err(e) = app.notification().builder().title(title).body(message).show() {
        tracing::warn!("notificación: {e}");
    }
}
