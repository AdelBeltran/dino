//! Lectura, escritura y búsqueda de archivos (`backend/archivos.py`).
//!
//! Se lee el archivo con líneas numeradas, se escribe el contenido completo, se cambia un
//! trozo exacto y se busca por nombre o por texto. Un .docx se arma aquí, sin abrir Word.

use super::shell::{absolute, expand_user, expand_vars};
use super::{arg_int, arg_str};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const READ_CHARS: usize = 100_000;
pub const WRITE_CHARS: usize = 400_000;
pub const SEARCH_HITS: usize = 40;
const SKIP_DIRS: &[&str] = &["node_modules", ".git", ".venv", "__pycache__", "AppData", "dist-exe", ".cursor"];

static READ_STAMP: Lazy<Mutex<HashMap<String, u128>>> = Lazy::new(|| Mutex::new(HashMap::new()));
static DESKTOP: Lazy<PathBuf> = Lazy::new(|| {
    if let Some(d) = dirs::desktop_dir() {
        if d.is_dir() {
            return d;
        }
    }
    let home = crate::paths::home();
    for c in [home.join("Desktop"), home.join("OneDrive").join("Desktop"), home.join("Escritorio")] {
        if c.is_dir() {
            return c;
        }
    }
    home.join("Desktop")
});

/// Error de herramienta con el texto que ve el modelo.
#[derive(Debug)]
pub struct Fail(pub String);

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Fail(format!("No pude usar ese archivo: {e}"))
    }
}
impl From<zip::result::ZipError> for Fail {
    fn from(e: zip::result::ZipError) -> Self {
        Fail(format!("No pude usar ese archivo: {e}"))
    }
}

type R<T> = Result<T, Fail>;

pub fn desktop_dir() -> &'static Path {
    &DESKTOP
}

pub fn fail(text: &str) -> Value {
    json!({"ok": false, "error": text, "texto": text})
}

fn ok(text: &str, ruta: &Path) -> Value {
    json!({"ok": true, "texto": text, "ruta": ruta.to_string_lossy()})
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Ruta del usuario: "Escritorio\x" o "Desktop/x" van al Escritorio; las relativas a `cwd`.
pub fn resolve_user_path(raw: &str, cwd: &str) -> R<PathBuf> {
    let text = raw.trim().trim_matches('"').trim_matches('\'');
    if text.is_empty() {
        return Err(Fail("Falta la ruta.".into()));
    }
    let folded = text.replace('\\', "/");
    let low = folded.to_lowercase();
    for label in ["escritorio", "desktop"] {
        if low == label || low.starts_with(&format!("{label}/")) {
            let rest = folded[label.len()..].trim_start_matches('/');
            let mut p = DESKTOP.clone();
            for part in rest.split('/').filter(|s| !s.is_empty()) {
                p.push(part);
            }
            return Ok(super::shell::normalize(&p));
        }
    }
    let expanded = expand_user(&expand_vars(text));
    Ok(absolute(Path::new(&expanded), cwd))
}

fn starts_with_ci(path: &Path, root: &Path) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        let p = shown(path).to_lowercase().replace('\\', "/");
        let r = shown(root).to_lowercase().replace('\\', "/");
        let r = r.trim_end_matches('/');
        p == r || p.starts_with(&format!("{r}/"))
    } else {
        path.starts_with(root)
    }
}

fn system_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let win = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let mut v = vec![PathBuf::from(win), PathBuf::from(r"C:\Program Files"), PathBuf::from(r"C:\Program Files (x86)")];
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(p) = std::env::var(var) {
                v.push(PathBuf::from(p));
            }
        }
        v
    }
    #[cfg(target_os = "macos")]
    {
        ["/System", "/usr", "/bin", "/sbin", "/Library", "/Applications", "/private/etc"].iter().map(PathBuf::from).collect()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        ["/usr", "/bin", "/sbin", "/lib", "/lib64", "/etc", "/boot", "/proc", "/sys", "/opt", "/snap"].iter().map(PathBuf::from).collect()
    }
}

