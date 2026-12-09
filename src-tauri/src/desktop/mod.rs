//! Capa de escritorio (Tauri): ventana principal, isla flotante, bandeja, puente JS.
//! Port de `desktop.py` (pywebview + Win32) a Tauri v2, para Windows, macOS y Linux.

mod activity;
mod alerts;
mod commands;
mod icons;
mod shell;
mod tray;
mod windows;

#[cfg(target_os = "windows")]
mod glow;
#[cfg(target_os = "windows")]
mod win32;

use crate::events::{self, DesktopEvent};
use tauri::RunEvent;
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

/// Argumento con el que el sistema abre Dino al encender (arranca escondido en la isla).
pub const STARTUP_ARG: &str = "--inicio";

pub fn run() {
    // El servidor local (axum) arranca antes que las ventanas, en el runtime de Tauri.
    let port = match tauri::async_runtime::block_on(crate::server::start()) {
        Ok(port) => port,
        Err(e) => {
            tracing::error!("no pude arrancar el servidor local: {e}");
            eprintln!("No pude abrir Dino: el servidor local no arrancó ({e}).");
            std::process::exit(1);
        }
    };
    shell::set_port(port);

    let start_away = std::env::args().any(|a| a == STARTUP_ARG);

    let app = tauri::Builder::default()
        // Debe ser el primero: una segunda copia sólo trae al frente la ventana de la primera.
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {
            shell::bring_back();
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![STARTUP_ARG])))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![
            commands::estado,
            commands::nivel,
            commands::calmar,
            commands::elegir_archivos,
            commands::abrir,
            commands::ultimo,
            commands::forma,
            commands::agarrar,
            commands::arrastrar,
            commands::soltar,
            commands::cancelar,
            commands::silenciar,
            commands::llamar,
            commands::panel,
            commands::archivo,
            commands::alterado,
        ])
        .setup(move |app| {
            shell::set_app(app.handle().clone());
            repair_startup(app.handle());
            let start_away = start_away && shell::island_enabled();
            windows::create_main(app.handle(), port, start_away)?;
            windows::create_island(app.handle(), port)?;
            tray::create(app.handle())?;
            spawn_event_consumer();
            alerts::spawn_alert_light();
            activity::spawn_watcher();
            #[cfg(target_os = "windows")]
            glow::spawn();
            if start_away {
                shell::go_background();
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("no pude crear la app de escritorio");

    app.run(|_app, event| match event {
        RunEvent::ExitRequested { api, code, .. } => {
            // Sin ventanas visibles la app sigue viva en la bandeja; sólo "Salir" la cierra.
            if code.is_none() && !shell::quitting() {
                api.prevent_exit();
            }
        }
        // Al salir de verdad se apaga el motor local (llama-server) para no dejarlo huérfano.
        RunEvent::Exit => crate::api::local_llm::shutdown(),
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => shell::bring_back(),
        _ => {}
    });
}

/// Al abrir: deja el arranque con el sistema como dice la identidad (`inicio`).
fn repair_startup(app: &tauri::AppHandle) {
    let want = crate::settings::read_identity().get("inicio").and_then(|v| v.as_str()) == Some("si");
    apply_autostart(app, want);
}

fn apply_autostart(app: &tauri::AppHandle, enabled: bool) {
    let launcher = app.autolaunch();
    let current = launcher.is_enabled().unwrap_or(false);
    let result = match (enabled, current) {
        // Se re-escribe siempre al activar: corrige la ruta si el programa se movió.
        (true, _) => launcher.enable(),
        (false, true) => launcher.disable(),
        (false, false) => Ok(()),
    };
    match result {
        Ok(()) => tracing::info!("inicio con el sistema: {}", if enabled { "activado" } else { "desactivado" }),
        Err(e) => tracing::warn!("inicio con el sistema: {e}"),
    }
}

/// Consume el bus `DesktopEvent` del backend y lo aplica a las ventanas.
fn spawn_event_consumer() {
    let mut rx = events::subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            let event = match rx.recv().await {
                Ok(event) => event,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("escritorio: se perdieron {n} eventos");
                    continue;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            };
            handle_event(event).await;
        }
    });
}

async fn handle_event(event: DesktopEvent) {
    match event {
        DesktopEvent::TaskAlerts(value) => {
            let avisos = match value {
                serde_json::Value::Array(items) => items,
                serde_json::Value::Object(map) => match map.get("avisos") {
                    Some(serde_json::Value::Array(items)) => items.clone(),
                    _ => vec![serde_json::Value::Object(map)],
                },
                _ => Vec::new(),
            };
            alerts::announce_tasks(avisos).await;
        }
        DesktopEvent::EvalMain(js) => shell::eval_main(&js),
        DesktopEvent::EvalIsland(js) => shell::eval_island(&js),
        other => {
            // Lo que toca ventanas nativas se hace en el hilo principal.
            let Some(app) = shell::app() else { return };
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || apply_on_main(&handle, other));
        }
    }
}

fn apply_on_main(app: &tauri::AppHandle, event: DesktopEvent) {
    match event {
        DesktopEvent::ShowMain => shell::bring_back(),
        DesktopEvent::TuckAway => {
            shell::hands_aside();
        }
        DesktopEvent::PushIsland(value) => {
            if let serde_json::Value::Object(map) = value {
                shell::merge_last(map);
            }
            shell::push_island();
        }
        DesktopEvent::OpenIslandTasks { resalta } => shell::open_island_tasks(&resalta),
        DesktopEvent::OpenIslandNotes { resalta, orden } => shell::open_island_notes(&resalta, &orden),
        DesktopEvent::CloseIslandNotes => shell::close_island_notes(),
        DesktopEvent::IslandActivity(kind) => shell::emit_island_activity(&kind),
        DesktopEvent::IslandVisible(on) => {
            tray::set_island_checked(on);
            shell::island_preference_changed(on);
        }
        DesktopEvent::Autostart(on) => apply_autostart(app, on),
        DesktopEvent::Quit => shell::quit_all(),
        DesktopEvent::EvalMain(js) => shell::eval_main(&js),
        DesktopEvent::EvalIsland(js) => shell::eval_island(&js),
        DesktopEvent::TaskAlerts(_) => {}
    }
}
