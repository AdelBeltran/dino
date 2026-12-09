//! Tareas con recordatorio, guardadas en `user/tareas.json`.
//!
//! Cada tarea tiene una hora y una forma de repetirse: una vez, todos los días, algunos días de la
//! semana, algunos días del mes o una expresión cron de cinco campos. El reloj se despierta al empezar
//! cada minuto; cuando llega la hora avisa enseguida y, si la tarea lo pide, abre un programa, corre un
//! comando o le pide a la IA que lea lo escrito y lo ejecute. El resultado se anuncia aparte.
//! Port de `backend/tareas.py` + `/api/tareas*` + el reloj + `gestionar_tareas`.

use super::notes::{blocking, body_map, clip, opt_truthy, pretty, py_str, py_str_raw, truthy, write_atomic};
use crate::error::{ApiError, ApiResult};
use crate::events::{self, DesktopEvent};
use crate::paths;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::Path as UrlPath;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime, Timelike};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const REPEATS: &[&str] = &["una", "diario", "semana", "mes", "cron"];
pub const ACTIONS: &[&str] = &["ninguna", "programa", "cmd", "ia"];
pub const WEEKDAYS_ES: &[&str] = &["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
const LATE_LIMIT_MIN: i64 = 12 * 60;

static LOCK: Lazy<parking_lot::ReentrantMutex<()>> = Lazy::new(|| parking_lot::ReentrantMutex::new(()));
static STARTED: AtomicBool = AtomicBool::new(false);

pub type Task = Map<String, Value>;

fn tasks_path() -> PathBuf {
    paths::user_dir().join("tareas.json")
}

fn now_min() -> NaiveDateTime {
    let n = Local::now().naive_local();
    n.with_second(0).and_then(|n| n.with_nanosecond(0)).unwrap_or(n)
}

fn iso_min(d: &NaiveDateTime) -> String {
    d.format("%Y-%m-%dT%H:%M").to_string()
}

fn read() -> Vec<Task> {
    let Some(data) = std::fs::read_to_string(tasks_path()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return Vec::new();
    };
    let items = match &data {
        Value::Object(m) => m.get("tareas").cloned().unwrap_or(Value::Null),
        other => other.clone(),
    };
    items
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_object().cloned()).filter(|m| opt_truthy(m.get("id"))).collect())
        .unwrap_or_default()
}

fn write(items: &[Task]) {
    let path = tasks_path();
    if let Err(e) = write_atomic(&path, &path.with_file_name("tareas.tmp"), &pretty(&json!({ "tareas": items }))) {
        tracing::warn!("tareas: no pude guardar: {e}");
    }
}

fn id_of(t: &Task) -> String {
    py_str(t.get("id"))
}

// ---------------------------------------------------------------- cron

#[derive(Debug, Clone)]
pub struct Cron {
    minutes: BTreeSet<u32>,
    hours: BTreeSet<u32>,
    doms: BTreeSet<u32>,
    months: BTreeSet<u32>,
    dows: BTreeSet<u32>,
    any_dom: bool,
    any_dow: bool,
}

fn int(text: &str) -> Result<i64, String> {
    text.trim().parse::<i64>().map_err(|_| format!("«{text}» no es un número"))
}

fn field(spec: &str, low: i64, high: i64) -> Result<BTreeSet<u32>, String> {
    let mut values = BTreeSet::new();
    for part in spec.split(',') {
        let mut part = part.trim();
        if part.is_empty() {
            return Err("campo vacío".into());
        }
        let mut step = 1;
        if let Some((p, raw_step)) = part.split_once('/') {
            part = p;
            step = int(raw_step)?;
            if step < 1 {
                return Err("paso inválido".into());
            }
        }
        let (start, end) = if part == "*" || part == "?" {
            (low, high)
        } else if let Some((a, b)) = part.split_once('-') {
            (int(a)?, int(b)?)
        } else {
            let s = int(part)?;
            (s, if step > 1 { high } else { s })
        };
        if start < low || end > high || start > end {
            return Err(format!("{part} está fuera de {low}-{high}"));
        }
        let mut v = start;
        while v <= end {
            values.insert(v as u32);
            v += step;
        }
    }
    Ok(values)
}

pub fn parse_cron(expr: &str) -> Result<Cron, String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    if fields.len() != 5 {
        return Err("La expresión cron lleva 5 campos: minuto hora día-del-mes mes día-de-la-semana.".into());
    }
    Ok(Cron {
        minutes: field(fields[0], 0, 59)?,
        hours: field(fields[1], 0, 23)?,
        doms: field(fields[2], 1, 31)?,
        months: field(fields[3], 1, 12)?,
        dows: field(fields[4], 0, 7)?.into_iter().map(|v| if v == 7 { 0 } else { v }).collect(),
        any_dom: fields[2] == "*" || fields[2] == "?",
        any_dow: fields[4] == "*" || fields[4] == "?",
    })
}

