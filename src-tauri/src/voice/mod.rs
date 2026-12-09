//! Voz: síntesis (TTS) local y en la nube, reproducción con niveles para la boca, y oído (STT)
//! local. Los modelos locales corren con sherpa-onnx (API C cargada en tiempo de ejecución).
//!
//! Rutas: `/api/decir`, `/api/callar`, `/api/hablando`, `/api/local/voz*`, `/api/local/oido*`.

use crate::error::{ApiError, ApiResult};
use crate::settings;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::Query;
use axum::routing::{get, post};
use axum::{Json, Router};
use catalog::Kind;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub mod catalog;
pub mod cloud;
pub mod downloads;
pub mod ear;
pub mod engine;
pub mod sherpa;
pub mod speaker;
pub mod synth;
pub mod system;
pub mod text;
pub mod wav;

pub use speaker::speaker;
pub use synth::Source;

static RUNTIME: once_cell::sync::OnceCell<tokio::runtime::Handle> = once_cell::sync::OnceCell::new();

/// Runtime de tokio para lanzar tareas desde hilos que no son de tokio.
pub fn runtime() -> Option<tokio::runtime::Handle> {
    RUNTIME.get().cloned()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/decir", post(decir))
        .route("/api/callar", post(callar))
        .route("/api/hablando", get(hablando))
        .route("/api/local/voz", get(get_voice))
        .route("/api/local/voz/descargar", post(download_voice))
        .route("/api/local/voz/cancelar", post(cancel_voice))
        .route("/api/local/voz/borrar", post(delete_voice))
        .route("/api/local/voz/elegir", post(choose_voice))
        .route("/api/local/voz/probar", post(try_voice))
        .route("/api/local/oido", get(get_ear))
        .route("/api/local/oido/descargar", post(download_ear))
        .route("/api/local/oido/cancelar", post(cancel_ear))
        .route("/api/local/oido/borrar", post(delete_ear))
        .route("/api/local/oido/elegir", post(choose_ear))
}

pub fn on_startup(_state: AppState) {
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        let _ = RUNTIME.set(h.clone());
        h.spawn(async {
            // Deja que arranque el resto primero.
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            warm().await;
        });
    }
    let _ = speaker(); // arranca el hilo de salida
}

/// Precarga lo que se va a usar: la voz local elegida (si el proveedor es local) o la del
/// sistema, y el oído local. No llama a la nube.
pub async fn warm() {
    let (provider, _) = settings::resolve_provider();
    let lang = synth::ui_lang();
    if synth::chosen_local_ready() && (provider == "local" || provider.is_empty() || provider == "anthropic" || provider == "servidor") {
        let keys = settings::read_keys();
        if let Some(v) = catalog::voice(&keys.voz) {
            let l = lang.clone();
            match tokio::task::spawn_blocking(move || engine::synthesize(v, "Hola.", &l)).await {
                Ok(Ok(_)) => tracing::info!("voz lista"),
                Ok(Err(e)) => tracing::warn!("voz warmup: {e}"),
                Err(e) => tracing::warn!("voz warmup: {e}"),
            }
        }
    } else if provider != "gemini" && provider != "openai" {
        let _ = tokio::task::spawn_blocking(system::warm).await;
    }
    if provider == "local" {
        if let Err(e) = ear::warm(&lang).await {
            tracing::warn!("oído warmup: {e}");
        }
    }
}

// ------------------------------------------------------------------ API pública para otros módulos

pub fn voice_known(id: &str) -> bool {
    catalog::voice(id).is_some()
}
pub fn default_voice_id() -> String {
    catalog::DEFAULT_VOICE.to_string()
}
pub fn ear_known(id: &str) -> bool {
    catalog::ear(id).is_some()
}
pub fn default_ear_id() -> String {
    catalog::DEFAULT_EAR.to_string()
}

fn chosen_voice() -> &'static catalog::Voice {
    catalog::voice(&settings::read_keys().voz).or_else(|| catalog::voice(catalog::DEFAULT_VOICE)).expect("catálogo de voces")
}

/// ¿La voz local elegida está entera en disco (motor incluido)?
pub fn voice_installed() -> bool {
    engine::voice_ready(chosen_voice())
}
/// ¿El oído local elegido está entero en disco (motor incluido)?
pub fn ear_installed() -> bool {
    ear::installed()
}
pub fn voice_downloading() -> bool {
    downloads::downloading(Kind::Voz)
}
pub fn ear_downloading() -> bool {
    downloads::downloading(Kind::Oido)
}

