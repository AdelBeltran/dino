//! Identidad (`user/identidad.json`) y claves/proveedores (`user/claves.json`).
//! Port de read_identity/write_identity/read_keys/write_keys/catalog de server.py, ampliado con
//! Claude (Anthropic) y "Tu servidor" (cualquier API compatible con OpenAI, Ollama o Anthropic).

use crate::error::ApiError;
use crate::paths;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub const MASCOTS: &[(&str, &str)] = &[("luna", "Luna"), ("dino", "Dino"), ("panter", "Panter"), ("atlas", "Atlas")];
pub const DEFAULT_MASCOT: &str = "dino";
pub const SENSITIVITIES: &[&str] = &["baja", "media", "alta"];
pub const LANGUAGES: &[&str] = &["es", "en", "hi"];
pub const WAKE_MIN_CONF: f64 = 0.45;
pub const IDENTITY_NOTE: &str = "Este archivo guarda lo que elegiste: la mascota, el micrófono, la sensibilidad y el idioma. Los textos de la interfaz viven en el programa. Esta carpeta user no se reemplaza al actualizar.";

pub const GEMINI_MODELS: &[(&str, &str)] = &[
    ("gemini-4-argon", "Gemini 4 Argon"),
    ("gemini-3.8-flash", "Gemini 3.8 Flash"),
    ("gemini-3.6-flash", "Gemini 3.6 Flash"),
    ("gemini-3.5-flash", "Gemini 3.5 Flash"),
    ("gemini-3.5-flash-lite", "Gemini 3.5 Flash-Lite"),
    ("gemini-3.1-pro-preview", "Gemini 3.1 Pro"),
];
pub const OPENAI_MODELS: &[(&str, &str)] = &[
    ("gpt-5.6-luna", "GPT-5.6 Luna"),
    ("gpt-6-luna", "GPT-6 Luna"),
    ("gpt-5.6-sol", "GPT-5.6 Sol"),
    ("gpt-6.1-terra", "GPT-6.1 Terra"),
    ("gpt-6.1-sol", "GPT-6.1 Sol"),
    ("gpt-6-astra", "GPT-6 Astra"),
];
/// Modelos de Claude (Anthropic). Opus 5.5 es el predeterminado.
pub const ANTHROPIC_MODELS: &[(&str, &str)] = &[
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
    ("claude-fable-5-2", "Claude Fable 5.2"),
];
pub const CALL_MODELS: &[(&str, &str)] = &[
    ("gemini-3.8-live", "Gemini 3.8 Live · rápido"),
    ("gemini-3.8-live-extended-thinking", "Gemini 3.8 Live · piensa más"),
];
pub const OPENAI_CALL_MODELS: &[(&str, &str)] = &[("gpt-realtime-2.1", "GPT Realtime 2.1")];
pub const DEFAULT_CALL_MODEL: &str = "gemini-3.8-live-extended-thinking";
pub const DEFAULT_OPENAI_CALL_MODEL: &str = "gpt-realtime-2.1";
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-3.5-flash";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-5.6-luna";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-opus-5-5";
/// Tipos de "tu servidor".
pub const SERVER_KINDS: &[(&str, &str)] = &[
    ("openai", "Compatible con OpenAI (LM Studio, vLLM, llama.cpp, LocalAI, OpenRouter…)"),
    ("ollama", "Ollama"),
    ("anthropic", "Compatible con Anthropic (proxy / gateway de Claude)"),
];
/// Proveedores que se pueden activar.
pub const PROVIDERS: &[&str] = &["gemini", "openai", "anthropic", "servidor", "local", "ninguna"];