fn cron_next(expr: &str, after: NaiveDateTime) -> Result<Option<NaiveDateTime>, String> {
    let c = parse_cron(expr)?;
    let mut day = after.date();
    for _ in 0..4 * 366 {
        let cron_dow = day.weekday().num_days_from_sunday();
        let day_ok = match (c.any_dom, c.any_dow) {
            (true, true) => true,
            (true, false) => c.dows.contains(&cron_dow),
            (false, true) => c.doms.contains(&day.day()),
            (false, false) => c.doms.contains(&day.day()) || c.dows.contains(&cron_dow),
        };
        if c.months.contains(&day.month()) && day_ok {
            for h in &c.hours {
                for m in &c.minutes {
                    if let Some(moment) = day.and_hms_opt(*h, *m, 0) {
                        if moment > after {
                            return Ok(Some(moment));
                        }
                    }
                }
            }
        }
        day = match day.succ_opt() {
            Some(d) => d,
            None => break,
        };
    }
    Ok(None)
}

// ---------------------------------------------------------------- horario

static HOUR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(\d{1,2}):(\d{2})$").unwrap());

fn hour_of(task: &Task) -> (u32, u32) {
    let text = py_str(task.get("hora"));
    match HOUR_RE.captures(text.trim()) {
        Some(c) => (c[1].parse::<u32>().unwrap_or(9).min(23), c[2].parse::<u32>().unwrap_or(0).min(59)),
        None => (9, 0),
    }
}

fn parse_date(text: &str) -> Option<NaiveDate> {
    static DATE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap());
    if !DATE_RE.is_match(text) {
        return None;
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()
}

fn start_of(task: &Task) -> NaiveDate {
    parse_date(&py_str(task.get("fecha"))).unwrap_or_else(|| Local::now().date_naive())
}

/// Lista de enteros "dígito" (como `str(item).isdigit()`) dentro de un rango.
fn int_list(v: Option<&Value>, low: i64, high: i64) -> BTreeSet<i64> {
    let mut out = BTreeSet::new();
    if let Some(Value::Array(items)) = v {
        for item in items {
            let n = match item {
                Value::Number(n) => n.as_u64().map(|u| u as i64),
                Value::String(s) if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) => s.parse::<i64>().ok(),
                _ => None,
            };
            if let Some(n) = n {
                if (low..=high).contains(&n) {
                    out.insert(n);
                }
            }
        }
    }
    out
}

fn active(task: &Task) -> bool {
    task.get("activa").map(truthy).unwrap_or(true)
}

pub fn next_run(task: &Task, after: NaiveDateTime) -> Option<NaiveDateTime> {
    if !active(task) || opt_truthy(task.get("hecha")) {
        return None;
    }
    let repeat = {
        let r = py_str(task.get("repetir"));
        if r.is_empty() { "una".to_string() } else { r }
    };
    if repeat == "cron" {
        let expr = py_str(task.get("cron"));
        let mut found = cron_next(&expr, after).ok()?;
        let start = if opt_truthy(task.get("fecha")) { start_of(task).and_hms_opt(0, 0, 0) } else { None };
        while let (Some(f), Some(s)) = (found, start) {
            if f >= s {
                break;
            }
            found = cron_next(&expr, f).ok()?;
        }
        return found;
    }
    let (hour, minute) = hour_of(task);
    let start = start_of(task);
    if repeat == "una" {
        let moment = start.and_hms_opt(hour, minute, 0)?;
        return if moment > after { Some(moment) } else { None };
    }
    let weekdays = int_list(task.get("dias"), 1, 7);
    let monthdays = int_list(task.get("diasMes"), 1, 31);
    let mut day = start.max(after.date());
    for _ in 0..2 * 366 {
        let ok = match repeat.as_str() {
            "diario" => true,
            "semana" => weekdays.contains(&(day.weekday().number_from_monday() as i64)),
            _ => monthdays.contains(&(day.day() as i64)),
        };
        if ok {
            if let Some(moment) = day.and_hms_opt(hour, minute, 0) {
                if moment > after {
                    return Some(moment);
                }
            }
        }
        day = day.succ_opt()?;
    }
    None
}

fn sorted_nums(v: Option<&Value>) -> Vec<i64> {
    let mut out: Vec<i64> = v
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))).collect())
        .unwrap_or_default();
    out.sort();
    out
}

pub fn describe(task: &Task) -> String {
    let repeat = {
        let r = py_str(task.get("repetir"));
        if r.is_empty() { "una".to_string() } else { r }
    };
    let hour = {
        let h = py_str(task.get("hora"));
        if h.is_empty() { "09:00".to_string() } else { h }
    };
    match repeat.as_str() {
        "una" => format!("el {} a las {hour}", task.get("fecha").map(py_str_raw).unwrap_or_else(|| "None".into())),
        "diario" => format!("todos los días a las {hour}"),
        "semana" => {
            let names: Vec<&str> =
                sorted_nums(task.get("dias")).into_iter().filter(|d| (1..=7).contains(d)).map(|d| WEEKDAYS_ES[(d - 1) as usize]).collect();
            format!("cada {} a las {hour}", if names.is_empty() { "semana".to_string() } else { names.join(", ") })
        }
        "mes" => {
            let days: Vec<String> = sorted_nums(task.get("diasMes")).iter().map(|d| d.to_string()).collect();
            format!("los días {} de cada mes a las {hour}", if days.is_empty() { "?".to_string() } else { days.join(", ") })
        }
        _ => format!("cron «{}»", task.get("cron").map(py_str_raw).unwrap_or_else(|| "None".into())),
    }
}