/// Calla todo lo que se esté diciendo.
pub fn stop_speaking() {
    speaker().silence();
}
/// ¿Está hablando (o tiene frases por decir)?
pub fn is_speaking() -> bool {
    speaker().speaking()
}
/// Dice un texto cortando lo anterior (avisos, alarmas).
pub fn announce(text: &str) {
    speaker().speak_long(text, Source::Auto, true);
}
/// Añade un texto al final de lo que se está diciendo.
pub fn speak(text: &str) {
    speaker().speak_long(text, Source::Auto, false);
}
/// Como `speak`, pero sólo con voces de este equipo (voz local o del sistema), sin nube.
/// Lo usa la llamada local.
pub fn speak_local(text: &str) {
    speaker().speak_long(text, Source::Local, false);
}
/// Sintetiza `text` con la voz que toca y devuelve un WAV PCM 16 bits mono.
pub async fn synthesize_wav(text: &str) -> anyhow::Result<Vec<u8>> {
    let clip = synth::synthesize(&text::speech_plain(text), &Source::Auto).await?;
    Ok(wav::encode_wav(&clip))
}

/// Lista para `opciones.voces` en /api/claves.
pub fn catalog_for_keys() -> Value {
    Value::Array(catalog::VOICES.iter().map(voice_row).collect())
}
/// Lista para `opciones.oido` en /api/claves.
pub fn ear_catalog_for_keys() -> Value {
    Value::Array(catalog::EARS.iter().map(ear_row).collect())
}

fn voice_row(v: &catalog::Voice) -> Value {
    json!({
        "id": v.id, "nombre": v.nombre, "idioma": v.idioma, "idiomaNombre": v.idioma_nombre,
        "genero": v.genero, "motor": v.motor, "bytes": v.pkg.bytes(),
        "instalada": engine::voice_ready(v), "recomendada": v.recomendada,
    })
}
fn ear_row(e: &catalog::Ear) -> Value {
    json!({
        "id": e.id, "nombre": e.nombre, "idiomas": e.idiomas, "motor": e.motor,
        "bytes": e.pkg.bytes(), "instalado": engine::ear_ready(e), "recomendado": e.recomendado,
    })
}

// ------------------------------------------------------------------ habla

fn body_json(body: &Bytes) -> Map<String, Value> {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    }
}
fn body_int(m: &Map<String, Value>, k: &str) -> i64 {
    match m.get(k) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}
fn body_str(m: &Map<String, Value>, k: &str) -> String {
    m.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
}

async fn decir(body: Bytes) -> Json<Value> {
    let b = body_json(&body);
    let texto: String = body_str(&b, "texto").chars().take(220).collect();
    speaker().say(&texto, body_int(&b, "orden"), body_int(&b, "epoca"), Source::Auto);
    Json(json!({"ok": true}))
}

async fn callar(body: Bytes) -> Json<Value> {
    let b = body_json(&body);
    speaker().stop(body_int(&b, "epoca"));
    Json(json!({"ok": true}))
}

async fn hablando(Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let clip = q.get("clip").and_then(|c| c.trim().parse::<u64>().ok()).unwrap_or(0);
    Json(speaker().mouth(clip))
}

// ------------------------------------------------------------------ estado de descargas

fn percent(got: u64, total: u64) -> u64 {
    if total == 0 { 0 } else { (got * 100 / total).min(99) }
}

/// Campos comunes de estado (mismos nombres que en Python) para el paquete `target`.
fn status_fields(kind: Kind, target_id: &str, pkg: &catalog::Package, installed: bool) -> Map<String, Value> {
    let job = downloads::snapshot(kind);
    let mine = job.id == target_id;
    let mut estado = if mine { job.estado.clone() } else { "idle".into() };
    if installed && estado != "descargando" {
        estado = "listo".into();
    } else if !installed && estado == "listo" {
        estado = "idle".into();
    }
    let total = if installed { pkg.bytes() } else { downloads::needed_bytes(kind, pkg).max(1) };
    let got = match estado.as_str() {
        "listo" => total,
        "descargando" => job.received().max(job.done_before).min(total),
        _ => downloads::on_disk(kind, pkg).min(total),
    };
    let mut m = Map::new();
    m.insert("estado".into(), json!(estado));
    m.insert("instalado".into(), json!(installed));
    m.insert("bytes".into(), json!(total));
    m.insert("recibidos".into(), json!(got));
    m.insert("porcentaje".into(), json!(if estado == "listo" { 100 } else { percent(got, total) }));
    m.insert("orden".into(), json!(if mine && estado == "descargando" { job.orden.clone() } else { String::new() }));
    m.insert("detalle".into(), json!(if mine && estado == "error" { job.detalle.clone() } else { String::new() }));
    m
}

