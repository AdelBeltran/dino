//! Memoria del asistente (user/memoria/*.md) e historial de charlas (user/chats/*.json).
//! Port de memory_body/memory_text/update_memory/learn_from/save_memory y de
//! chat_file/list_chats/write_chat/remember_turn/name_chat/propose_title de server.py.

use crate::paths;
use crate::settings;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;

pub const MEMORY_NAMES: &[&str] = settings::MEMORY_NAMES;
const NEW_TITLE: &str = "Nueva charla";

pub static CHAT_ID_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z0-9_-]{8,80}$").unwrap());
static MEMORY_HEADER: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^#+\s*(perfil|preferencias|hechos)$").unwrap());
static SECTION_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^---\s*(perfil|preferencias|hechos)\.md\s*$").unwrap());

/// Serializa las escrituras de los archivos de charla (como `_chat_lock`).
static CHAT_LOCK: Lazy<parking_lot::Mutex<()>> = Lazy::new(|| parking_lot::Mutex::new(()));
/// Serializa las escrituras de la memoria (como `_memory_lock`); se sostiene durante la llamada al modelo.
static MEMORY_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

fn starter(name: &str) -> String {
    let title = match name {
        "perfil" => "Perfil",
        "preferencias" => "Preferencias",
        _ => "Hechos",
    };
    format!("# {title}\n\nSin notas todavía.\n")
}

fn is_empty_note(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "sin notas todavía." | "sin notas todavia.")
}

fn clip_chars(text: &str, n: usize) -> String {
    match text.char_indices().nth(n) {
        Some((i, _)) => text[..i].to_string(),
        None => text.to_string(),
    }
}

/// Nombre de la mascota activa (el nombre del asistente).
pub fn read_name() -> String {
    settings::read_identity().get("nombre").and_then(|v| v.as_str()).unwrap_or("Dino").to_string()
}

fn current_mascot() -> String {
    settings::read_identity()
        .get("mascota")
        .and_then(|v| v.as_str())
        .unwrap_or(settings::DEFAULT_MASCOT)
        .to_string()
}

// ---------------------------------------------------------------- memoria