pub const SPEECH_GEMINI: &[(&str, &str, &str)] = &[
    ("Kore", "mujer", "Firme"), ("Sulafat", "mujer", "Cálida"), ("Zephyr", "mujer", "Brillante"),
    ("Erinome", "mujer", "Clara"), ("Leda", "mujer", "Juvenil"), ("Despina", "mujer", "Suave"),
    ("Vindemiatrix", "mujer", "Gentil"), ("Gacrux", "mujer", "Madura"), ("Callirrhoe", "mujer", "Relajada"),
    ("Autonoe", "mujer", "Brillante"), ("Laomedeia", "mujer", "Alegre"), ("Pulcherrima", "mujer", "Directa"),
    ("Achernar", "mujer", "Suave"), ("Aoede", "mujer", "Ligera"), ("Orus", "hombre", "Firme"),
    ("Charon", "hombre", "Informativa"), ("Puck", "hombre", "Alegre"), ("Achird", "hombre", "Amigable"),
    ("Iapetus", "hombre", "Clara"), ("Algieba", "hombre", "Suave"), ("Schedar", "hombre", "Pareja"),
    ("Umbriel", "hombre", "Relajada"), ("Sadaltager", "hombre", "Sabia"), ("Rasalgethi", "hombre", "Informativa"),
    ("Alnilam", "hombre", "Firme"), ("Sadachbia", "hombre", "Viva"), ("Zubenelgenubi", "hombre", "Casual"),
    ("Enceladus", "hombre", "Susurrada"), ("Fenrir", "hombre", "Animada"), ("Algenib", "hombre", "Grave"),
];
pub const SPEECH_OPENAI: &[(&str, &str, &str)] = &[
    ("marin", "mujer", "Natural"), ("coral", "mujer", "Cálida"), ("nova", "mujer", "Alegre"),
    ("sage", "mujer", "Serena"), ("shimmer", "mujer", "Clara"), ("alloy", "ambos", "Neutra"),
    ("cedar", "hombre", "Natural"), ("echo", "hombre", "Clara"), ("onyx", "hombre", "Grave"),
    ("ash", "hombre", "Cercana"), ("fable", "hombre", "Narradora"), ("ballad", "hombre", "Suave"),
    ("verse", "hombre", "Expresiva"),
];

