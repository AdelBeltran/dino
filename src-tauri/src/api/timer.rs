//! Temporizador (cuenta regresiva) o cronómetro. Sólo uno a la vez; se guarda en `user/temporizador.json`.
//! Port de `backend/temporizador.py` + `/api/temporizador` + `_timer_done` + `gestionar_temporizador`.

use super::notes::{as_f64, blocking, body_map, opt_truthy, pretty, py_str, write_atomic};
use crate::error::{ApiError, ApiResult};
use crate::paths;
use crate::state::AppState;
use axum::body::Bytes;
use axum::routing::get;
use axum::{Json, Router};
use once_cell::sync::Lazy;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_SECONDS: i64 = 24 * 3600;

static LOCK: Lazy<parking_lot::ReentrantMutex<()>> = Lazy::new(|| parking_lot::ReentrantMutex::new(()));
static STARTED: AtomicBool = AtomicBool::new(false);

fn timer_path() -> PathBuf {
    paths::user_dir().join("temporizador.json")
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn read() -> Map<String, Value> {
    match std::fs::read_to_string(timer_path()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    }
}

fn write(data: &Map<String, Value>) {
    let path = timer_path();
    if let Err(e) = write_atomic(&path, &path.with_file_name("temporizador.tmp"), &pretty(&Value::Object(data.clone()))) {
        tracing::warn!("temporizador: no pude guardar: {e}");
    }
}

fn num(data: &Map<String, Value>, k: &str) -> f64 {
    as_f64(data.get(k)).unwrap_or(0.0)
}

fn elapsed(data: &Map<String, Value>, now: f64) -> f64 {
    let mut total = num(data, "acumulado");
    if opt_truthy(data.get("activo")) && !opt_truthy(data.get("pausado")) && opt_truthy(data.get("inicio")) {
        total += (now - num(data, "inicio")).max(0.0);
    }
    total
}

/// Estado visible (`None` si no hay nada activo).
pub fn view(data: &Map<String, Value>) -> Option<Value> {
    if !opt_truthy(data.get("activo")) {
        return None;
    }
    let now = now_secs();
    let el = elapsed(data, now);
    let paused = opt_truthy(data.get("pausado"));
    let mut out = json!({
        "tipo": data.get("tipo").cloned().unwrap_or(Value::Null),
        "titulo": py_str(data.get("titulo")),
        "nota": py_str(data.get("nota")),
        "pausado": paused,
        "transcurrido": round1(el),
        "creado": data.get("creado").cloned().unwrap_or(Value::Null),
        "ahora": now,
    });
    if data.get("tipo").and_then(|v| v.as_str()) == Some("temporizador") {
        let duration = num(data, "duracion");
        let rest = round1((duration - el).max(0.0));
        out["duracion"] = json!(duration);
        out["restante"] = json!(rest);
        if !paused {
            out["termina"] = json!(now + rest);
        }
    }
    Some(out)
}

pub fn current() -> Option<Value> {
    let _g = LOCK.lock();
    view(&read())
}

pub fn fmt(seconds: f64) -> String {
    let seconds = seconds.round() as i64;
    let (hours, rest) = (seconds.div_euclid(3600), seconds.rem_euclid(3600));
    let (minutes, secs) = (rest / 60, rest % 60);
    if hours != 0 {
        format!("{hours} h {minutes:02} min {secs:02} s")
    } else if minutes != 0 {
        format!("{minutes} min {secs:02} s")
    } else {
        format!("{secs} s")
    }
}

pub fn start(tipo: &str, segundos: f64, titulo: &str, nota: &str) -> Result<Value, String> {
    let tipo = if tipo.to_lowercase().starts_with("cron") { "cronometro" } else { "temporizador" };
    let _g = LOCK.lock();
    let existing = read();
    if opt_truthy(existing.get("activo")) {
        let kind = if existing.get("tipo").and_then(|v| v.as_str()) == Some("temporizador") { "un temporizador" } else { "un cronómetro" };
        return Err(format!("Ya hay {kind} activo. Detenlo antes de crear otro."));
    }
    let seconds = if segundos.is_finite() { segundos.trunc() as i64 } else { 0 };
    if tipo == "temporizador" && !(1..=MAX_SECONDS).contains(&seconds) {
        return Err("El temporizador necesita una duración entre 1 segundo y 24 horas.".into());
    }
    let data = json!({
        "activo": true,
        "tipo": tipo,
        "titulo": super::notes::clip(titulo.trim(), 120),
        "nota": super::notes::clip(nota.trim(), 2000),
        "duracion": if tipo == "temporizador" { seconds } else { 0 },
        "inicio": now_secs(),
        "acumulado": 0,
        "pausado": false,
        "creado": now_iso(),
    });
    let data = data.as_object().cloned().unwrap_or_default();
    write(&data);
    Ok(view(&data).unwrap_or(json!({})))
}

pub fn pause() -> Result<Value, String> {
    let _g = LOCK.lock();
    let mut data = read();
    if !opt_truthy(data.get("activo")) {
        return Err("No hay nada activo.".into());
    }
    if !opt_truthy(data.get("pausado")) {
        data.insert("acumulado".into(), json!(elapsed(&data, now_secs())));
        data.insert("pausado".into(), json!(true));
        data.insert("inicio".into(), json!(0));
        write(&data);
    }
    Ok(view(&data).unwrap_or(json!({})))
}

pub fn resume() -> Result<Value, String> {
    let _g = LOCK.lock();
    let mut data = read();
    if !opt_truthy(data.get("activo")) {
        return Err("No hay nada activo.".into());
    }
    if opt_truthy(data.get("pausado")) {
        data.insert("pausado".into(), json!(false));
        data.insert("inicio".into(), json!(now_secs()));
        write(&data);
    }
    Ok(view(&data).unwrap_or(json!({})))
}

fn with_stamp(last: Option<&Value>, key: &str) -> Value {
    let mut m = last.and_then(|v| v.as_object().cloned()).unwrap_or_default();
    m.insert(key.into(), json!(now_iso()));
    Value::Object(m)
}

pub fn stop() -> Option<Value> {
    let _g = LOCK.lock();
    let data = read();
    if !opt_truthy(data.get("activo")) {
        return None;
    }
    let last = view(&data);
    let mut out = Map::new();
    out.insert("activo".into(), json!(false));
    out.insert("ultimo".into(), with_stamp(last.as_ref(), "detenido"));
    write(&out);
    last
}

/// Si el temporizador llegó a cero, lo cierra y devuelve su estado final.
pub fn tick() -> Option<Value> {
    let _g = LOCK.lock();
    let data = read();
    if !opt_truthy(data.get("activo"))
        || data.get("tipo").and_then(|v| v.as_str()) != Some("temporizador")
        || opt_truthy(data.get("pausado"))
    {
        return None;
    }
    if elapsed(&data, now_secs()) < num(&data, "duracion") {
        return None;
    }
    let done = view(&data).unwrap_or(json!({}));
    let mut out = Map::new();
    out.insert("activo".into(), json!(false));
    out.insert("ultimo".into(), with_stamp(Some(&done), "terminado"));
    write(&out);
    Some(done)
}

/// `_timer_done`: avisa como una tarea (isla / notificación).
fn timer_done(item: &Value) {
    let title = py_str(item.get("titulo")).trim().to_string();
    let note = py_str(item.get("nota")).trim().to_string();
    let phrase = format!(
        "Terminó el temporizador{}.{}",
        if title.is_empty() { String::new() } else { format!(" de {title}") },
        if note.is_empty() { String::new() } else { format!(" {note}") }
    );
    super::tasks::announce(vec![json!({
        "id": "",
        "titulo": if title.is_empty() { "Temporizador".to_string() } else { title.clone() },
        "nota": if note.is_empty() { "Se acabó el tiempo.".to_string() } else { note },
        "frase": phrase,
        "estado": format!("Temporizador: {}", if title.is_empty() { "listo".to_string() } else { title }),
    })]);
}

/// Reloj del temporizador (cada medio segundo).
pub fn start_clock() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async {
        let mut every = tokio::time::interval(std::time::Duration::from_millis(500));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            match tokio::task::spawn_blocking(tick).await {
                Ok(Some(done)) => timer_done(&done),
                Ok(None) => {}
                Err(e) => tracing::warn!("temporizador: {e}"),
            }
        }
    });
}