/// Texto útil de un archivo de memoria (sin el título ni "Sin notas todavía.").
pub fn memory_body(name: &str) -> String {
    let path = paths::memory_dir().join(format!("{name}.md"));
    let Ok(text) = std::fs::read_to_string(path) else { return String::new() };
    text.lines()
        .filter(|line| {
            let s = line.trim();
            !is_empty_note(s) && !MEMORY_HEADER.is_match(s)
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Bloque de memoria para el prompt del sistema ("" si no hay nada).
pub fn memory_text() -> String {
    let mut blocks: Vec<String> = Vec::new();
    let mut total = 0usize;
    for name in MEMORY_NAMES {
        let body = memory_body(name);
        if body.is_empty() {
            continue;
        }
        let mut block = format!("## {name}\n{body}");
        let room = 6000i64 - total as i64;
        if room <= 0 {
            break;
        }
        if block.chars().count() as i64 > room {
            block = clip_chars(&block, room as usize);
        }
        total += block.chars().count();
        blocks.push(block);
    }
    if blocks.is_empty() {
        return String::new();
    }
    format!(
        "Memoria que guardaste de esta persona en su carpeta user. Son sus gustos, rutinas y datos, no sus notas. \
Úsala y no la contradigas. Tu nombre es {}: si ahí dice otro nombre para ti, ignóralo. \
Si ahí dice que la página oficial es softwcloud.com, ignóralo: la página oficial es https://dino.softwcloud.com/.\n\n{}",
        read_name(),
        blocks.join("\n\n")
    )
}

fn write_text_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Herramienta `guardar_memoria`: guarda un gusto, una rutina o un dato en user/memoria. No crea una nota.
pub async fn save_memory(args: &Value) -> Value {
    let mut kind = args.get("tipo").and_then(|v| v.as_str()).unwrap_or("preferencias").trim().to_lowercase();
    if !MEMORY_NAMES.contains(&kind.as_str()) {
        kind = "preferencias".into();
    }
    let raw = match args.get("texto") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return json!({"ok": false, "texto": "Falta qué guardar en la memoria."});
    }
    let line = format!("- {}", clip_chars(&text, 400));
    let _guard = MEMORY_LOCK.lock().await;
    let kind2 = kind.clone();
    let done = tokio::task::spawn_blocking(move || -> std::io::Result<bool> {
        let dir = paths::memory_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{kind2}.md"));
        let current = std::fs::read_to_string(&path).unwrap_or_else(|_| starter(&kind2));
        let kept: Vec<&str> = current.lines().filter(|row| !is_empty_note(row)).collect();
        let body = kept.join("\n").trim_end().to_string();
        if body.lines().any(|row| row == line) {
            return Ok(false);
        }
        write_text_atomic(&path, &format!("{body}\n{line}\n"))?;
        Ok(true)
    })
    .await;
    match done {
        Ok(Ok(false)) => json!({"ok": true, "texto": "Eso ya estaba en tu memoria. No creé una nota."}),
        Ok(Ok(true)) => {
            let place = match kind.as_str() {
                "perfil" => "perfil",
                "hechos" => "hechos",
                _ => "gustos y rutinas",
            };
            json!({"ok": true, "texto": format!("Quedó en tu memoria ({place}), dentro de la carpeta user. No es una nota.")})
        }
        Ok(Err(e)) => json!({"ok": false, "texto": format!("No pude guardar en la memoria: {e}")}),
        Err(e) => json!({"ok": false, "texto": format!("No pude guardar en la memoria: {e}")}),
    }
}

fn language_note() -> &'static str {
    match settings::read_identity().get("idioma").and_then(|v| v.as_str()).unwrap_or("es") {
        "en" => "Escribe las notas en inglés, que es el idioma de la persona.\n",
        "hi" => "Escribe las notas en hindi, con escritura devanagari.\n",
        _ => "Escribe las notas en español.\n",
    }
}

/// Reescribe la memoria con lo duradero de la charla reciente (usa el proveedor activo).
pub async fn update_memory(messages: &[StoredMessage]) -> anyhow::Result<()> {
    let notes: Vec<String> = MEMORY_NAMES
        .iter()
        .map(|name| {
            let path = paths::memory_dir().join(format!("{name}.md"));
            let current = std::fs::read_to_string(path).map(|t| t.trim().to_string()).unwrap_or_else(|_| starter(name).trim().to_string());
            format!("--- {name}.md\n{current}")
        })
        .collect();
    let recent = &messages[messages.len().saturating_sub(4)..];
    let exchange = recent
        .iter()
        .map(|m| format!("{}: {}", if m.role == "user" { "Persona" } else { "Asistente" }, clip_chars(&m.content, 1200)))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Eres quien escribe la memoria de un asistente personal.\n\
Actualiza la memoria solo con datos duraderos de la persona: nombre, gustos, rutinas, \
forma de hablarle, hechos estables y correcciones. Los gustos y las rutinas van en preferencias.md.\n\
No copies la charla. No anotes un pedido de una sola vez.\n\
Si la persona pidió que eso quede solo en sus notas, no lo copies aquí.\n\
No anotes cómo se llama el asistente ni cómo lo llama la persona: ese nombre lo da la mascota elegida y cambia. \
Si las notas actuales lo tienen, quítalo.\n\
No anotes la fecha, la hora ni nada que deje de ser cierto pronto.\n\
Si un dato nuevo contradice uno viejo, quédate con el nuevo.\n\
{}\
Si no hay nada nuevo que guardar, responde exactamente SIN_CAMBIOS.\n\
Si hay cambios, responde solo en este formato, con el contenido completo de cada archivo \
y sin bloques de código:\n\
--- perfil.md\n\
(texto)\n\
--- preferencias.md\n\
(texto)\n\
--- hechos.md\n\
(texto)\n\n\
Notas actuales:\n{}\n\nConversación reciente:\n{}",
        language_note(),
        notes.join("\n"),
        exchange
    );
    let raw = crate::providers::complete_text("", &prompt).await?;
    let mut raw = raw.trim();
    for prefix in ["```markdown", "```md", "```"] {
        if let Some(rest) = raw.strip_prefix(prefix) {
            raw = rest;
            break;
        }
    }
    let raw = raw.strip_suffix("```").unwrap_or(raw).trim();
    if raw.is_empty() || raw.starts_with("SIN_CAMBIOS") {
        return Ok(());
    }
    let mut sections: HashMap<String, Vec<String>> = HashMap::new();
    let mut current: Option<String> = None;
    for line in raw.lines() {
        if let Some(c) = SECTION_RE.captures(line.trim()) {
            let name = c[1].to_string();
            sections.insert(name.clone(), Vec::new());
            current = Some(name);
            continue;
        }
        if let Some(name) = &current {
            sections.get_mut(name).unwrap().push(line.to_string());
        }
    }
    if sections.len() != MEMORY_NAMES.len() || !MEMORY_NAMES.iter().all(|n| sections.contains_key(*n)) {
        tracing::info!("memoria: formato ignorado");
        return Ok(());
    }
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        for (name, lines) in sections {
            let mut text = lines.join("\n").trim().to_string();
            if text.chars().count() > 2400 {
                text = clip_chars(&text, 2400).trim_end().to_string();
            }
            if text.is_empty() {
                text = starter(&name).trim().to_string();
            }
            write_text_atomic(&paths::memory_dir().join(format!("{name}.md")), &format!("{text}\n"))?;
        }
        Ok(())
    })
    .await??;
    tracing::info!("memoria actualizada");
    Ok(())
}