fn clean(task: &Task, data: &Map<String, Value>) -> Task {
    let mut out = task.clone();
    for key in ["titulo", "nota", "fecha", "hora", "cron"] {
        if let Some(v) = data.get(key) {
            if !v.is_null() {
                out.insert(key.into(), Value::String(py_str_raw(v).trim().to_string()));
            }
        }
    }
    if let Some(r) = data.get("repetir").and_then(|v| v.as_str()) {
        if REPEATS.contains(&r) {
            out.insert("repetir".into(), json!(r));
        }
    }
    if matches!(data.get("dias"), Some(Value::Array(_))) {
        out.insert("dias".into(), json!(int_list(data.get("dias"), 1, 7).into_iter().collect::<Vec<_>>()));
    }
    if matches!(data.get("diasMes"), Some(Value::Array(_))) {
        out.insert("diasMes".into(), json!(int_list(data.get("diasMes"), 1, 31).into_iter().collect::<Vec<_>>()));
    }
    if let Some(Value::Object(action)) = data.get("accion") {
        let kind = {
            let k = py_str(action.get("tipo"));
            if k.is_empty() { "ninguna".to_string() } else { k }
        };
        out.insert(
            "accion".into(),
            json!({
                "tipo": if ACTIONS.contains(&kind.as_str()) { kind } else { "ninguna".into() },
                "valor": py_str(action.get("valor")).trim(),
            }),
        );
    }
    for key in ["activa", "hecha"] {
        if let Some(v) = data.get(key) {
            if !v.is_null() {
                out.insert(key.into(), json!(truthy(v)));
            }
        }
    }
    let title = clip(py_str(out.get("titulo")).trim(), 160);
    out.insert("titulo".into(), json!(title));
    let note = clip(&py_str(out.get("nota")), 4000);
    out.insert("nota".into(), json!(note));
    out.entry("repetir").or_insert(json!("una"));
    out.entry("dias").or_insert(json!([]));
    out.entry("diasMes").or_insert(json!([]));
    out.entry("cron").or_insert(json!(""));
    out.entry("accion").or_insert(json!({"tipo": "ninguna", "valor": ""}));
    out.entry("activa").or_insert(json!(true));
    out.entry("hecha").or_insert(json!(false));
    let hora = py_str(out.get("hora"));
    if HOUR_RE.is_match(&hora) {
        let (h, m) = hour_of(&out);
        out.insert("hora".into(), json!(format!("{h:02}:{m:02}")));
    } else {
        out.insert("hora".into(), json!("09:00"));
    }
    if parse_date(&py_str(out.get("fecha"))).is_none() {
        out.insert("fecha".into(), json!(Local::now().date_naive().format("%Y-%m-%d").to_string()));
    }
    out
}

fn problem(task: &Task) -> String {
    if !opt_truthy(task.get("titulo")) {
        return "Falta el título de la tarea.".into();
    }
    let repeat = py_str(task.get("repetir"));
    if repeat == "semana" && !opt_truthy(task.get("dias")) {
        return "Elige al menos un día de la semana.".into();
    }
    if repeat == "mes" && !opt_truthy(task.get("diasMes")) {
        return "Elige al menos un día del mes.".into();
    }
    if repeat == "cron" {
        if let Err(e) = parse_cron(&py_str(task.get("cron"))) {
            return format!("La expresión cron no sirve: {e}");
        }
    }
    let action = task.get("accion").cloned().unwrap_or(json!({}));
    let kind = py_str(action.get("tipo"));
    if (kind == "programa" || kind == "cmd") && !opt_truthy(action.get("valor")) {
        return "La acción está vacía. Escribe el programa o el comando.".into();
    }
    if kind == "ia" && !(opt_truthy(action.get("valor")) || opt_truthy(task.get("nota")) || opt_truthy(task.get("titulo"))) {
        return "Escribe qué debe leer y ejecutar la IA.".into();
    }
    String::new()
}

fn stamp(mut task: Task) -> Task {
    let next = next_run(&task, now_min());
    task.insert("proxima".into(), json!(next.map(|n| iso_min(&n)).unwrap_or_default()));
    let when = describe(&task);
    task.insert("cuando".into(), json!(when));
    task
}

// ---------------------------------------------------------------- API

#[derive(Debug)]
pub enum TaskError {
    Invalid(String),
    Missing,
}

pub fn list_tasks() -> Vec<Task> {
    let mut items: Vec<Task> = {
        let _g = LOCK.lock();
        read().into_iter().map(stamp).collect()
    };
    items.sort_by_cached_key(|t| {
        let next = py_str(t.get("proxima"));
        (opt_truthy(t.get("hecha")), if next.is_empty() { "9999".to_string() } else { next }, py_str(t.get("creada")))
    });
    items
}

