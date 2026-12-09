//! Carpetas del usuario. Todo lo que el usuario guarda vive en `user/` dentro de la carpeta
//! de datos de la plataforma (Windows: %APPDATA%/Dino, macOS: ~/Library/Application Support/Dino,
//! Linux: ~/.local/share/Dino). Se puede forzar con la variable DINO_HOME.

use once_cell::sync::Lazy;
use std::path::{Path, PathBuf};

pub static ROOT: Lazy<PathBuf> = Lazy::new(|| {
    if let Ok(custom) = std::env::var("DINO_HOME") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    dirs::data_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")))
        .join("Dino")
});

pub fn root() -> &'static Path {
    &ROOT
}
pub fn user_dir() -> PathBuf {
    ROOT.join("user")
}
pub fn memory_dir() -> PathBuf {
    user_dir().join("memoria")
}
pub fn tools_dir() -> PathBuf {
    user_dir().join("herramientas")
}
pub fn chats_dir() -> PathBuf {
    user_dir().join("chats")
}
pub fn identity_path() -> PathBuf {
    user_dir().join("identidad.json")
}
pub fn pc_id_path() -> PathBuf {
    user_dir().join("pc.json")
}
pub fn keys_path() -> PathBuf {
    user_dir().join("claves.json")
}
pub fn integrity_path() -> PathBuf {
    user_dir().join("integridad.json")
}
pub fn attachments_dir() -> PathBuf {
    user_dir().join("adjuntos")
}
/// Binarios descargados (llama-server, sherpa-onnx…).
pub fn engines_dir() -> PathBuf {
    user_dir().join("motor")
}
/// Modelos descargados (LLM gguf, voces, oído).
pub fn models_dir() -> PathBuf {
    user_dir().join("modelos")
}
pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Escribe JSON de forma atómica (archivo temporal + rename).
pub fn write_json_atomic(path: &Path, value: &serde_json::Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn read_json(path: &Path) -> serde_json::Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(serde_json::Value::Object(Default::default()))
}
