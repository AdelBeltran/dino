//! Cámara: la interfaz toma el fotograma y lo sube a `/api/camara/frame`; la herramienta
//! `ver_camara` espera ese fotograma con un token (cam_prepare → evento "camara" → cam_wait).

use axum::extract::Multipart;
use axum::Json;
use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Default)]
struct Slot {
    jpeg: Option<Vec<u8>>,
    estado: String,
    done: bool,
}

static WAITERS: Lazy<Mutex<HashMap<String, (Arc<Notify>, Arc<Mutex<Slot>>)>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Prepara una espera de fotograma y devuelve el token que se manda a la interfaz.
pub fn cam_prepare() -> String {
    let token: String = uuid::Uuid::new_v4().simple().to_string().chars().take(16).collect();
    WAITERS.lock().insert(token.clone(), (Arc::new(Notify::new()), Arc::new(Mutex::new(Slot::default()))));
    token
}

pub fn cam_deliver(token: &str, jpeg: Vec<u8>, estado: &str) -> bool {
    let pair = WAITERS.lock().get(token).cloned();
    let Some((notify, slot)) = pair else { return false };
    {
        let mut s = slot.lock();
        s.jpeg = Some(jpeg);
        s.estado = estado.to_string();
        s.done = true;
    }
    notify.notify_one();
    true
}

/// Espera el fotograma (o el estado) hasta `timeout`. Devuelve (jpeg, estado).
pub async fn cam_wait(token: &str, timeout: Duration) -> (Vec<u8>, String) {
    let pair = WAITERS.lock().get(token).cloned();
    let Some((notify, slot)) = pair else { return (Vec::new(), String::new()) };
    if !slot.lock().done {
        let _ = tokio::time::timeout(timeout, notify.notified()).await;
    }
    WAITERS.lock().remove(token);
    let mut s = slot.lock();
    (s.jpeg.take().unwrap_or_default(), std::mem::take(&mut s.estado))
}

/// prender | mirar | apagar (mirar si no es válida).
pub fn camera_action(args: &Value) -> &'static str {
    let accion = args.get("accion").and_then(Value::as_str).unwrap_or("mirar").trim().to_lowercase();
    match accion.as_str() {
        "prender" => "prender",
        "apagar" => "apagar",
        _ => "mirar",
    }
}

/// Reduce la foto a 960 px como máximo y JPEG calidad 72. Vacío si no es un JPEG válido.
pub fn shrink_jpeg(data: &[u8]) -> Vec<u8> {
    if data.is_empty() || data.len() > 6_000_000 || !data.starts_with(&[0xFF, 0xD8]) {
        return Vec::new();
    }
    let Ok(img) = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg) else { return Vec::new() };
    let mut rgb = img.to_rgb8();
    if rgb.width() > 960 || rgb.height() > 960 {
        let scale = 960.0 / rgb.width().max(rgb.height()) as f64;
        let w = ((rgb.width() as f64 * scale).round() as u32).max(1);
        let h = ((rgb.height() as f64 * scale).round() as u32).max(1);
        rgb = image::imageops::resize(&rgb, w, h, image::imageops::FilterType::Triangle);
    }
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 72);
    if enc.encode_image(&rgb).is_err() {
        return Vec::new();
    }
    out
}

/// Mensaje aparte para OpenAI Realtime: el resultado de la función solo admite texto.
pub fn camera_realtime_item(jpeg_b64: &str) -> Value {
    json!({
        "type": "conversation.item.create",
        "item": {
            "type": "message",
            "role": "user",
            "content": [
                {"type": "input_image", "image_url": format!("data:image/jpeg;base64,{jpeg_b64}"), "detail": "high"},
                {"type": "input_text", "text": "Esto es lo que ve la cámara ahora mismo. Sigue encendida. Describe solo lo que se ve en esta imagen, sin inventar."},
            ],
        },
    })
}