pub fn create(data: &Map<String, Value>) -> Result<Task, TaskError> {
    let _g = LOCK.lock();
    let mut base = Map::new();
    base.insert("id".into(), json!(uuid::Uuid::new_v4().simple().to_string()[..12].to_string()));
    base.insert("creada".into(), json!(Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()));
    base.insert("desde".into(), json!(iso_min(&now_min())));
    let task = clean(&base, data);
    let p = problem(&task);
    if !p.is_empty() {
        return Err(TaskError::Invalid(p));
    }
    let task = stamp(task);
    let mut items = read();
    items.push(task.clone());
    write(&items);
    Ok(task)
}

pub fn update(task_id: &str, data: &Map<String, Value>) -> Result<Task, TaskError> {
    let _g = LOCK.lock();
    let mut items = read();
    let Some(index) = items.iter().position(|t| id_of(t) == task_id) else {
        return Err(TaskError::Missing);
    };
    let mut task = clean(&items[index], data);
    let p = problem(&task);
    if !p.is_empty() {
        return Err(TaskError::Invalid(p));
    }
    if ["fecha", "hora", "repetir", "dias", "diasMes", "cron", "activa", "hecha"].iter().any(|k| data.contains_key(*k)) {
        task.insert("desde".into(), json!(iso_min(&now_min())));
    }
    let task = stamp(task);
    items[index] = task.clone();
    write(&items);
    Ok(task)
}

pub fn delete(task_id: &str) -> bool {
    let _g = LOCK.lock();
    let items = read();
    let before = items.len();
    let kept: Vec<Task> = items.into_iter().filter(|t| id_of(t) != task_id).collect();
    if kept.len() == before {
        return false;
    }
    write(&kept);
    true
}

pub fn find(text: &str) -> Option<Task> {
    let needle = text.trim().trim_matches(|c| c == '[' || c == ']').trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    let items = read();
    if let Some(t) = items.iter().find(|t| id_of(t) == needle) {
        return Some(t.clone());
    }
    let exact: Vec<&Task> = items.iter().filter(|t| py_str(t.get("titulo")).trim().to_lowercase() == needle).collect();
    if exact.len() == 1 {
        return Some(exact[0].clone());
    }
    let matches: Vec<&Task> = items.iter().filter(|t| py_str(t.get("titulo")).to_lowercase().contains(&needle)).collect();
    if matches.len() == 1 { Some(matches[0].clone()) } else { None }
}

// ---------------------------------------------------------------- acciones

/// Lo que la IA tiene que leer: el texto de la acción y, si falta, el título y la nota.
pub fn ai_order(task: &Task) -> String {
    let action = task.get("accion").cloned().unwrap_or(json!({}));
    let mut lines = Vec::new();
    let title = py_str(task.get("titulo")).trim().to_string();
    let note = py_str(task.get("nota")).trim().to_string();
    let order = py_str(action.get("valor")).trim().to_string();
    if !title.is_empty() {
        lines.push(format!("Título: {title}"));
    }
    if !note.is_empty() {
        lines.push(format!("Nota: {note}"));
    }
    if !order.is_empty() {
        lines.push(format!("Instrucción: {order}"));
    }
    lines.join("\n")
}

const TASK_RUN_NOTE: &str = "\n\nAhora no conversas: ejecutas una tarea ya programada. \
No digas primero lo que vas a hacer y después lo que hiciste. \
No uses HTML. La única respuesta final es una sola frase de resumen, dicha una vez.";

/// Divide en frases como `re.split(r"(?<=[.!?])\s+", ...)`.
fn sentences(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() && matches!(prev, Some('.') | Some('!') | Some('?')) {
            while chars.peek().map(|n| n.is_whitespace()).unwrap_or(false) {
                chars.next();
            }
            parts.push(std::mem::take(&mut cur));
            prev = None;
            continue;
        }
        cur.push(c);
        prev = Some(c);
    }
    parts.push(cur);
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// Quita etiquetas y frases repetidas (`_plain_reply`).
pub fn plain_reply(text: &str) -> String {
    static TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
    let cleaned = TAG.replace_all(text, " ");
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut spoken = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for part in sentences(&joined) {
        let key: String = part.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        if !key.is_empty() && seen.iter().any(|p| p.contains(&key) || key.contains(p.as_str())) {
            continue;
        }
        if !key.is_empty() {
            seen.push(key);
        }
        spoken.push(part);
    }
    spoken.join(" ")
}

