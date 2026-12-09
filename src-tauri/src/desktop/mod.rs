//! Capa de escritorio (Tauri): ventana principal, isla flotante, bandeja, puente JS.

pub fn run() {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    rt.block_on(async {
        let port = crate::server::start().await.expect("servidor");
        println!("http://127.0.0.1:{port}");
        tokio::signal::ctrl_c().await.ok();
    });
}