/// Estado por elemento del catálogo mientras se descarga su paquete.
fn row_progress(kind: Kind, pkg_key: &str, installed: bool, job: &downloads::Job, job_pkg: Option<&str>) -> (String, u64) {
    if installed {
        return ("listo".into(), 100);
    }
    if job.estado == "descargando" && job_pkg == Some(pkg_key) {
        return ("descargando".into(), percent(job.received(), job.total.max(1)));
    }
    let _ = kind;
    ("idle".into(), 0)
}

pub fn voice_status() -> Value {
    let chosen = chosen_voice();
    let job = downloads::snapshot(Kind::Voz);
    let job_voice = if job.estado == "descargando" { catalog::voice(&job.id) } else { None };
    let target = job_voice.unwrap_or(chosen);
    let installed = engine::voice_ready(target);
    let mut m = status_fields(Kind::Voz, &target.id, &target.pkg, installed);
    m.insert("nombre".into(), json!(target.nombre));
    m.insert("id".into(), json!(target.id));
    m.insert("elegida".into(), json!(chosen.id));
    m.insert("motor".into(), json!(if engine::voice_loaded_id().is_some() { "listo" } else { "apagado" }));
    let job_pkg = job_voice.map(|v| v.pkg.key.as_str());
    let rows: Vec<Value> = catalog::VOICES
        .iter()
        .map(|v| {
            let mut row = voice_row(v);
            let inst = row["instalada"].as_bool().unwrap_or(false);
            let (estado, pct) = row_progress(Kind::Voz, &v.pkg.key, inst, &job, job_pkg);
            row["estado"] = json!(estado);
            row["porcentaje"] = json!(pct);
            row["elegida"] = json!(v.id == chosen.id);
            row
        })
        .collect();
    m.insert("catalogo".into(), Value::Array(rows));
    Value::Object(m)
}

pub fn ear_status() -> Value {
    let chosen = ear::chosen();
    let job = downloads::snapshot(Kind::Oido);
    let job_ear = if job.estado == "descargando" { catalog::ear(&job.id) } else { None };
    let target = job_ear.unwrap_or(chosen);
    let installed = engine::ear_ready(target);
    let mut m = status_fields(Kind::Oido, &target.id, &target.pkg, installed);
    m.insert("nombre".into(), json!(target.nombre));
    m.insert("id".into(), json!(target.id));
    m.insert("elegido".into(), json!(chosen.id));
    m.insert("motor".into(), json!(engine::ear_state()));
    let job_pkg = job_ear.map(|e| e.pkg.key.as_str());
    let rows: Vec<Value> = catalog::EARS
        .iter()
        .map(|e| {
            let mut row = ear_row(e);
            let inst = row["instalado"].as_bool().unwrap_or(false);
            let (estado, pct) = row_progress(Kind::Oido, &e.pkg.key, inst, &job, job_pkg);
            row["estado"] = json!(estado);
            row["porcentaje"] = json!(pct);
            row["elegido"] = json!(e.id == chosen.id);
            row
        })
        .collect();
    m.insert("catalogo".into(), Value::Array(rows));
    Value::Object(m)
}

// ------------------------------------------------------------------ acciones comunes

/// Guarda una clave (`voz` u `oido`) sin perder el resto.
fn save_key(key: &str, value: &str) -> ApiResult<settings::Keys> {
    let mut all = settings::keys_json(&settings::read_keys());
    all.insert(key.into(), json!(value));
    Ok(settings::write_keys(&all)?)
}

/// Si el proveedor activo es "local", lo apaga (falta una pieza). Devuelve el proveedor activo.
fn local_off_if_needed(was_chosen: bool) -> ApiResult<String> {
    let keys = settings::read_keys();
    if was_chosen && keys.activa == "local" {
        let mut all = settings::keys_json(&keys);
        all.insert("activa".into(), json!("ninguna"));
        return Ok(settings::write_keys(&all)?.activa);
    }
    Ok(keys.activa)
}

fn enough_disk(kind: Kind, pkg: &catalog::Package) -> bool {
    let need = downloads::needed_bytes(kind, pkg);
    crate::download::disk_free(&kind.dir()) >= need.saturating_mul(2) + 300_000_000
}