/// Aprende de la charla en segundo plano (nunca falla hacia afuera).
pub async fn learn_from(messages: Vec<StoredMessage>) {
    let _guard = MEMORY_LOCK.lock().await;
    if let Err(e) = update_memory(&messages).await {
        tracing::warn!("memoria: {e}");
    }
}

// ---------------------------------------------------------------- charlas

/// Mensaje que manda el frontend (`Message` en Python).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Message {
    pub role: String,
    #[serde(default, deserialize_with = "null_string")]
    pub content: String,
    #[serde(default, deserialize_with = "null_string")]
    pub mascota: String,
}

fn null_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// Mensaje guardado en user/chats/<id>.json.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mascota: Option<String>,
}

pub fn chat_path(chat_id: &str) -> Option<PathBuf> {
    if CHAT_ID_RE.is_match(chat_id) {
        Some(paths::chats_dir().join(format!("{chat_id}.json")))
    } else {
        None
    }
}

/// Lee una charla. `None` si no existe o está dañada.
pub fn read_chat_file(chat_id: &str) -> Option<serde_json::Map<String, Value>> {
    let path = paths::chats_dir().join(format!("{chat_id}.json"));
    let text = std::fs::read_to_string(path).ok()?;
    let Value::Object(mut data) = serde_json::from_str::<Value>(&text).ok()? else { return None };
    if !data.get("mensajes").map(|m| m.is_array()).unwrap_or(false) {
        data.insert("mensajes".into(), Value::Array(vec![]));
    }
    Some(data)
}

fn text_field(data: &serde_json::Map<String, Value>, key: &str) -> String {
    match data.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn title_of(data: &serde_json::Map<String, Value>) -> String {
    let t = text_field(data, "titulo");
    clip_chars(if t.is_empty() { NEW_TITLE } else { &t }, 80)
}

/// Resumen de una charla para la lista (`{id, titulo, actualizado}`).
pub fn chat_summary(chat_id: &str, data: &serde_json::Map<String, Value>) -> Value {
    let id = text_field(data, "id");
    json!({
        "id": if id.is_empty() { chat_id.to_string() } else { id },
        "titulo": title_of(data),
        "actualizado": text_field(data, "actualizado"),
    })
}

/// Charla completa para `/api/chats/{id}`.
pub fn chat_detail(chat_id: &str, data: &serde_json::Map<String, Value>) -> Value {
    let mut v = chat_summary(chat_id, data);
    v["mensajes"] = data.get("mensajes").cloned().unwrap_or_else(|| json!([]));
    v
}

/// Las 100 charlas más recientes.
pub fn list_chats() -> Vec<Value> {
    let mut found: Vec<Value> = Vec::new();
    let Ok(entries) = std::fs::read_dir(paths::chats_dir()) else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if !CHAT_ID_RE.is_match(stem) {
            continue;
        }
        if let Some(data) = read_chat_file(stem) {
            found.push(chat_summary(stem, &data));
        }
    }
    found.sort_by(|a, b| b["actualizado"].as_str().unwrap_or("").cmp(a["actualizado"].as_str().unwrap_or("")));
    found.truncate(100);
    found
}