/// Carpeta del programa instalado (donde vive el ejecutable).
fn app_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    // macOS: Dino.app/Contents/MacOS -> Dino.app
    #[cfg(target_os = "macos")]
    {
        if let Some(app) = dir.ancestors().find(|a| a.extension().map(|e| e == "app").unwrap_or(false)) {
            return Some(app.to_path_buf());
        }
    }
    Some(dir)
}

fn guard(path: &Path, write: bool) -> Option<&'static str> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let in_user = path.components().any(|c| c.as_os_str().to_string_lossy().to_lowercase() == "user");
    if (name == "claves.json" || name == "integridad.json") && in_user {
        return Some("Ese archivo guarda datos internos del programa y no se toca.");
    }
    if !write {
        return None;
    }
    if system_roots().iter().any(|root| starts_with_ci(path, root)) {
        return Some("No escribo dentro de las carpetas del sistema.");
    }
    if let Some(app) = app_dir() {
        if starts_with_ci(path, &app) {
            return Some("Esa carpeta es del programa. Guarda el archivo en el Escritorio o en Documentos.");
        }
    }
    None
}

fn mtime_ns(path: &Path) -> Option<u128> {
    std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_nanos())
}

fn stamp(path: &Path) {
    let key = shown(path);
    match mtime_ns(path) {
        Some(m) => {
            READ_STAMP.lock().insert(key, m);
        }
        None => {
            READ_STAMP.lock().remove(&key);
        }
    }
}

fn seen(path: &Path) -> bool {
    match mtime_ns(path) {
        Some(m) => READ_STAMP.lock().get(&shown(path)) == Some(&m),
        None => false,
    }
}

// ---------------------------------------------------------------- Word

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

pub fn read_docx(path: &Path) -> R<String> {
    let file = std::fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut xml = String::new();
    {
        use std::io::Read;
        let mut entry = zip.by_name("word/document.xml")?;
        let mut raw = Vec::new();
        entry.read_to_end(&mut raw)?;
        xml.push_str(&String::from_utf8_lossy(&raw));
    }
    static TAGS: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
    static GAPS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());
    let xml = xml.replace("</w:p>", "\n").replace("<w:tab/>", "\t").replace("<w:br/>", "\n").replace("<w:br />", "\n");
    let text = xml_unescape(&TAGS.replace_all(&xml, ""));
    Ok(GAPS.replace_all(&text, "\n\n").trim().to_string())
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn write_docx(path: &Path, text: &str) -> R<()> {
    static PARA: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n\s*\n").unwrap());
    let trimmed = text.trim();
    let mut body = String::new();
    for paragraph in PARA.split(trimmed) {
        let mut pieces = String::new();
        for (i, line) in paragraph.split('\n').enumerate() {
            if i > 0 {
                pieces.push_str("<w:br/>");
            }
            pieces.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", xml_escape(line)));
        }
        body.push_str(&format!("<w:p><w:r>{pieces}</w:r></w:p>"));
    }
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in [("[Content_Types].xml", types.as_bytes()), ("_rels/.rels", rels.as_bytes()), ("word/document.xml", document.as_bytes())] {
        zip.start_file(name, opts)?;
        zip.write_all(data)?;
    }
    zip.finish()?;
    Ok(())
}

// ---------------------------------------------------------------- texto