fn s(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}
fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}
pub fn flag(value: Option<&Value>, default: &str) -> String {
    let raw = s(value);
    let raw = if raw.trim().is_empty() { default.to_string() } else { raw };
    if matches!(raw.trim().to_lowercase().as_str(), "no" | "false" | "0") { "no".into() } else { "si".into() }
}
pub fn truthy(value: Option<&Value>) -> bool {
    matches!(s(value).trim().to_lowercase().as_str(), "si" | "true" | "1")
}
fn choice(value: &str, allowed: &[&str], default: &str) -> String {
    let t = value.trim();
    if allowed.contains(&t) { t.to_string() } else { default.to_string() }
}
fn ids(list: &'static [(&'static str, &'static str)]) -> Vec<&'static str> {
    list.iter().map(|(id, _)| *id).collect()
}

// ---------------------------------------------------------------- identidad

pub fn raw_identity() -> Map<String, Value> {
    match paths::read_json(&paths::identity_path()) {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

pub fn clean_wake_threshold(value: Option<&Value>) -> String {
    let n = s(value).replace(',', ".").trim().parse::<f64>().unwrap_or(WAKE_MIN_CONF);
    let n = ((n * 20.0).round() / 20.0).clamp(0.0, 0.90);
    format!("{n:.2}")
}

pub fn mascot_name(id: &str) -> &'static str {
    MASCOTS.iter().find(|(m, _)| *m == id).map(|(_, n)| *n).unwrap_or("Dino")
}

pub fn clean_mascot(raw: &str) -> Result<String, ApiError> {
    let mut m = raw.trim().to_lowercase();
    if m == "nova" {
        m = "atlas".into();
    }
    if MASCOTS.iter().any(|(id, _)| *id == m) { Ok(m) } else { Err(ApiError::bad("Esa mascota no existe.")) }
}

/// Identidad normalizada (mismas claves que la versión Python).
pub fn read_identity() -> Map<String, Value> {
    let st = raw_identity();
    let g = |k: &str| st.get(k);
    let mut mascota = s(g("mascota")).to_lowercase();
    if mascota.is_empty() { mascota = DEFAULT_MASCOT.into(); }
    if mascota == "nova" { mascota = "atlas".into(); }
    if !MASCOTS.iter().any(|(id, _)| *id == mascota) { mascota = DEFAULT_MASCOT.into(); }
    let mut sens = s(g("sensibilidad"));
    if !SENSITIVITIES.contains(&sens.as_str()) { sens = "media".into(); }
    let mut idioma = s(g("idioma")).to_lowercase();
    if !LANGUAGES.contains(&idioma.as_str()) { idioma = "es".into(); }
    let registro_pc = clip(&{ let a = s(g("registroPcId")); if a.is_empty() { s(g("pcId")) } else { a } }, 128);
    let pc_token = clip(&{ let a = s(g("pcId")); if a.is_empty() { registro_pc.clone() } else { a } }, 128);
    let mut out = Map::new();
    let mut put = |k: &str, v: String| { out.insert(k.into(), Value::String(v)); };
    put("mascota", mascota.clone());
    put("nombre", mascot_name(&mascota).into());
    put("microfono", clip(&s(g("microfono")), 256));
    put("microfonoNombre", clip(&s(g("microfonoNombre")), 120));
    put("camara", clip(&s(g("camara")), 256));
    put("camaraNombre", clip(&s(g("camaraNombre")), 120));
    put("sensibilidad", sens);
    put("idioma", idioma);
    put("mudo", if truthy(g("mudo")) { "si".into() } else { "no".into() });
    put("isla", flag(g("isla"), "si"));
    put("animacionesIsla", flag(g("animacionesIsla"), "si"));
    put("inicio", flag(g("inicio"), "no"));
    put("alertaTareas", flag(g("alertaTareas"), "si"));
    put("configurado", flag(g("configurado"), "no"));
    put("terminos", flag(g("terminos"), "no"));
    put("sinMicrofono", flag(g("sinMicrofono"), "no"));
    put("sinCamara", flag(g("sinCamara"), "no"));
    put("registroNombre", clip(&s(g("registroNombre")), 120));
    put("registroTelefono", clip(&s(g("registroTelefono")), 20));
    put("registroCorreo", clip(&s(g("registroCorreo")), 180));
    put("registroId", clip(&s(g("registroId")), 64));
    put("registroPcId", if registro_pc.is_empty() { pc_token.clone() } else { registro_pc.clone() });
    put("pcId", if pc_token.is_empty() { registro_pc } else { pc_token });
    put("umbralActivacion", clean_wake_threshold(g("umbralActivacion")));
    put("nota", IDENTITY_NOTE.into());
    out
}

/// Aplica cambios a la identidad (claves como en IdentityIn). Valida igual que Python.
pub fn write_identity(updates: &Map<String, Value>) -> Result<Map<String, Value>, ApiError> {
    let mut cur = read_identity();
    let up = |k: &str| updates.get(k).filter(|v| !v.is_null());
    let set = |cur: &mut Map<String, Value>, k: &str, v: String| { cur.insert(k.into(), Value::String(v)); };
    if let Some(v) = up("mascota") {
        let m = clean_mascot(&s(Some(v)))?;
        set(&mut cur, "nombre", mascot_name(&m).into());
        set(&mut cur, "mascota", m);
    }
    for (k, n) in [("microfono", 256), ("microfonoNombre", 120), ("camara", 256), ("camaraNombre", 120),
                   ("registroNombre", 120), ("registroTelefono", 20), ("registroId", 64), ("registroPcId", 128), ("pcId", 128)] {
        if let Some(v) = up(k) { set(&mut cur, k, clip(s(Some(v)).trim(), n)); }
    }
    if let Some(v) = up("registroCorreo") { set(&mut cur, "registroCorreo", clip(&s(Some(v)).trim().to_lowercase(), 180)); }
    if let Some(v) = up("sensibilidad") {
        let t = s(Some(v));
        if !SENSITIVITIES.contains(&t.as_str()) { return Err(ApiError::bad("Esa sensibilidad no existe.")); }
        set(&mut cur, "sensibilidad", t);
    }
    if let Some(v) = up("umbralActivacion") { set(&mut cur, "umbralActivacion", clean_wake_threshold(Some(v))); }
    if let Some(v) = up("idioma") {
        let t = s(Some(v)).trim().to_lowercase();
        if !LANGUAGES.contains(&t.as_str()) { return Err(ApiError::bad("Ese idioma no existe.")); }
        set(&mut cur, "idioma", t);
    }
    if let Some(v) = up("mudo") { set(&mut cur, "mudo", if truthy(Some(v)) { "si".into() } else { "no".into() }); }
    for (k, d) in [("isla", "si"), ("animacionesIsla", "si"), ("inicio", "no"), ("alertaTareas", "si"),
                   ("configurado", "no"), ("terminos", "no"), ("sinMicrofono", "no"), ("sinCamara", "no")] {
        if let Some(v) = up(k) { set(&mut cur, k, flag(Some(v), d)); }
    }
    if up("sinMicrofono").is_some() && s(cur.get("sinMicrofono")) == "si" {
        set(&mut cur, "microfono", String::new());
        set(&mut cur, "microfonoNombre", String::new());
        set(&mut cur, "mudo", "si".into());
    }
    if up("sinCamara").is_some() && s(cur.get("sinCamara")) == "si" {
        set(&mut cur, "camara", String::new());
        set(&mut cur, "camaraNombre", String::new());
    }
    set(&mut cur, "nota", IDENTITY_NOTE.into());
    paths::write_json_atomic(&paths::identity_path(), &Value::Object(cur.clone()))?;
    ensure_user_layout();
    if up("inicio").is_some() {
        crate::events::emit(crate::events::DesktopEvent::Autostart(s(cur.get("inicio")) == "si"));
    }
    if up("isla").is_some() {
        crate::events::emit(crate::events::DesktopEvent::IslandVisible(s(cur.get("isla")) == "si"));
    }
    Ok(cur)
}

pub const MEMORY_NAMES: &[&str] = &["perfil", "preferencias", "hechos"];

pub fn ensure_user_layout() {
    if !paths::user_dir().exists() {
        return;
    }
    let _ = std::fs::create_dir_all(paths::memory_dir());
    let _ = std::fs::create_dir_all(paths::chats_dir());
    for name in MEMORY_NAMES {
        let p = paths::memory_dir().join(format!("{name}.md"));
        if !p.exists() {
            let title = match *name { "perfil" => "Perfil", "preferencias" => "Preferencias", _ => "Hechos" };
            let _ = std::fs::write(p, format!("# {title}\n\nSin notas todavía.\n"));
        }
    }
}

// ---------------------------------------------------------------- claves

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Keys {
    pub gemini: String,
    pub openai: String,
    /// Clave de la API de Anthropic (Claude).
    pub anthropic: String,
    /// gemini | openai | anthropic | servidor | local | ninguna
    pub activa: String,
    pub modelo_gemini: String,
    pub modelo_openai: String,
    pub modelo_anthropic: String,
    pub modelo_llamada: String,
    pub modelo_llamada_openai: String,
    /// Voz local elegida (id del catálogo de `voice`).
    pub voz: String,
    pub genero: String,
    pub voz_gemini: String,
    pub voz_openai: String,
    /// Modelo de oído (STT) local elegido (id del catálogo de `voice::ear`).
    pub oido: String,
    /// "Tu servidor": URL base, p. ej. http://192.168.1.10:11434 o https://mi-gateway/v1
    pub servidor_url: String,
    pub servidor_clave: String,
    pub servidor_modelo: String,
    /// openai | ollama | anthropic
    pub servidor_tipo: String,
    pub servidor_nombre: String,
}

fn fit_voice(provider: &str, voice: &str, genero: &str) -> String {
    let (list, default) = if provider == "openai" {
        (SPEECH_OPENAI, if genero == "hombre" { "cedar" } else { "marin" })
    } else {
        (SPEECH_GEMINI, if genero == "hombre" { "Orus" } else { "Kore" })
    };
    match list.iter().find(|(id, _, _)| *id == voice.trim()) {
        Some((id, g, _)) if *g == genero || *g == "ambos" => id.to_string(),
        _ => default.to_string(),
    }
}

fn normalize(st: &Map<String, Value>, current: Option<&Keys>) -> Keys {
    let g = |k: &str| s(st.get(k));
    let pick = |k: &str, cur: Option<&String>| { let v = g(k); if v.trim().is_empty() { cur.cloned().unwrap_or_default() } else { v } };
    let gemini = clip(g("gemini").trim(), 300);
    let openai = clip(g("openai").trim(), 300);
    let anthropic = clip(g("anthropic").trim(), 300);
    let servidor_url = clip(g("servidorUrl").trim().trim_end_matches('/'), 300);
    let mut activa = g("activa").trim().to_lowercase();
    if !PROVIDERS.contains(&activa.as_str()) {
        activa = if !gemini.is_empty() { "gemini" } else if !openai.is_empty() { "openai" } else if !anthropic.is_empty() { "anthropic" } else if !servidor_url.is_empty() { "servidor" } else { "gemini" }.into();
    }
    let mut genero = pick("genero", current.map(|c| &c.genero)).trim().to_lowercase();
    if genero != "mujer" && genero != "hombre" { genero = "mujer".into(); }
    let mut tipo = pick("servidorTipo", current.map(|c| &c.servidor_tipo)).trim().to_lowercase();
    if !SERVER_KINDS.iter().any(|(k, _)| *k == tipo) { tipo = "openai".into(); }
    Keys {
        gemini,
        openai,
        anthropic,
        activa,
        modelo_gemini: choice(&pick("modeloGemini", current.map(|c| &c.modelo_gemini)), &ids(GEMINI_MODELS), DEFAULT_GEMINI_MODEL),
        modelo_openai: choice(&pick("modeloOpenai", current.map(|c| &c.modelo_openai)), &ids(OPENAI_MODELS), DEFAULT_OPENAI_MODEL),
        modelo_anthropic: choice(&pick("modeloAnthropic", current.map(|c| &c.modelo_anthropic)), &ids(ANTHROPIC_MODELS), DEFAULT_ANTHROPIC_MODEL),
        modelo_llamada: choice(&pick("modeloLlamada", current.map(|c| &c.modelo_llamada)), &ids(CALL_MODELS), DEFAULT_CALL_MODEL),
        modelo_llamada_openai: choice(&pick("modeloLlamadaOpenai", current.map(|c| &c.modelo_llamada_openai)), &ids(OPENAI_CALL_MODELS), DEFAULT_OPENAI_CALL_MODEL),
        voz: {
            let v = clip(pick("voz", current.map(|c| &c.voz)).trim(), 80);
            if crate::voice::voice_known(&v) { v } else { crate::voice::default_voice_id() }
        },
        voz_gemini: fit_voice("gemini", &pick("vozGemini", current.map(|c| &c.voz_gemini)), &genero),
        voz_openai: fit_voice("openai", &pick("vozOpenai", current.map(|c| &c.voz_openai)), &genero),
        genero,
        oido: {
            let v = clip(pick("oido", current.map(|c| &c.oido)).trim(), 80);
            if crate::voice::ear_known(&v) { v } else { crate::voice::default_ear_id() }
        },
        servidor_url,
        servidor_clave: clip(g("servidorClave").trim(), 400),
        servidor_modelo: clip(pick("servidorModelo", current.map(|c| &c.servidor_modelo)).trim(), 160),
        servidor_tipo: tipo,
        servidor_nombre: clip(pick("servidorNombre", current.map(|c| &c.servidor_nombre)).trim(), 60),
    }
}

pub fn read_keys() -> Keys {
    let st = match paths::read_json(&paths::keys_path()) { Value::Object(m) => m, _ => Map::new() };
    normalize(&st, None)
}

/// Guarda claves. Los campos ausentes o vacíos de modelo/voz se conservan; las claves se toman tal cual.
pub fn write_keys(body: &Map<String, Value>) -> std::io::Result<Keys> {
    let current = read_keys();
    let mut data = normalize(body, Some(&current));
    // Si eligió un proveedor sin clave pero tiene otra, cambia a la que sí funciona (como en Python).
    let has = |p: &str, k: &Keys| match p {
        "gemini" => !k.gemini.is_empty(),
        "openai" => !k.openai.is_empty(),
        "anthropic" => !k.anthropic.is_empty(),
        "servidor" => !k.servidor_url.is_empty(),
        _ => true,
    };
    if !has(&data.activa, &data) {
        if let Some(p) = ["gemini", "openai", "anthropic", "servidor"].into_iter().find(|p| has(p, &data)) {
            data.activa = p.into();
        }
    }
    paths::write_json_atomic(&paths::keys_path(), &serde_json::to_value(&data).unwrap_or(json!({})))?;
    Ok(data)
}

pub fn keys_json(k: &Keys) -> Map<String, Value> {
    match serde_json::to_value(k) { Ok(Value::Object(m)) => m, _ => Map::new() }
}

/// Catálogo de opciones para la interfaz (`opciones` en /api/claves).
pub fn catalog() -> Value {
    let pairs = |l: &[(&str, &str)]| l.iter().map(|(id, n)| json!({"id": id, "nombre": n})).collect::<Vec<_>>();
    let speech = |l: &[(&str, &str, &str)]| l.iter().map(|(id, g, t)| json!({"id": id, "genero": g, "tono": t})).collect::<Vec<_>>();
    json!({
        "gemini": pairs(GEMINI_MODELS),
        "openai": pairs(OPENAI_MODELS),
        "anthropic": pairs(ANTHROPIC_MODELS),
        "llamada": pairs(CALL_MODELS),
        "llamadaOpenai": pairs(OPENAI_CALL_MODELS),
        "servidorTipos": pairs(SERVER_KINDS),
        "voces": crate::voice::catalog_for_keys(),
        "vocesGemini": speech(SPEECH_GEMINI),
        "vocesOpenai": speech(SPEECH_OPENAI),
        "oido": crate::voice::ear_catalog_for_keys(),
    })
}

/// Proveedor efectivo y su clave. "" si no hay ninguno usable.
pub fn resolve_provider() -> (String, String) {
    let k = read_keys();
    match k.activa.as_str() {
        "local" => {
            if crate::api::local_llm::chosen_installed() { ("local".into(), String::new()) } else { (String::new(), String::new()) }
        }
        "gemini" if !k.gemini.is_empty() => ("gemini".into(), k.gemini),
        "openai" if !k.openai.is_empty() => ("openai".into(), k.openai),
        "anthropic" if !k.anthropic.is_empty() => ("anthropic".into(), k.anthropic),
        "servidor" if !k.servidor_url.is_empty() => ("servidor".into(), k.servidor_clave),
        _ => (String::new(), String::new()),
    }
}

/// Modelo de chat del proveedor dado.
pub fn chat_model(provider: &str) -> String {
    let k = read_keys();
    match provider {
        "openai" => k.modelo_openai,
        "anthropic" => k.modelo_anthropic,
        "servidor" => k.servidor_modelo,
        "local" => crate::api::local_llm::chosen_id(),
        _ => k.modelo_gemini,
    }
}

pub fn keys_ready() -> bool {
    let k = read_keys();
    if k.activa == "local" && crate::api::local_llm::chosen_installed() {
        return true;
    }
    !(k.gemini.is_empty() && k.openai.is_empty() && k.anthropic.is_empty() && k.servidor_url.is_empty())
}

pub fn setup_needed() -> bool {
    let st = raw_identity();
    if truthy(st.get("configurado")) {
        return false;
    }
    if !paths::user_dir().exists() || !paths::identity_path().exists() || !paths::keys_path().exists() {
        return true;
    }
    if !keys_ready() || !truthy(st.get("terminos")) {
        return true;
    }
    let mic = s(st.get("microfono"));
    !truthy(st.get("sinMicrofono")) && mic.trim().is_empty()
}
