fn main() {
    // Si no se compiló el frontend todavía, crea un dist vacío para que rust-embed compile.
    let dist = std::path::Path::new("../dist");
    if !dist.exists() {
        let _ = std::fs::create_dir_all(dist);
        let _ = std::fs::write(dist.join("index.html"), "<!doctype html><p>Ejecuta <code>npm run build</code>.</p>");
    }
    tauri_build::build()
}
