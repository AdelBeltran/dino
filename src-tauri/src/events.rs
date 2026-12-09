//! Bus de eventos del backend hacia la capa de escritorio (ventanas Tauri).
//! El backend no conoce Tauri: emite `DesktopEvent` y `desktop` los aplica a las ventanas.

use once_cell::sync::Lazy;
use serde_json::Value;
use tokio::sync::broadcast;

#[derive(Debug, Clone)]
pub enum DesktopEvent {
    /// Trae la ventana principal al frente.
    ShowMain,
    /// Esconde la ventana principal (sigue viva en la bandeja / isla).
    TuckAway,
    /// Ejecuta JS en la ventana principal (p. ej. `window.__lunaCancelar()`).
    EvalMain(String),
    /// Ejecuta JS en la isla.
    EvalIsland(String),
    /// Actualiza la isla con el último estado (`window.__lunaIsla(info)`).
    PushIsland(Value),
    /// Abre el panel de tareas en la isla.
    OpenIslandTasks { resalta: String },
    /// Abre el panel de notas en la isla.
    OpenIslandNotes { resalta: String, orden: String },
    CloseIslandNotes,
    /// Actividad de contexto (navegador / copiar) para animar la isla.
    IslandActivity(String),
    /// Muestra u oculta la isla según la preferencia.
    IslandVisible(bool),
    /// Activa/desactiva el arranque con el sistema.
    Autostart(bool),
    /// Avisos de tareas vencidas para anunciar.
    TaskAlerts(Value),
    /// Cierra la app.
    Quit,
}

static BUS: Lazy<broadcast::Sender<DesktopEvent>> = Lazy::new(|| broadcast::channel(256).0);

pub fn emit(event: DesktopEvent) {
    let _ = BUS.send(event);
}

pub fn subscribe() -> broadcast::Receiver<DesktopEvent> {
    BUS.subscribe()
}

/// Atajo: ejecuta `window.<func>(<arg json>)` en la ventana principal si existe.
pub fn call_main(func: &str, arg: Option<&Value>) {
    let arg = arg.map(|v| v.to_string()).unwrap_or_default();
    emit(DesktopEvent::EvalMain(format!("window.{func} && window.{func}({arg})")));
}

pub fn call_island(func: &str, arg: Option<&Value>) {
    let arg = arg.map(|v| v.to_string()).unwrap_or_default();
    emit(DesktopEvent::EvalIsland(format!("window.{func} && window.{func}({arg})")));
}