/// Ejecuta con la IA el texto de una tarea programada.
pub async fn run_scheduled_ai(order: &str) -> String {
    let (provider, _key) = tokio::task::spawn_blocking(crate::settings::resolve_provider).await.unwrap_or_default();
    if provider.is_empty() {
        return "No hay una inteligencia activa. Elige una en Ajustes.".into();
    }
    let prompt = format!(
        "Llegó la hora de una tarea programada. Ejecútala ahora con tus herramientas. \
No preguntes. No crees otra tarea para esto. No llames ir_a_isla salvo que el texto pida ir a la isla. \
No narres el proceso. Al terminar escribe una sola frase con el resumen, sin repetirla y sin HTML.\n\n{order}"
    );
    // Igual que Python: el prompt del chat (sin HTML) + la nota de tarea, con las herramientas del chat.
    let system = format!("{}

{}{TASK_RUN_NOTE}", crate::api::chat::system_prompt(true, false), header());
    match crate::providers::run_with_tools(system, &prompt, "tarea-ia", 6).await {
        Ok(reply) => {
            let text = clip(&plain_reply(&reply), 800);
            if text.is_empty() { "La IA terminó sin decir qué hizo.".into() } else { text }
        }
        Err(e) => clip(&format!("No pude ejecutarla con la IA: {e}"), 400),
    }
}

#[cfg(windows)]
fn no_window(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(0x0800_0000);
}
#[cfg(not(windows))]
fn no_window(_cmd: &mut tokio::process::Command) {}

fn open_program(value: &str) -> std::io::Result<()> {
    let target = value.trim_matches('"');
    #[cfg(windows)]
    {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.arg("/c").arg("start").raw_arg("\"\"");
        if std::path::Path::new(target).exists() {
            c.raw_arg(format!("\"{target}\""));
        } else {
            c.raw_arg(value);
        }
        no_window(&mut c);
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        c.spawn().map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = tokio::process::Command::new("/usr/bin/open");
        if std::path::Path::new(target).exists() {
            c.arg(target);
        } else if value.starts_with("http://") || value.starts_with("https://") {
            c.arg(value);
        } else {
            c.arg("-a").arg(value);
        }
        c.spawn().map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut c = if std::path::Path::new(target).exists() || value.starts_with("http://") || value.starts_with("https://") {
            let mut c = tokio::process::Command::new("xdg-open");
            c.arg(target);
            c
        } else {
            let mut c = tokio::process::Command::new("sh");
            c.arg("-c").arg(format!("setsid {value} >/dev/null 2>&1 &"));
            c
        };
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        c.spawn().map(|_| ())
    }
}

fn shell_command(value: &str) -> tokio::process::Command {
    #[cfg(windows)]
    {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.arg("/c").raw_arg(value);
        no_window(&mut c);
        c
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = tokio::process::Command::new("/bin/zsh");
        c.arg("-lc").arg(value);
        c
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let shell = if std::path::Path::new("/bin/bash").exists() { "/bin/bash" } else { "/bin/sh" };
        let mut c = tokio::process::Command::new(shell);
        c.arg("-lc").arg(value);
        c
    }
}

/// Corre la acción de una tarea y devuelve el resultado ("" si no hay acción).
pub async fn run_action(task: &Task) -> String {
    let action = task.get("accion").cloned().unwrap_or(json!({}));
    let kind = py_str(action.get("tipo"));
    let value = py_str(action.get("valor")).trim().to_string();
    if kind == "ia" {
        let order = ai_order(task);
        if order.is_empty() {
            return "No hay nada escrito para que la IA lo ejecute.".into();
        }
        let out = run_scheduled_ai(&order).await;
        let out = clip(out.trim(), 800);
        return if out.is_empty() { "La IA terminó sin decir qué hizo.".into() } else { out };
    }
    if !(kind == "programa" || kind == "cmd") || value.is_empty() {
        return String::new();
    }
    if kind == "programa" {
        return match open_program(&value) {
            Ok(()) => format!("Abrí {value}"),
            Err(e) => format!("No pude ejecutar la acción: {e}"),
        };
    }
    let mut cmd = shell_command(&value);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return format!("No pude ejecutar la acción: {e}"),
    };
    match tokio::time::timeout(Duration::from_secs(300), child.wait_with_output()).await {
        Err(_) => "El comando tardó más de 5 minutos y lo detuve.".into(),
        Ok(Err(e)) => format!("No pude ejecutar la acción: {e}"),
        Ok(Ok(done)) => {
            let output = format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr));
            format!("Código {}. {}", done.status.code().unwrap_or(-1), clip(output.trim(), 600))
        }
    }
}

// ---------------------------------------------------------------- reloj

/// Marca las tareas que tocan ahora y las devuelve (con `atrasada`).
pub fn tick() -> Vec<Task> {
    tick_at(now_min())
}

fn tick_at(now: NaiveDateTime) -> Vec<Task> {
    let _g = LOCK.lock();
    let mut items = read();
    let mut fired = Vec::new();
    let mut changed = false;
    for item in items.iter_mut() {
        if !active(item) || opt_truthy(item.get("hecha")) {
            continue;
        }
        let marks: Vec<NaiveDateTime> =
            ["ultimaVez", "desde", "creada"].iter().filter_map(|k| super::notes::parse_moment(&py_str(item.get(*k)))).collect();
        let since = marks.into_iter().max().unwrap_or(now - ChronoDuration::minutes(1));
        let since = since.with_second(0).and_then(|s| s.with_nanosecond(0)).unwrap_or(since);
        let Some(due) = next_run(item, since) else { continue };
        if due > now {
            continue;
        }
        item.insert("ultimaVez".into(), json!(iso_min(&now)));
        changed = true;
        if now - due > ChronoDuration::minutes(LATE_LIMIT_MIN) {
            continue;
        }
        let mut f = item.clone();
        f.insert("atrasada".into(), json!(now - due > ChronoDuration::minutes(2)));
        fired.push(f);
    }
    if changed {
        write(&items);
    }
    fired
}