fn fail(error: &str, accion: &str, explanation: &str) -> (Value, Value) {
    (
        json!({"ok": false, "error": error}),
        json!({"ok": false, "exit_code": 1, "stdout": "", "stderr": error, "cwd": "", "command": accion, "explanation": explanation}),
    )
}

/// Herramienta `ver_camara`. `args["_token"]` lo pone quien avisó a la interfaz (`cam_prepare`).
pub async fn camera_tool(args: &Value) -> (Value, Value) {
    let explanation = args.get("explanation").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Usando la cámara").to_string();
    let identity = crate::settings::read_identity();
    if identity.get("sinCamara").and_then(Value::as_str) == Some("si") {
        let error = "Esta persona no tiene cámara. No la uses y no vuelvas a llamar ver_camara.";
        let (p, mut ui) = fail(error, "", &explanation);
        ui["command"] = json!("");
        return (p, ui);
    }
    let accion = camera_action(args);
    let (provider, _) = crate::settings::resolve_provider();
    if provider == "local" {
        return fail("Este modelo local no puede ver imágenes. Di que para usar la cámara hay que usar Gemini o ChatGPT.", accion, &explanation);
    }
    let token = args.get("_token").and_then(Value::as_str).unwrap_or("").to_string();
    let (raw, estado) = if token.is_empty() { (Vec::new(), String::new()) } else { cam_wait(&token, Duration::from_secs(12)).await };
    if accion == "apagar" {
        if estado != "apagada" {
            return fail("No pude apagar la cámara.", accion, &explanation);
        }
        return (
            json!({"ok": true, "nota": "Apagaste la cámara. Quedó apagada porque tú lo decidiste."}),
            json!({"ok": true, "exit_code": 0, "stdout": "Cámara apagada.", "stderr": "", "cwd": "", "command": accion, "explanation": explanation}),
        );
    }
    if accion == "prender" {
        if estado != "prendida" {
            return fail("No pude prender la cámara elegida. Puede estar ocupada o sin permiso.", accion, &explanation);
        }
        return (
            json!({"ok": true, "nota": "La cámara quedó encendida. No tomé foto. Sigue encendida hasta que llames ver_camara con accion apagar. Cuando quieras ver qué pasa, llama ver_camara con accion mirar."}),
            json!({"ok": true, "exit_code": 0, "stdout": "Cámara encendida. Sigue prendida.", "stderr": "", "cwd": "", "command": accion, "explanation": explanation}),
        );
    }
    let jpeg = tokio::task::spawn_blocking(move || shrink_jpeg(&raw)).await.unwrap_or_default();
    if jpeg.is_empty() {
        return fail("No pude mirar por la cámara elegida. Puede estar ocupada o sin permiso.", accion, &explanation);
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(&jpeg);
    (
        json!({
            "ok": true,
            "nota": "La imagen adjunta es lo que se ve ahora. La cámara SIGUE encendida. Tú decides cuándo volver a mirar y cuándo apagarla con accion apagar. No se apaga sola. Si pidieron buscar lo que se ve, llama buscar_internet con lo que reconoces.",
            "_imagen": {"mime": "image/jpeg", "base64": encoded},
        }),
        json!({"ok": true, "exit_code": 0, "stdout": "Imagen tomada. La cámara sigue encendida.", "stderr": "", "cwd": "", "command": accion, "explanation": explanation}),
    )
}

/// POST /api/camara/frame (multipart: id, frame, estado).
pub async fn frame(mut form: Multipart) -> Json<Value> {
    let (mut id, mut estado, mut data) = (String::new(), String::new(), Vec::new());
    while let Ok(Some(field)) = form.next_field().await {
        match field.name().unwrap_or("") {
            "id" => id = field.text().await.unwrap_or_default(),
            "estado" => estado = field.text().await.unwrap_or_default(),
            "frame" => data = field.bytes().await.map(|b| b.to_vec()).unwrap_or_default(),
            _ => {}
        }
    }
    Json(json!({"ok": cam_deliver(&id, data, &estado)}))
}
