//! Rutas HTTP/WebSocket. Cada submódulo expone `router()` y, si lo necesita, `on_startup()`.

use crate::state::AppState;
use axum::Router;

pub mod chat; // /api/chat, /api/parar, /api/adjuntar, /api/chats*, /api/mostrar
pub mod config;
pub mod discover; // /api/servidor/detectar, /api/servidor/arrancar // /api/health, /api/identidad, /api/claves*, /api/inicio*, /api/integridad
pub mod island; // /api/isla-extra, /api/aviso-isla, /api/archivo-isla
pub mod local_llm; // /api/local/* (modelo de texto local con llama.cpp)
pub mod meeting; // /api/reunion
pub mod notes; // /api/notas*
pub mod realtime; // /ws/llamada, /ws/despertar, /api/camara/frame
pub mod tasks; // /api/tareas*
pub mod timer; // /api/temporizador

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(config::router())
        .merge(chat::router())
        .merge(notes::router())
        .merge(tasks::router())
        .merge(timer::router())
        .merge(meeting::router())
        .merge(island::router())
        .merge(local_llm::router())
        .merge(discover::router())
        .merge(crate::voice::router())
        .merge(realtime::router())
}

/// Tareas de arranque (reloj de tareas, reanudar descargas, arrancar motor local…).
pub fn on_startup(state: AppState) {
    config::on_startup(state.clone());
    chat::on_startup(state.clone());
    tasks::on_startup(state.clone());
    timer::on_startup(state.clone());
    local_llm::on_startup(state.clone());
    crate::voice::on_startup(state.clone());
    realtime::on_startup(state);
}
