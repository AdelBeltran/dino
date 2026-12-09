//! Modelos GGUF que ya están en el PC (descargados con Ollama, LM Studio, Jan, Hugging Face…):
//! se ofrecen en la pestaña Local sin volver a descargarlos. Nunca se borran ni se mueven.

use super::LocalModel;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Por debajo de esto no es un modelo de chat (vocabularios, proyectores pequeños…).
const MIN_BYTES: u64 = 200_000_000;
const PREFIX: &str = "pc:";
const MULTI: &[&str] = &["es", "en", "hi", "pt", "fr", "de", "it", "zh", "ja"];

/// Un modelo encontrado. Los `&'static` se crean una sola vez por id (se reutilizan entre escaneos).
struct Cache {
    at: Option<Instant>,
    list: Vec<&'static LocalModel>,
    by_id: HashMap<String, &'static LocalModel>,
    origin: HashMap<String, &'static str>,
}

static CACHE: Lazy<Mutex<Cache>> =
    Lazy::new(|| Mutex::new(Cache { at: None, list: Vec::new(), by_id: HashMap::new(), origin: HashMap::new() }));

pub fn is_external(model: &LocalModel) -> bool {
    model.id.starts_with(PREFIX)
}

/// De dónde salió (Ollama, LM Studio…), para mostrarlo en la lista.
pub fn origin(model: &LocalModel) -> &'static str {
    CACHE.lock().origin.get(model.id).copied().unwrap_or("")
}

/// Modelos del PC (escaneo cacheado unos segundos).
pub fn list() -> Vec<&'static LocalModel> {
    let mut cache = CACHE.lock();
    if cache.at.map(|t| t.elapsed() < Duration::from_secs(15)).unwrap_or(false) {
        return cache.list.clone();
    }
    // Varias etiquetas de Ollama pueden ser el mismo archivo (modelos personalizados con otro
    // nombre): se muestra una vez, con los otros nombres entre paréntesis.
    let mut groups: Vec<(Hit, Vec<String>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for hit in scan() {
        let key = hit.path.to_string_lossy().to_lowercase();
        match at.get(&key) {
            Some(&i) => groups[i].1.push(hit.name),
            None => {
                at.insert(key, groups.len());
                groups.push((hit, Vec::new()));
            }
        }
    }
    let mut list = Vec::new();
    for (mut hit, aliases) in groups {
        let id = format!("{PREFIX}{}:{}", hit.source_id, hit.name);
        if !aliases.is_empty() {
            hit.name = format!("{} ({})", hit.name, aliases.join(", "));
        }
        let model = match cache.by_id.get(&id) {
            Some(m) if m.archivo == hit.path.to_string_lossy() && m.bytes == hit.bytes && m.nombre == hit.name => *m,
            _ => {
                let leaked: &'static LocalModel = Box::leak(Box::new(LocalModel {
                    id: Box::leak(id.clone().into_boxed_str()),
                    nombre: Box::leak(hit.name.clone().into_boxed_str()),
                    archivo: Box::leak(hit.path.to_string_lossy().into_owned().into_boxed_str()),
                    url: "",
                    bytes: hit.bytes,
                    // Pesos + contexto + margen del sistema.
                    ram: hit.bytes + hit.bytes / 5 + 2_000_000_000,
                    descripcion: "",
                    idiomas: MULTI,
                }));
                cache.by_id.insert(id.clone(), leaked);
                leaked
            }
        };
        cache.origin.insert(id, hit.source);
        list.push(model);
    }
    list.sort_by(|a, b| a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()));
    cache.list = list.clone();
    cache.at = Some(Instant::now());
    list
}

pub fn by_id(id: &str) -> Option<&'static LocalModel> {
    if !id.starts_with(PREFIX) {
        return None;
    }
    if let Some(m) = CACHE.lock().by_id.get(id).copied() {
        if Path::new(m.archivo).is_file() {
            return Some(m);
        }
    }
    list().into_iter().find(|m| m.id == id)
}

struct Hit {
    source: &'static str,
    source_id: &'static str,
    name: String,
    path: PathBuf,
    bytes: u64,
}

fn scan() -> Vec<Hit> {
    let mut out = Vec::new();
    for dir in ollama_dirs() {
        scan_ollama(&dir, &mut out);
    }
    for (source, source_id, dir) in gguf_dirs() {
        scan_gguf_tree(source, source_id, &dir, &mut out);
    }
    out
}

fn is_gguf(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).map(|_| &magic == b"GGUF").unwrap_or(false)
}

// ------------------------------------------------------------------ Ollama

fn ollama_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(env) = std::env::var("OLLAMA_MODELS") {
        if !env.trim().is_empty() {
            dirs.push(PathBuf::from(env.trim()));
        }
    }
    let home = crate::paths::home();
    dirs.push(home.join(".ollama").join("models"));
    #[cfg(target_os = "linux")]
    {
        dirs.push(PathBuf::from("/usr/share/ollama/.ollama/models"));
        dirs.push(PathBuf::from("/var/lib/ollama/.ollama/models"));
    }
    dirs.into_iter().filter(|d| d.join("manifests").is_dir()).collect()
}