/// Últimos 40 mensajes con texto, recortados a 8000 caracteres.
pub fn plain_messages(messages: &[Message]) -> Vec<StoredMessage> {
    let start = messages.len().saturating_sub(40);
    messages[start..]
        .iter()
        .filter_map(|m| {
            let text = m.content.trim();
            if text.is_empty() {
                return None;
            }
            let owner = m.mascota.trim().to_lowercase();
            Some(StoredMessage {
                role: if m.role == "assistant" { "assistant".into() } else { "user".into() },
                content: clip_chars(text, 8000),
                mascota: settings::MASCOTS.iter().any(|(id, _)| *id == owner).then_some(owner),
            })
        })
        .collect()
}

pub fn write_chat(chat_id: &str, record: &Value) -> std::io::Result<()> {
    let path = chat_path(chat_id).ok_or_else(|| std::io::Error::other("Conversación inválida."))?;
    paths::write_json_atomic(&path, record)
}

/// Guarda el turno. Devuelve (título, mensajes para ponerle nombre si todavía no tiene).
pub fn remember_turn(chat_id: &str, messages: &[Message], reply: &str) -> std::io::Result<(String, Option<Vec<StoredMessage>>)> {
    let mut stored = plain_messages(messages);
    let clean = reply.trim();
    if !clean.is_empty() {
        stored.push(StoredMessage { role: "assistant".into(), content: clip_chars(clean, 8000), mascota: Some(current_mascot()) });
    }
    if !stored.iter().any(|m| m.role == "user") {
        return Ok((String::new(), None));
    }
    let _guard = CHAT_LOCK.lock();
    let existing = read_chat_file(chat_id);
    let mut title = existing.as_ref().map(|d| text_field(d, "titulo")).unwrap_or_default();
    let untitled = matches!(title.as_str(), "" | NEW_TITLE | "Sin título");
    let mut pending = None;
    if untitled && stored.iter().any(|m| m.role == "assistant") {
        title = NEW_TITLE.into();
        pending = Some(stored.clone());
    }
    if title.is_empty() {
        title = NEW_TITLE.into();
    }
    let title = clip_chars(&title, 80);
    let start = stored.len().saturating_sub(40);
    let record = json!({
        "id": chat_id,
        "titulo": title,
        "actualizado": chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "mensajes": &stored[start..],
    });
    write_chat(chat_id, &record)?;
    Ok((title, pending))
}

/// Pide al modelo un nombre corto para la charla.
pub async fn propose_title(messages: &[StoredMessage]) -> anyhow::Result<String> {
    let user = messages.iter().find(|m| m.role == "user").map(|m| m.content.as_str()).unwrap_or("");
    let assistant = messages.iter().rev().find(|m| m.role == "assistant").map(|m| m.content.as_str()).unwrap_or("");
    let ask = match settings::read_identity().get("idioma").and_then(|v| v.as_str()).unwrap_or("es") {
        "en" => "Name this conversation in English. 2 to 5 words, no quotes, no final period, and no emoji.\n\n",
        "hi" => "Name this conversation in Hindi using Devanagari. 2 to 5 words, no quotes, no final period, and no emoji.\n\n",
        _ => "Ponle un nombre en español a esta conversación. De 2 a 5 palabras, sin comillas, sin punto final y sin emoji.\n\n",
    };
    let prompt = format!(
        "{ask}Persona: {}\nAsistente: {}\n\nResponde solo el nombre.",
        clip_chars(user, 400),
        clip_chars(assistant, 400)
    );
    let raw = crate::providers::complete_text("", &prompt).await?;
    let title = raw.replace('\n', " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let title = title.trim_matches(|c: char| " \t\"'`“”«».,;:".contains(c));
    Ok(clip_chars(if title.is_empty() { NEW_TITLE } else { title }, 48))
}