fn suffix(path: &Path) -> String {
    path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

pub fn read_text(path: &Path) -> R<String> {
    let suf = suffix(path);
    if suf == ".docx" {
        return read_docx(path);
    }
    if [".doc", ".pdf", ".xlsx", ".xls", ".pptx", ".odt", ".ods", ".odp", ".zip"].contains(&suf.as_str()) {
        return Err(Fail(format!("{suf} no se lee como texto. Usa analizar_archivo con esta misma ruta.")));
    }
    if [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".mp3", ".wav", ".m4a", ".mp4", ".mov"].contains(&suf.as_str()) {
        return Err(Fail("Es una imagen, un audio o un video. Usa analizar_archivo con esta misma ruta.".into()));
    }
    let data = std::fs::read(path)?;
    if data[..data.len().min(4096)].contains(&0) {
        return Err(Fail("Es un archivo binario. Usa analizar_archivo con esta misma ruta.".into()));
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// Líneas como `str.splitlines()` (\n, \r\n o \r).
fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            b'\r' => {
                out.push(&text[start..i]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < bytes.len() {
        out.push(&text[start..]);
    }
    out
}

fn numbered(text: &str, start: i64, limit: i64) -> (String, bool) {
    let lines = split_lines(text);
    let begin = start.max(1) as usize;
    let limit = limit.max(1) as usize;
    let from = (begin - 1).min(lines.len());
    let chunk = &lines[from..(from + limit).min(lines.len())];
    let mut more = from + chunk.len() < lines.len();
    let mut shown = chunk.iter().enumerate().map(|(i, l)| format!("{}|{}", begin + i, l)).collect::<Vec<_>>().join("\n");
    if shown.chars().count() > READ_CHARS {
        shown = shown.chars().take(READ_CHARS).collect();
        more = true;
    }
    (shown, more)
}

fn strip_line_numbers(content: &str) -> String {
    static NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*\d+\|").unwrap());
    let lines = split_lines(content);
    if !lines.is_empty() && lines.iter().all(|l| l.trim().is_empty() || NUM.is_match(l)) {
        return lines.iter().map(|l| NUM.replace(l, "").into_owned()).collect::<Vec<_>>().join("\n");
    }
    content.to_string()
}

fn write_text(path: &Path, content: &str) -> R<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if suffix(path) == ".docx" {
        return write_docx(path, content);
    }
    std::fs::write(path, content)?;
    Ok(())
}

// ---------------------------------------------------------------- operaciones

fn list_dir(path: &Path) -> String {
    let mut entries: Vec<(bool, String)> = std::fs::read_dir(path)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().into_owned())).collect())
        .unwrap_or_default();
    entries.sort_by(|a, b| (!a.0, a.1.to_lowercase()).cmp(&(!b.0, b.1.to_lowercase())));
    let names: Vec<String> = entries.into_iter().take(200).map(|(d, n)| format!("{}\t{n}", if d { "carpeta" } else { "archivo" })).collect();
    if names.is_empty() { "(vacía)".into() } else { names.join("\n") }
}

pub fn leer(ruta: &str, cwd: &str, inicio: i64, limite: i64) -> R<Value> {
    let path = resolve_user_path(ruta, cwd)?;
    if let Some(b) = guard(&path, false) {
        return Ok(fail(b));
    }
    if path.is_dir() {
        return Ok(ok(&list_dir(&path), &path));
    }
    if !path.is_file() {
        return Ok(fail(&format!("No existe: {}", shown(&path))));
    }
    let text = read_text(&path)?;
    stamp(&path);
    let (lines, more) = numbered(&text, inicio, limite);
    let mut note = format!("Archivo: {}\nLas líneas van numeradas. Esos números no son del archivo.\n", shown(&path));
    if more {
        note.push_str("Hay más. Vuelve a leer con un inicio más alto.\n");
    }
    Ok(ok(&(note + &lines), &path))
}

pub fn escribir(ruta: &str, contenido: &str, cwd: &str) -> R<Value> {
    let content = strip_line_numbers(contenido);
    if content.trim().is_empty() {
        return Ok(fail("El contenido llegó vacío. No borro el archivo."));
    }
    if content.chars().count() > WRITE_CHARS {
        return Ok(fail("El texto es demasiado largo para guardarlo de una vez."));
    }
    let path = resolve_user_path(ruta, cwd)?;
    if let Some(b) = guard(&path, true) {
        return Ok(fail(b));
    }
    if suffix(&path) == ".doc" {
        return Ok(fail("Usa una ruta .docx. No abras Word."));
    }
    let existed = path.exists();
    if existed && !seen(&path) {
        return Ok(fail("Ese archivo ya existe. Léelo con leer_archivo y después escribe el contenido completo, o cambia solo un trozo con editar_archivo."));
    }
    write_text(&path, &content)?;
    stamp(&path);
    let verb = if existed { "Reemplacé" } else { "Creé" };
    Ok(ok(&format!("{verb} {}. Ya quedó guardado. No lo vuelvas a guardar.", shown(&path)), &path))
}