/// Anuncia avisos (tareas o temporizador) en la isla / notificación, si la persona los quiere.
pub fn announce(avisos: Vec<Value>) {
    if avisos.is_empty() {
        return;
    }
    let wanted = crate::settings::read_identity().get("alertaTareas").and_then(|v| v.as_str()).map(|s| s != "no").unwrap_or(true);
    if !wanted {
        return;
    }
    events::emit(DesktopEvent::TaskAlerts(Value::Array(avisos)));
}

/// `_tasks_due`: avisa de las tareas que tocan.
pub fn tasks_due(fired: &[Task]) {
    let avisos = fired
        .iter()
        .map(|t| {
            let kind = t.get("accion").map(|a| py_str(a.get("tipo"))).unwrap_or_default();
            json!({
                "id": t.get("id").cloned().unwrap_or(Value::Null),
                "titulo": t.get("titulo").cloned().unwrap_or(Value::Null),
                "nota": py_str(t.get("nota")),
                "resultado": py_str(t.get("resultado")),
                "accion": if kind.is_empty() { "ninguna".to_string() } else { kind },
            })
        })
        .collect();
    announce(avisos);
}

/// `_task_result`: el resumen va dentro de la llamada del aviso si sigue abierta; si no, en un aviso nuevo.
async fn task_result(task: Task, result: String) {
    use super::island;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !island::call_live() && island::call_opening_pending() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    if island::call_live() {
        island::push_call_notice(&result);
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(300)).await;
            if !island::call_notice_waiting(&result) {
                return;
            }
        }
        if island::call_live() || !island::drop_call_notice(&result) {
            return;
        }
    }
    let mut t = task;
    t.insert("resultado".into(), json!(result));
    tasks_due(&[t]);
}

/// Corre la acción después de avisar, para no hacer esperar el aviso.
async fn finish(task: Task) {
    let result = run_action(&task).await;
    if result.is_empty() {
        return;
    }
    let id = id_of(&task);
    let saved = clip(&result, 800);
    let _ = tokio::task::spawn_blocking(move || {
        let _g = LOCK.lock();
        let mut items = read();
        for item in items.iter_mut() {
            if id_of(item) == id {
                item.insert("ultimoResultado".into(), json!(saved));
            }
        }
        write(&items);
    })
    .await;
    let kind = task.get("accion").map(|a| py_str(a.get("tipo"))).unwrap_or_default();
    if kind == "ia" || kind == "cmd" {
        task_result(task, result).await;
    }
}

/// Arranca el reloj de tareas (una sola vez).
pub fn start_clock() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async {
        loop {
            match tokio::task::spawn_blocking(tick).await {
                Ok(fired) => {
                    if !fired.is_empty() {
                        tasks_due(&fired);
                    }
                    for task in fired {
                        let kind = task.get("accion").map(|a| py_str(a.get("tipo"))).unwrap_or_default();
                        if ["programa", "cmd", "ia"].contains(&kind.as_str()) {
                            tokio::spawn(finish(task));
                        }
                    }
                }
                Err(e) => tracing::warn!("tareas: {e}"),
            }
            let now = Local::now();
            let into_minute = now.second() as f64 + now.nanosecond().min(999_999_999) as f64 / 1e9;
            let wait = (60.05 - into_minute).clamp(0.05, 10.0);
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
        }
    });
}

// ---------------------------------------------------------------- herramienta

fn short(task: &Task) -> String {
    let state = if opt_truthy(task.get("hecha")) {
        "hecha"
    } else if !active(task) {
        "pausada"
    } else {
        "pendiente"
    };
    let action = task.get("accion").cloned().unwrap_or(json!({}));
    let kind = py_str(action.get("tipo"));
    let valor = action.get("valor").map(py_str_raw).unwrap_or_else(|| "None".into());
    let extra = match kind.as_str() {
        "programa" => format!(", abre {valor}"),
        "cmd" => format!(", corre el comando {valor}"),
        "ia" => ", la ejecuta la IA".into(),
        _ => String::new(),
    };
    let note = if opt_truthy(task.get("nota")) { format!(" Nota: {}", py_str(task.get("nota"))) } else { String::new() };
    let next = if opt_truthy(task.get("proxima")) { format!(" Próximo aviso: {}.", py_str(task.get("proxima"))) } else { String::new() };
    let label = if ["programa", "cmd", "ia"].contains(&kind.as_str()) { "tarea" } else { "recordatorio" };
    format!(
        "[{}] {label}: {} ({state}, {}{extra}).{next}{note}",
        id_of(task),
        py_str(task.get("titulo")),
        task.get("cuando").map(py_str_raw).unwrap_or_else(|| "None".into())
    )
}

/// "Ahora es lunes 2026-12-07 09:30."
pub fn header() -> String {
    let now = Local::now();
    format!("Ahora es {} {}.", WEEKDAYS_ES[now.weekday().num_days_from_monday() as usize], now.format("%Y-%m-%d %H:%M"))
}

