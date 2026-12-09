//! Estado compartido del servidor. Cada módulo guarda su propio estado en `static`s
//! (`once_cell::Lazy`) para no pisarse; aquí sólo vive lo transversal.

use std::sync::Arc;

#[derive(Clone)]
pub struct AppState(pub Arc<Inner>);

pub struct Inner {
    /// Cliente HTTP compartido (conexiones reutilizadas).
    pub http: reqwest::Client,
    /// Puerto real en el que escucha el servidor.
    pub port: u16,
}

impl AppState {
    pub fn new(port: u16) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Dino/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
            .expect("cliente http");
        Self(Arc::new(Inner { http, port }))
    }
    pub fn http(&self) -> &reqwest::Client {
        &self.0.http
    }
    pub fn port(&self) -> u16 {
        self.0.port
    }
}

/// Estado global accesible fuera de los handlers (tareas programadas, escritorio).
pub static GLOBAL: once_cell::sync::OnceCell<AppState> = once_cell::sync::OnceCell::new();

pub fn global() -> &'static AppState {
    GLOBAL.get().expect("servidor sin iniciar")
}