pub fn editar(ruta: &str, buscar: &str, reemplazar: &str, cwd: &str) -> R<Value> {
    if buscar.is_empty() {
        return Ok(fail("Falta el texto que hay que buscar."));
    }
    let path = resolve_user_path(ruta, cwd)?;
    if let Some(b) = guard(&path, true) {
        return Ok(fail(b));
    }
    if !path.is_file() {
        return Ok(fail(&format!("No existe: {}", shown(&path))));
    }
    let text = read_text(&path)?;
    let count = text.matches(buscar).count();
    if count == 0 {
        return Ok(fail("No encontré ese texto exacto. Lee el archivo y copia el trozo tal cual, sin los números de línea."));
    }
    if count > 1 {
        return Ok(fail(&format!("Ese texto aparece {count} veces. Incluye más contexto para que sea único.")));
    }
    write_text(&path, &text.replacen(buscar, reemplazar, 1))?;
    stamp(&path);
    Ok(ok(&format!("Cambié el trozo en {}.", shown(&path)), &path))
}

const CONTENT_EXT: &[&str] = &[".txt", ".md", ".json", ".csv", ".py", ".docx", ".log"];

pub fn buscar(consulta: &str, ruta: &str, modo: &str, cwd: &str) -> R<Value> {
    let query = consulta.trim();
    let mut mode = modo.trim().to_lowercase();
    if !["nombre", "contenido", "carpeta"].contains(&mode.as_str()) {
        mode = "nombre".into();
    }
    let root = if ruta.trim().is_empty() { crate::paths::home() } else { resolve_user_path(ruta, cwd)? };
    if let Some(b) = guard(&root, false) {
        return Ok(fail(b));
    }
    if mode == "carpeta" {
        if !root.is_dir() {
            return Ok(fail(&format!("No es una carpeta: {}", shown(&root))));
        }
        return leer(&shown(&root), cwd, 1, 200);
    }
    if query.is_empty() {
        return Ok(fail("Falta qué buscar."));
    }
    if !root.exists() {
        return Ok(fail(&format!("No existe: {}", shown(&root))));
    }
    let needle = query.to_lowercase();
    let mut hits: Vec<String> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut count = 0usize;
    let base = if root.is_dir() { root.clone() } else { root.parent().map(Path::to_path_buf).unwrap_or_else(|| root.clone()) };
    let mut dirs: std::collections::VecDeque<PathBuf> = std::collections::VecDeque::new();
    let mut files: Vec<PathBuf> = Vec::new();
    if root.is_file() && mode == "contenido" {
        files.push(root.clone());
    } else {
        dirs.push_back(base);
    }
    let check_content = |entry: &Path, hits: &mut Vec<String>| {
        if !CONTENT_EXT.contains(&suffix(entry).as_str()) {
            return;
        }
        if std::fs::metadata(entry).map(|m| m.len() > 1_000_000).unwrap_or(true) {
            return;
        }
        let Ok(text) = read_text(entry) else { return };
        for (n, line) in split_lines(&text).iter().enumerate() {
            if line.to_lowercase().contains(&needle) {
                let snippet: String = line.trim().chars().take(180).collect();
                hits.push(format!("{}:{}: {snippet}", shown(entry), n + 1));
                break;
            }
        }
    };
    for f in &files {
        check_content(f, &mut hits);
    }
    'outer: while let Some(current) = dirs.pop_front() {
        if Instant::now() >= deadline || hits.len() >= SEARCH_HITS || count >= 5000 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&current) else { continue };
        for entry in rd.filter_map(|e| e.ok()) {
            count += 1;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if !SKIP_DIRS.contains(&name.as_str()) && !name.starts_with('.') {
                    dirs.push_back(path);
                }
                continue;
            }
            if mode == "nombre" && name.to_lowercase().contains(&needle) {
                hits.push(shown(&path));
            } else if mode == "contenido" {
                check_content(&path, &mut hits);
            }
            if hits.len() >= SEARCH_HITS {
                break 'outer;
            }
        }
    }
    if hits.is_empty() {
        return Ok(ok(&format!("No encontré '{query}' en {}.", shown(&root)), &root));
    }
    Ok(ok(&hits.join("\n"), &root))
}