pub fn describe(item: Option<&Value>) -> String {
    let Some(item) = item else {
        return "No hay temporizador ni cronómetro activo.".into();
    };
    let title = py_str(item.get("titulo"));
    let name = if title.is_empty() { String::new() } else { format!(" «{title}»") };
    let state = if opt_truthy(item.get("pausado")) { " (en pausa)" } else { "" };
    let n = |k: &str| as_f64(item.get(k)).unwrap_or(0.0);
    if item.get("tipo").and_then(|v| v.as_str()) == Some("temporizador") {
        return format!("Temporizador{name}{state}: faltan {} de {}.", fmt(n("restante")), fmt(n("duracion")));
    }
    format!("Cronómetro{name}{state}: lleva {}.", fmt(n("transcurrido")))
}

fn tool_sync(args: &Value) -> Value {
    let action = {
        let a = py_str(args.get("accion")).trim().to_lowercase();
        if a.is_empty() { "estado".to_string() } else { a }
    };
    let n = |k: &str| as_f64(args.get(k)).unwrap_or(0.0);
    let result: Result<Value, String> = (|| match action.as_str() {
        "estado" => Ok(json!({"ok": true, "texto": describe(current().as_ref())})),
        "iniciar" => {
            let seconds = n("segundos") + n("minutos") * 60.0 + n("horas") * 3600.0;
            let tipo = {
                let t = py_str(args.get("tipo"));
                if t.is_empty() { "temporizador".to_string() } else { t }
            };
            let item = start(&tipo, seconds, &py_str(args.get("titulo")), &py_str(args.get("nota")))?;
            Ok(json!({"ok": true, "texto": format!("Listo. {}", describe(Some(&item)))}))
        }
        "pausar" => Ok(json!({"ok": true, "texto": format!("En pausa. {}", describe(Some(&pause()?)))})),
        "reanudar" => Ok(json!({"ok": true, "texto": format!("Sigue corriendo. {}", describe(Some(&resume()?)))})),
        "detener" => {
            let Some(last) = stop() else {
                return Ok(json!({"ok": true, "texto": "No había nada activo."}));
            };
            if last.get("tipo").and_then(|v| v.as_str()) == Some("cronometro") {
                return Ok(json!({"ok": true, "texto": format!("Detuve el cronómetro en {}.", fmt(as_f64(last.get("transcurrido")).unwrap_or(0.0)))}));
            }
            Ok(json!({"ok": true, "texto": format!("Detuve el temporizador; faltaban {}.", fmt(as_f64(last.get("restante")).unwrap_or(0.0)))}))
        }
        _ => Ok(json!({"ok": false, "texto": "Acción desconocida. Usa estado, iniciar, pausar, reanudar o detener."})),
    })();
    result.unwrap_or_else(|msg| json!({"ok": false, "texto": msg}))
}