fn tool_sync(args: &Value) -> Value {
    let action = {
        let a = py_str(args.get("accion")).trim().to_lowercase();
        if a.is_empty() { "listar".to_string() } else { a }
    };
    let header = header();
    if action == "listar" {
        let items = list_tasks();
        let pending: Vec<&Task> =
            if opt_truthy(args.get("todas")) { items.iter().collect() } else { items.iter().filter(|t| !opt_truthy(t.get("hecha"))).collect() };
        let body = if pending.is_empty() { "No hay tareas pendientes.".to_string() } else { pending.iter().map(|t| short(t)).collect::<Vec<_>>().join("\n") };
        return json!({"ok": true, "texto": format!("{header}\n{body}"), "total": pending.len()});
    }
    let mut data = Map::new();
    for key in ["titulo", "nota", "fecha", "hora", "repetir", "cron"] {
        if let Some(v) = args.get(key) {
            if !v.is_null() && v.as_str() != Some("") {
                data.insert(key.into(), v.clone());
            }
        }
    }
    for key in ["dias", "diasMes"] {
        if let Some(v @ Value::Array(_)) = args.get(key) {
            data.insert(key.into(), v.clone());
        }
    }
    if opt_truthy(args.get("accionTipo")) {
        data.insert(
            "accion".into(),
            json!({"tipo": args["accionTipo"].clone(), "valor": if opt_truthy(args.get("accionValor")) { args["accionValor"].clone() } else { json!("") }}),
        );
    }
    if let Some(v) = args.get("activa") {
        if !v.is_null() {
            data.insert("activa".into(), json!(truthy(v)));
        }
    }
    let result: Result<Value, TaskError> = (|| {
        if action == "crear" {
            let task = create(&data)?;
            return Ok(json!({"ok": true, "texto": format!("{header}\nCreé {}", short(&task)), "id": task["id"]}));
        }
        let pick = |k: &str| args.get(k).map(|v| if v.is_null() { String::new() } else { py_str_raw(v) }).unwrap_or_default();
        let Some(target) = find(&pick("id")).or_else(|| find(&pick("buscar"))) else {
            return Ok(json!({"ok": false, "texto": format!("{header}\nNo encontré una sola tarea con eso. Llama listar y usa el id.")}));
        };
        let id = id_of(&target);
        match action.as_str() {
            "editar" => {
                let task = update(&id, &data)?;
                Ok(json!({"ok": true, "texto": format!("{header}\nActualicé: {}", short(&task))}))
            }
            "completar" => {
                let mut d = Map::new();
                d.insert("hecha".into(), json!(true));
                let task = update(&id, &d)?;
                Ok(json!({"ok": true, "texto": format!("Marqué como hecha: {}.", py_str(task.get("titulo")))}))
            }
            "reabrir" => {
                let mut d = Map::new();
                d.insert("hecha".into(), json!(false));
                d.insert("activa".into(), json!(true));
                let task = update(&id, &d)?;
                Ok(json!({"ok": true, "texto": format!("La volví a dejar pendiente: {}", short(&stamp(task)))}))
            }
            "borrar" => {
                delete(&id);
                Ok(json!({"ok": true, "texto": format!("Borré {}", short(&stamp(target)))}))
            }
            _ => Ok(json!({"ok": false, "texto": "Acción desconocida. Usa listar, crear, editar, completar, reabrir o borrar."})),
        }
    })();
    match result {
        Ok(v) => v,
        Err(TaskError::Invalid(m)) => json!({"ok": false, "texto": m}),
        Err(TaskError::Missing) => json!({"ok": false, "texto": "Esa tarea ya no existe."}),
    }
}

/// Herramienta `gestionar_tareas`. Además abre la lista de tareas en la isla (como `execute_tool`).
pub async fn tool(args: &serde_json::Value) -> serde_json::Value {
    let owned = args.clone();
    let found = tokio::task::spawn_blocking(move || tool_sync(&owned))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "texto": format!("Falló gestionar_tareas: {e}")}));
    events::emit(DesktopEvent::OpenIslandTasks { resalta: String::new() });
    found
}

// ---------------------------------------------------------------- rutas

const TASK_FIELDS: &[&str] = &["titulo", "nota", "fecha", "hora", "repetir", "dias", "diasMes", "cron", "accion", "activa", "hecha"];

fn task_body(body: &Bytes) -> ApiResult<Map<String, Value>> {
    let raw = body_map(body)?;
    Ok(raw.into_iter().filter(|(k, v)| TASK_FIELDS.contains(&k.as_str()) && !v.is_null()).collect())
}

fn task_err(e: TaskError) -> ApiError {
    match e {
        TaskError::Invalid(m) => ApiError::bad(m),
        TaskError::Missing => ApiError::not_found("Esa tarea ya no existe."),
    }
}

async fn get_tareas() -> ApiResult<Json<Value>> {
    let tasks = blocking(list_tasks).await?;
    Ok(Json(json!({"tareas": tasks, "ahora": Local::now().format("%Y-%m-%dT%H:%M").to_string()})))
}

async fn post_tarea(body: Bytes) -> ApiResult<Json<Value>> {
    let data = task_body(&body)?;
    let task = blocking(move || create(&data)).await?.map_err(task_err)?;
    Ok(Json(json!({ "tarea": task })))
}