/// Quita el motor si ya no queda ninguna voz ni oído instalado (y no está cargado).
fn maybe_remove_engine() {
    let any = catalog::VOICES.iter().any(|v| catalog::package_installed(Kind::Voz, &v.pkg))
        || catalog::EARS.iter().any(|e| catalog::package_installed(Kind::Oido, &e.pkg));
    if !any && !engine::api_loaded() && !downloads::downloading(Kind::Voz) && !downloads::downloading(Kind::Oido) {
        let _ = std::fs::remove_dir_all(catalog::engine_dir());
    }
}

fn after_download(kind: Kind, id: &str) {
    let lang = synth::ui_lang();
    let id = id.to_string();
    let Some(h) = runtime() else { return };
    h.spawn(async move {
        let (provider, _) = settings::resolve_provider();
        match kind {
            Kind::Voz => {
                if settings::read_keys().voz == id || catalog::voice(&settings::read_keys().voz).map(|v| v.id == id).unwrap_or(false) {
                    if let Some(v) = catalog::voice(&id) {
                        let l = lang.clone();
                        let _ = tokio::task::spawn_blocking(move || engine::synthesize(v, "Hola.", &l)).await;
                    }
                }
            }
            Kind::Oido => {
                if provider == "local" && ear::chosen().id == id {
                    let _ = ear::warm(&lang).await;
                }
            }
        }
    });
}

// ------------------------------------------------------------------ /api/local/voz

async fn get_voice() -> Json<Value> {
    Json(voice_status())
}

fn voice_target(b: &Map<String, Value>) -> ApiResult<&'static catalog::Voice> {
    let id = body_str(b, "id");
    if id.is_empty() {
        return Ok(chosen_voice());
    }
    catalog::voice(&id).ok_or_else(|| ApiError::bad("Esa voz no existe."))
}

async fn download_voice(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let v = voice_target(&b)?;
    if engine::voice_ready(v) || downloads::downloading(Kind::Voz) {
        return Ok(Json(voice_status()));
    }
    if catalog::engine_package().is_none() {
        return Err(ApiError::bad("no-requisitos"));
    }
    if !enough_disk(Kind::Voz, &v.pkg) {
        return Err(ApiError::bad("no-requisitos"));
    }
    downloads::start(Kind::Voz, v.id.clone(), v.pkg.clone(), after_download);
    Ok(Json(voice_status()))
}

async fn cancel_voice() -> Json<Value> {
    downloads::cancel(Kind::Voz);
    Json(voice_status())
}

async fn delete_voice(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let v = voice_target(&b)?;
    if downloads::downloading(Kind::Voz) {
        return Err(ApiError::bad("modelo-descargando"));
    }
    let chosen = chosen_voice();
    let activa = local_off_if_needed(chosen.pkg.key == v.pkg.key)?;
    if let Some(loaded) = engine::voice_loaded_id() {
        if catalog::voice(&loaded).map(|l| l.pkg.key == v.pkg.key).unwrap_or(false) {
            engine::drop_voice();
        }
    }
    let dir = catalog::package_dir(Kind::Voz, &v.pkg);
    let _ = std::fs::remove_file(dir.join(catalog::MARKER));
    let _ = std::fs::remove_dir_all(&dir);
    downloads::remove_partial(Kind::Voz, &v.pkg);
    {
        let mut j = downloads::job(Kind::Voz).lock();
        if j.id == v.id {
            j.estado = "idle".into();
            j.done_before = 0;
            j.orden.clear();
        }
    }
    maybe_remove_engine();
    let mut out = voice_status();
    out["activa"] = json!(activa);
    Ok(Json(out))
}

async fn choose_voice(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let id = body_str(&b, "id");
    let v = catalog::voice(&id).ok_or_else(|| ApiError::bad("Esa voz no existe."))?;
    save_key("voz", &v.id)?;
    if engine::voice_loaded_id().map(|l| l != v.id).unwrap_or(false) {
        engine::drop_voice();
    }
    Ok(Json(voice_status()))
}

fn sample_text(idioma: &str) -> &'static str {
    match idioma.split('-').next().unwrap_or("") {
        "en" => "Hi! This is how I sound. I can read your messages and answer you out loud.",
        "hi" => "नमस्ते! मेरी आवाज़ ऐसी है। मैं आपके संदेश पढ़कर जवाब दे सकती हूँ।",
        "pt" => "Olá! É assim que eu soo. Posso ler suas mensagens e responder em voz alta.",
        "fr" => "Bonjour ! Voici ma voix. Je peux lire vos messages et vous répondre à voix haute.",
        "de" => "Hallo! So klinge ich. Ich kann deine Nachrichten vorlesen und laut antworten.",
        "it" => "Ciao! Questa è la mia voce. Posso leggere i tuoi messaggi e risponderti ad alta voce.",
        "ca" => "Hola! Així sona la meva veu. Puc llegir els teus missatges i respondre't en veu alta.",
        "ru" => "Привет! Вот так звучит мой голос. Я могу читать твои сообщения вслух.",
        _ => "¡Hola! Así suena mi voz. Puedo leer tus mensajes y responderte en voz alta.",
    }
}