/// Herramienta `gestionar_temporizador`.
pub async fn tool(args: &serde_json::Value) -> serde_json::Value {
    let owned = args.clone();
    tokio::task::spawn_blocking(move || tool_sync(&owned))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "texto": format!("Falló gestionar_temporizador: {e}")}))
}

// ---------------------------------------------------------------- rutas

async fn get_temporizador() -> ApiResult<Json<Value>> {
    let actual = blocking(current).await?;
    Ok(Json(json!({ "actual": actual })))
}

async fn post_temporizador(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    let accion = body.get("accion").and_then(|v| v.as_str()).map(str::to_string);
    let Some(accion) = accion else {
        return Err(ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, "Falta la acción."));
    };
    let item = blocking(move || -> Result<Option<Value>, String> {
        match accion.as_str() {
            "iniciar" => {
                let tipo = {
                    let t = py_str(body.get("tipo"));
                    if t.is_empty() { "temporizador".to_string() } else { t }
                };
                start(&tipo, as_f64(body.get("segundos")).unwrap_or(0.0), &py_str(body.get("titulo")), &py_str(body.get("nota"))).map(Some)
            }
            "pausar" => pause().map(Some),
            "reanudar" => resume().map(Some),
            "detener" => {
                stop();
                Ok(None)
            }
            _ => Err("Acción desconocida.".into()),
        }
    })
    .await?
    .map_err(ApiError::bad)?;
    Ok(Json(json!({ "actual": item })))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/api/temporizador", get(get_temporizador).post(post_temporizador))
}

pub fn on_startup(_state: AppState) {
    start_clock();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(fmt(5.4), "5 s");
        assert_eq!(fmt(65.0), "1 min 05 s");
        assert_eq!(fmt(3725.0), "1 h 02 min 05 s");
    }

    #[test]
    fn views() {
        let mut data = json!({"activo": true, "tipo": "temporizador", "duracion": 60, "inicio": 0, "acumulado": 10, "pausado": true})
            .as_object()
            .cloned()
            .unwrap();
        let v = view(&data).unwrap();
        assert_eq!(v["restante"], json!(50.0));
        assert!(v.get("termina").is_none());
        assert_eq!(describe(Some(&v)), "Temporizador (en pausa): faltan 50 s de 1 min 00 s.");
        data.insert("activo".into(), json!(false));
        assert!(view(&data).is_none());
    }
}