async fn put_tarea(UrlPath(id): UrlPath<String>, body: Bytes) -> ApiResult<Json<Value>> {
    let data = task_body(&body)?;
    let task = blocking(move || update(&id, &data)).await?.map_err(task_err)?;
    Ok(Json(json!({ "tarea": task })))
}

async fn delete_tarea(UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    if !blocking(move || delete(&id)).await? {
        return Err(ApiError::not_found("Esa tarea ya no existe."));
    }
    Ok(Json(json!({"ok": true})))
}

async fn probar_tarea(UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    let task = blocking(move || list_tasks().into_iter().find(|t| id_of(t) == id)).await?;
    let Some(mut task) = task else {
        return Err(ApiError::not_found("Esa tarea ya no existe."));
    };
    let result = run_action(&task).await;
    task.insert("resultado".into(), json!(result));
    tasks_due(&[task]);
    Ok(Json(json!({"ok": true, "resultado": result})))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/tareas", get(get_tareas).post(post_tarea))
        .route("/api/tareas/{id}", put(put_tarea).delete(delete_tarea))
        .route("/api/tareas/{id}/probar", post(probar_tarea))
}

pub fn on_startup(state: AppState) {
    super::island::on_startup(state);
    start_clock();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap()
    }

    fn task(v: Value) -> Task {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn cron_parsing() {
        let c = parse_cron("*/15 9-17 * * 1-5").unwrap();
        assert_eq!(c.minutes.iter().cloned().collect::<Vec<_>>(), vec![0, 15, 30, 45]);
        assert_eq!(c.hours.len(), 9);
        assert!(c.any_dom && !c.any_dow);
        assert!(parse_cron("* * *").is_err());
        assert!(parse_cron("61 * * * *").is_err());
        assert_eq!(parse_cron("5/20 * * * 7").unwrap().minutes.into_iter().collect::<Vec<_>>(), vec![5, 25, 45]);
        assert!(parse_cron("0 0 * * 7").unwrap().dows.contains(&0));
    }

    #[test]
    fn cron_next_run() {
        // 2026-12-09 es miércoles.
        let n = cron_next("30 8 * * 1", dt("2026-12-09T10:00")).unwrap().unwrap();
        assert_eq!(iso_min(&n), "2026-12-14T08:30");
        let n = cron_next("0 12 1 * *", dt("2026-12-09T10:00")).unwrap().unwrap();
        assert_eq!(iso_min(&n), "2027-01-01T12:00");
    }

    #[test]
    fn schedules() {
        let once = task(json!({"repetir": "una", "fecha": "2026-12-10", "hora": "07:05"}));
        assert_eq!(next_run(&once, dt("2026-12-09T10:00")).map(|d| iso_min(&d)), Some("2026-12-10T07:05".into()));
        assert_eq!(next_run(&once, dt("2026-12-10T07:05")), None);
        let weekly = task(json!({"repetir": "semana", "fecha": "2026-12-01", "hora": "09:00", "dias": [1, 5]}));
        assert_eq!(next_run(&weekly, dt("2026-12-09T10:00")).map(|d| iso_min(&d)), Some("2026-12-11T09:00".into()));
        let monthly = task(json!({"repetir": "mes", "fecha": "2026-12-01", "hora": "09:00", "diasMes": [9]}));
        assert_eq!(next_run(&monthly, dt("2026-12-09T08:00")).map(|d| iso_min(&d)), Some("2026-12-09T09:00".into()));
        let done = task(json!({"repetir": "diario", "hecha": true}));
        assert_eq!(next_run(&done, dt("2026-12-09T08:00")), None);
        assert_eq!(describe(&weekly), "cada lunes, viernes a las 09:00");
    }

    #[test]
    fn cleaning_and_problems() {
        let t = clean(&Map::new(), &task(json!({"titulo": "  Pan  ", "hora": "7:5", "dias": ["3", 1, 9, "x"], "repetir": "semana"})));
        assert_eq!(t["titulo"], "Pan");
        assert_eq!(t["hora"], "09:00");
        assert_eq!(t["dias"], json!([1, 3]));
        assert_eq!(problem(&t), "");
        let t = clean(&Map::new(), &task(json!({"titulo": "x", "hora": "25:70"})));
        assert_eq!(t["hora"], "23:59");
        let t = clean(&Map::new(), &task(json!({"titulo": "x", "repetir": "cron", "cron": "bad"})));
        assert!(problem(&t).starts_with("La expresión cron no sirve"));
        let t = clean(&Map::new(), &task(json!({"titulo": "x", "accion": {"tipo": "cmd"}})));
        assert_eq!(problem(&t), "La acción está vacía. Escribe el programa o el comando.");
        assert_eq!(problem(&clean(&Map::new(), &Map::new())), "Falta el título de la tarea.");
    }

    #[test]
    fn replies() {
        assert_eq!(plain_reply("<b>Listo.</b> Listo. Abrí el archivo!  Hecho"), "Listo. Abrí el archivo! Hecho");
        assert_eq!(sentences("a. b?c"), vec!["a.", "b?c"]);
    }
}