async fn analizar(args: &Value, cwd: &str) -> R<Value> {
    let path = resolve_user_path(&arg_str(args, "ruta"), cwd)?;
    if let Some(b) = guard(&path, false) {
        return Ok(fail(b));
    }
    if path.is_dir() {
        let cwd = cwd.to_string();
        let p = shown(&path);
        return blocking(move || leer(&p, &cwd, 1, 200)).await;
    }
    if !path.is_file() {
        return Ok(fail(&format!("No existe: {}", shown(&path))));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match super::analyze::analyze(&path, &arg_str(args, "pregunta"), arg_int(args, "parte", 1)).await {
        Ok(v) => Ok(v),
        Err(e) => Ok(fail(&format!("No pude analizar {name}: {e}"))),
    }
}

async fn blocking<F>(f: F) -> R<Value>
where
    F: FnOnce() -> R<Value> + Send + 'static,
{
    tokio::task::spawn_blocking(f).await.unwrap_or_else(|e| Err(Fail(format!("No pude usar ese archivo: {e}"))))
}

/// Ejecuta una herramienta de archivos y devuelve el dict de Python (`ok`, `texto`, `ruta` / `error`).
pub async fn run(name: &str, args: &Value, cwd: &str) -> Value {
    let a = args.clone();
    let c = cwd.to_string();
    let out = match name {
        "leer_archivo" => blocking(move || leer(&arg_str(&a, "ruta"), &c, arg_int(&a, "inicio", 1), arg_int(&a, "limite", 200))).await,
        "escribir_archivo" => blocking(move || escribir(&arg_str(&a, "ruta"), &arg_str(&a, "contenido"), &c)).await,
        "editar_archivo" => blocking(move || editar(&arg_str(&a, "ruta"), &arg_str(&a, "buscar"), &arg_str(&a, "reemplazar"), &c)).await,
        "buscar_archivos" => blocking(move || {
            let modo = { let m = arg_str(&a, "modo"); if m.is_empty() { "nombre".into() } else { m } };
            buscar(&arg_str(&a, "consulta"), &arg_str(&a, "ruta"), &modo, &c)
        })
        .await,
        "analizar_archivo" => analizar(args, cwd).await,
        _ => return fail("No conozco esa operación de archivos."),
    };
    out.unwrap_or_else(|Fail(t)| fail(&t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbering() {
        let (s, more) = numbered("a\nb\nc", 2, 1);
        assert_eq!(s, "2|b");
        assert!(more);
        assert_eq!(strip_line_numbers("1|hola\n2|chao"), "hola\nchao");
        assert_eq!(strip_line_numbers("hola\n2|chao"), "hola\n2|chao");
    }

    #[test]
    fn write_read_edit_docx() {
        let dir = std::env::temp_dir().join(format!("dino-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cwd = dir.to_string_lossy().to_string();
        let r = escribir("a.txt", "uno\ndos", &cwd).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        // Ya existe y lo escribimos nosotros: queda marcado como leído.
        let r = editar("a.txt", "dos", "tres", &cwd).unwrap();
        assert_eq!(r["ok"], true, "{r}");
        let r = leer("a.txt", &cwd, 1, 200).unwrap();
        assert!(r["texto"].as_str().unwrap().contains("2|tres"));
        let r = escribir("doc.docx", "Título\n\nPárrafo <1> & más", &cwd).unwrap();
        assert_eq!(r["ok"], true);
        let text = read_docx(&dir.join("doc.docx")).unwrap();
        assert_eq!(text, "Título\nPárrafo <1> & más");
        let r = buscar("tres", &cwd, "contenido", &cwd).unwrap();
        assert!(r["texto"].as_str().unwrap().contains("a.txt:1: tres") || r["texto"].as_str().unwrap().contains("a.txt:2: tres"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