/// `manifests/<registro>/<espacio>/<modelo>/<etiqueta>` → capa `image.model` → `blobs/sha256-…` (GGUF).
fn scan_ollama(root: &Path, out: &mut Vec<Hit>) {
    let manifests = root.join("manifests");
    for entry in walkdir::WalkDir::new(&manifests).min_depth(4).max_depth(4).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(&manifests) else { continue };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let [registry, space, model, tag] = parts.as_slice() else { continue };
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        let Ok(manifest) = serde_json::from_str::<Value>(&text) else { continue };
        let Some(layer) = manifest["layers"]
            .as_array()
            .and_then(|l| l.iter().find(|x| x["mediaType"].as_str() == Some("application/vnd.ollama.image.model")))
        else {
            continue;
        };
        let Some(digest) = layer["digest"].as_str() else { continue };
        let blob = root.join("blobs").join(digest.replace(':', "-"));
        let Ok(meta) = std::fs::metadata(&blob) else { continue };
        if meta.len() < MIN_BYTES || !is_gguf(&blob) {
            continue;
        }
        let mut name = if space == "library" { format!("{model}:{tag}") } else { format!("{space}/{model}:{tag}") };
        if registry != "registry.ollama.ai" {
            name = format!("{registry}/{name}");
        }
        out.push(Hit { source: "Ollama", source_id: "ollama", name, path: blob, bytes: meta.len() });
    }
}

// ------------------------------------------------------------------ carpetas con .gguf

fn gguf_dirs() -> Vec<(&'static str, &'static str, PathBuf)> {
    let home = crate::paths::home();
    let mut dirs = Vec::new();
    // LM Studio: carpeta configurable en settings.json.
    let lms_settings = crate::paths::read_json(&home.join(".lmstudio").join("settings.json"));
    if let Some(custom) = lms_settings.get("downloadsFolder").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        dirs.push(("LM Studio", "lmstudio", PathBuf::from(custom)));
    }
    dirs.push(("LM Studio", "lmstudio", home.join(".lmstudio").join("models")));
    dirs.push(("LM Studio", "lmstudio", home.join(".cache").join("lm-studio").join("models")));
    // Jan.
    if let Some(data) = dirs::data_dir() {
        dirs.push(("Jan", "jan", data.join("Jan").join("data").join("llamacpp").join("models")));
    }
    dirs.push(("Jan", "jan", home.join("jan").join("models")));
    // GPT4All.
    if let Some(local) = dirs::data_local_dir() {
        dirs.push(("GPT4All", "gpt4all", local.join("nomic.ai").join("GPT4All")));
    }
    // Hugging Face (huggingface-cli download) y carpetas típicas.
    let hf = std::env::var("HF_HOME").map(PathBuf::from).unwrap_or_else(|_| home.join(".cache").join("huggingface"));
    dirs.push(("Hugging Face", "hf", hf.join("hub")));
    dirs.push(("Carpeta models", "models", home.join("models")));
    dirs.push(("Carpeta models", "models", home.join(".models")));
    dirs.into_iter().filter(|(_, _, d)| d.is_dir()).collect()
}

fn scan_gguf_tree(source: &'static str, source_id: &'static str, root: &Path, out: &mut Vec<Hit>) {
    let walker = walkdir::WalkDir::new(root).max_depth(6).follow_links(true).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        !(e.file_type().is_dir() && (name.starts_with('.') && e.depth() > 0 || name == "node_modules"))
    });
    for entry in walker.flatten().take(20_000) {
        let path = entry.path();
        let fname = entry.file_name().to_string_lossy().to_lowercase();
        if !fname.ends_with(".gguf") || fname.contains("mmproj") || fname.contains("vocab") {
            continue;
        }
        // Modelos partidos en varios archivos: solo se puede abrir el primero.
        if let Some(pos) = fname.find("-of-") {
            if !fname[..pos].ends_with("00001") {
                continue;
            }
        }
        let Ok(meta) = std::fs::metadata(path) else { continue };
        if meta.len() < MIN_BYTES || !is_gguf(path) {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap_or(path);
        // LM Studio guarda `editor/repo/archivo.gguf`: el nombre útil es el archivo; en HF el repo.
        let name = if source_id == "hf" {
            rel.components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().trim_start_matches("models--").replace("--", "/"))
                .map(|repo| format!("{repo} · {}", entry.file_name().to_string_lossy().trim_end_matches(".gguf")))
                .unwrap_or_default()
        } else {
            entry.file_name().to_string_lossy().trim_end_matches(".gguf").trim_end_matches(".GGUF").to_string()
        };
        out.push(Hit { source, source_id, name, path: path.to_path_buf(), bytes: meta.len() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ollama_layout() {
        let dir = std::env::temp_dir().join(format!("dino-found-{}", std::process::id()));
        let man = dir.join("manifests/registry.ollama.ai/library/qwen3");
        std::fs::create_dir_all(&man).unwrap();
        std::fs::create_dir_all(dir.join("blobs")).unwrap();
        std::fs::write(
            man.join("4b"),
            r#"{"layers":[{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:abc"}]}"#,
        )
        .unwrap();
        // Demasiado pequeño: se ignora.
        std::fs::write(dir.join("blobs/sha256-abc"), b"GGUF....").unwrap();
        let mut out = Vec::new();
        scan_ollama(&dir, &mut out);
        assert!(out.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