/// Pone nombre a una charla que todavía se llama "Nueva charla".
pub async fn name_chat(chat_id: String, messages: Vec<StoredMessage>) {
    let title = match propose_title(&messages).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!("titulo: {e}");
            return;
        }
    };
    if title.is_empty() || title == NEW_TITLE {
        return;
    }
    let id = chat_id.clone();
    let t = title.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let _guard = CHAT_LOCK.lock();
        let Some(mut data) = read_chat_file(&id) else { return };
        if !matches!(text_field(&data, "titulo").as_str(), "" | NEW_TITLE | "Sin título") {
            return;
        }
        data.insert("titulo".into(), Value::String(clip_chars(&t, 80)));
        let _ = write_chat(&id, &Value::Object(data));
    })
    .await;
    tracing::info!("titulo: {title}");
}

// ---------------------------------------------------------------- trabajo en segundo plano

/// Aprende en segundo plano de mensajes en JSON (`{role, content}`), para quien no usa `StoredMessage`.
pub fn spawn_learn(snapshot: Vec<Value>) {
    let msgs: Vec<StoredMessage> = snapshot.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
    if msgs.is_empty() {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(learn_from(msgs));
    }
}

#[derive(Default)]
struct Held {
    learn: Option<Vec<StoredMessage>>,
    name: Option<Vec<StoredMessage>>,
}

static HELD: Lazy<parking_lot::Mutex<HashMap<String, Held>>> = Lazy::new(Default::default);

/// Durante una llamada local el modelo atiende solo la llamada; aprender y titular esperan a colgar.
pub fn hold_background(chat_id: &str) {
    HELD.lock().insert(chat_id.to_string(), Held::default());
}

pub fn release_background(chat_id: &str) {
    let held = HELD.lock().remove(chat_id);
    let Some(held) = held else { return };
    if let Some(snapshot) = held.learn {
        tokio::spawn(learn_from(snapshot));
    }
    if let Some(pending) = held.name {
        tokio::spawn(name_chat(chat_id.to_string(), pending));
    }
}

pub fn after_turn(chat_id: &str, snapshot: Option<Vec<StoredMessage>>, pending: Option<Vec<StoredMessage>>) {
    {
        let mut map = HELD.lock();
        if let Some(held) = map.get_mut(chat_id) {
            if snapshot.is_some() {
                held.learn = snapshot;
            }
            if pending.is_some() {
                held.name = pending;
            }
            return;
        }
    }
    if let Some(snapshot) = snapshot {
        tokio::spawn(learn_from(snapshot));
    }
    if let Some(pending) = pending {
        tokio::spawn(name_chat(chat_id.to_string(), pending));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_ids() {
        assert!(CHAT_ID_RE.is_match("abcdefgh"));
        assert!(CHAT_ID_RE.is_match("1234-5678_abcd"));
        assert!(!CHAT_ID_RE.is_match("short"));
        assert!(!CHAT_ID_RE.is_match("../../etc/passwd"));
    }

    #[test]
    fn plain_keeps_last_40() {
        let msgs: Vec<Message> = (0..50)
            .map(|i| Message { role: if i % 2 == 0 { "user".into() } else { "assistant".into() }, content: format!("m{i}"), mascota: "dino".into() })
            .collect();
        let out = plain_messages(&msgs);
        assert_eq!(out.len(), 40);
        assert_eq!(out[0].content, "m10");
        assert_eq!(out[0].mascota.as_deref(), Some("dino"));
    }
}
