//! Actividad del escritorio para animar la isla (`watch_desktop_activity`): ventanas nuevas de
//! navegador y diálogos de copia de archivos del Explorador. Sólo en Windows (como el original);
//! en macOS/Linux no hay una API pública equivalente sin permisos extra y no se vigila.

#[cfg(target_os = "windows")]
pub fn spawn_watcher() {
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    std::thread::Builder::new()
        .name("dino-actividad".into())
        .spawn(|| {
            let snapshot = || {
                let (b, c) = super::win32::activity_windows();
                (b.into_iter().collect::<HashSet<_>>(), c.into_iter().collect::<HashSet<_>>())
            };
            let (mut prev_browsers, mut prev_copies) = snapshot();
            let mut last_browser: Option<Instant> = None;
            let mut last_copy: Option<Instant> = None;
            let quiet = Duration::from_secs(12);
            while !super::shell::quitting() {
                std::thread::sleep(Duration::from_millis(1250));
                let (browsers, copies) = snapshot();
                let now = Instant::now();
                if browsers.difference(&prev_browsers).next().is_some() && last_browser.map_or(true, |t| now - t > quiet) {
                    emit("browser");
                    last_browser = Some(now);
                }
                if copies.difference(&prev_copies).next().is_some() && last_copy.map_or(true, |t| now - t > quiet) {
                    emit("copy");
                    last_copy = Some(now);
                }
                prev_browsers = browsers;
                prev_copies = copies;
            }
        })
        .ok();
}

#[cfg(target_os = "windows")]
fn emit(kind: &'static str) {
    if let Some(app) = super::shell::app() {
        let _ = app.run_on_main_thread(move || super::shell::emit_island_activity(kind));
    }
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_watcher() {}
