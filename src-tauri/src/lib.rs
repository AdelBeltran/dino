//! Dino: asistente de escritorio nativo. El backend (antes Python/FastAPI) vive aquí en Rust:
//! un servidor axum en 127.0.0.1 expone la misma API `/api/*`, `/ws/*` que usa el frontend
//! React/TypeScript, y Tauri abre las ventanas (principal + isla) en todas las plataformas.

pub mod api;
pub mod desktop;
pub mod download;
pub mod error;
pub mod events;
pub mod memory;
pub mod paths;
pub mod providers;
pub mod server;
pub mod settings;
pub mod state;
pub mod tools;
pub mod voice;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Punto de entrada de la app de escritorio.
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "dino=info,dino_lib=info,warn".into()),
        )
        .try_init();
    desktop::run();
}