/// Prueba una voz: la sintetiza aquí y la reproduce en el equipo. Responde `{ok, ms}` con la
/// duración del audio en milisegundos.
async fn try_voice(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let v = voice_target(&b)?;
    if !engine::voice_ready(v) {
        return Err(ApiError::bad("voz-no-descargada"));
    }
    let mut texto = text::speech_plain(&body_str(&b, "texto"));
    if texto.is_empty() {
        texto = sample_text(&v.idioma).to_string();
    }
    let texto: String = texto.chars().take(600).collect();
    let lang = synth::ui_lang();
    let parts = text::split_sentences(&texto, 180);
    let mut clips = Vec::new();
    for part in parts {
        let l = lang.clone();
        let clip = tokio::task::spawn_blocking(move || engine::synthesize(v, &part, &l))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(|e| ApiError::internal(format!("No pude leer con esa voz: {e}")))?;
        clips.push(clip);
    }
    let rate = clips.first().map(|c| c.rate).unwrap_or(22050);
    let gap = vec![0i16; (rate as f64 * 0.12) as usize];
    let mut pcm = Vec::new();
    for (i, c) in clips.into_iter().enumerate() {
        if i > 0 {
            pcm.extend_from_slice(&gap);
        }
        pcm.extend(c.pcm);
    }
    let clip = wav::Clip { rate, pcm };
    let ms = (clip.seconds() * 1000.0).round() as u64;
    speaker().play_now(clip);
    Ok(Json(json!({"ok": true, "ms": ms, "id": v.id})))
}

// ------------------------------------------------------------------ /api/local/oido

async fn get_ear() -> Json<Value> {
    Json(ear_status())
}

fn ear_target(b: &Map<String, Value>) -> ApiResult<&'static catalog::Ear> {
    let id = body_str(b, "id");
    if id.is_empty() {
        return Ok(ear::chosen());
    }
    catalog::ear(&id).ok_or_else(|| ApiError::bad("Ese modelo de oído no existe."))
}

async fn download_ear(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let e = ear_target(&b)?;
    if engine::ear_ready(e) || downloads::downloading(Kind::Oido) {
        return Ok(Json(ear_status()));
    }
    if catalog::engine_package().is_none() || !enough_disk(Kind::Oido, &e.pkg) {
        return Err(ApiError::bad("no-requisitos"));
    }
    downloads::start(Kind::Oido, e.id.clone(), e.pkg.clone(), after_download);
    Ok(Json(ear_status()))
}

async fn cancel_ear() -> Json<Value> {
    downloads::cancel(Kind::Oido);
    Json(ear_status())
}

async fn delete_ear(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let e = ear_target(&b)?;
    if downloads::downloading(Kind::Oido) {
        return Err(ApiError::bad("modelo-descargando"));
    }
    let chosen = ear::chosen();
    let activa = local_off_if_needed(chosen.pkg.key == e.pkg.key)?;
    engine::drop_ear();
    let dir = catalog::package_dir(Kind::Oido, &e.pkg);
    let _ = std::fs::remove_file(dir.join(catalog::MARKER));
    let _ = std::fs::remove_dir_all(&dir);
    downloads::remove_partial(Kind::Oido, &e.pkg);
    {
        let mut j = downloads::job(Kind::Oido).lock();
        if j.id == e.id {
            j.estado = "idle".into();
            j.done_before = 0;
            j.orden.clear();
        }
    }
    maybe_remove_engine();
    let mut out = ear_status();
    out["activa"] = json!(activa);
    Ok(Json(out))
}

async fn choose_ear(body: Bytes) -> ApiResult<Json<Value>> {
    let b = body_json(&body);
    let id = body_str(&b, "id");
    let e = catalog::ear(&id).ok_or_else(|| ApiError::bad("Ese modelo de oído no existe."))?;
    save_key("oido", &e.id)?;
    engine::drop_ear();
    if settings::read_keys().activa == "local" && engine::ear_ready(e) {
        let lang = synth::ui_lang();
        if let Some(h) = runtime() {
            h.spawn(async move {
                let _ = ear::warm(&lang).await;
            });
        }
    }
    Ok(Json(ear_status()))
}
