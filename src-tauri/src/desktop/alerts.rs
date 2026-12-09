//! Avisos de tareas y temporizadores (`announce_tasks`, `show_security_alert`): luz de alerta en
//! la isla + llamada de aviso, o notificación del sistema si la isla no está a la vista.

use super::shell::{self, STATE};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const ALERT_LIGHT: Duration = Duration::from_secs(15);

fn norm(text: &str) -> String {
    text.chars().flat_map(|c| c.to_lowercase()).filter(|c| c.is_alphanumeric()).collect()
}

fn same_words(left: &str, right: &str) -> bool {
    let (a, b) = (norm(left), norm(right));
    !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
}

/// Une las frases quitando las repetidas.
fn once(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut prev: Option<char> = None;
    for c in joined.chars() {
        if c == ' ' && matches!(prev, Some('.' | '!' | '?')) {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
        prev = Some(c);
    }
    parts.push(current);
    let mut kept: Vec<String> = Vec::new();
    for part in parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()) {
        if kept.iter().any(|k| same_words(&part, k)) {
            continue;
        }
        kept.push(part);
    }
    kept.join(" ")
}

fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

fn text_of(item: &Value, key: &str) -> String {
    match item.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// Un solo resumen por aviso. Si la tarea ya se ejecutó se dice eso y nada más.
fn alert_line(item: &Value, title: &str, english: bool) -> String {
    let result = once(&text_of(item, "resultado"));
    if !result.is_empty() {
        return clip(&result, 320);
    }
    match text_of(item, "accion").as_str() {
        "ia" | "cmd" => {
            return if english {
                format!("It's time for {title}. I'm on it, I'll tell you when it's done.")
            } else {
                format!("Es hora de {title}. Ya me pongo con ello y te aviso cuando termine.")
            }
        }
        "programa" => {
            return if english {
                format!("Reminder: {title}. Opening it now.")
            } else {
                format!("Te recuerdo: {title}. Ya lo estoy abriendo.")
            }
        }
        _ => {}
    }
    let note = text_of(item, "nota").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut line = format!("{}{title}.", if english { "Reminder: " } else { "Te recuerdo: " });
    if !note.is_empty() && !same_words(&note, title) {
        line.push(' ');
        line.push_str(&clip(&note, 180));
    }
    once(&line)
}

pub async fn announce_tasks(avisos: Vec<Value>) {
    if !shell::identity_flag("alertaTareas") {
        return;
    }
    let english = shell::lang_en();
    let items: Vec<Value> = avisos.into_iter().filter(|v| v.is_object()).take(5).collect();
    if items.is_empty() {
        return;
    }
    let titles: Vec<String> = items
        .iter()
        .map(|item| {
            let t = text_of(item, "titulo").trim().to_string();
            if t.is_empty() { (if english { "Reminder" } else { "Recordatorio" }).to_string() } else { t }
        })
        .collect();
    let lines: Vec<String> = items.iter().zip(&titles).map(|(item, title)| alert_line(item, title, english)).collect();
    let mut phrase = lines.iter().filter(|l| !l.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    let mut status = lines.first().map(|l| clip(l, 60)).unwrap_or_else(|| titles[0].clone());
    let frase = text_of(&items[0], "frase");
    if !frase.is_empty() {
        phrase = once(&frase);
        let estado = text_of(&items[0], "estado");
        if !estado.is_empty() {
            status = estado;
        }
    }
    if items.len() > 1 {
        status = format!("{} +{}", clip(&status, 54), items.len() - 1);
    }
    if show_security_alert("tarea", &clip(&status, 60), &phrase).await {
        return;
    }
    let prefix = if english { "Reminder: " } else { "Recordatorio: " };
    for (title, line) in titles.iter().zip(&lines) {
        let body = if line.is_empty() { title.clone() } else { line.clone() };
        super::tray::notify(&format!("{prefix}{title}"), &clip(&body, 250));
    }
}

/// Muestra la alerta. Devuelve `false` si no se pudo (asistente ocupado o fallo) para que
/// el llamador avise con una notificación del sistema.
pub async fn show_security_alert(kind: &str, status: &str, phrase: &str) -> bool {
    if assistant_busy().await {
        return false;
    }
    if shell::away() && shell::island_enabled() {
        {
            let mut st = STATE.lock();
            st.alerta = status.to_string();
            st.alerta_tipo = kind.to_string();
            st.alerta_hasta = Some(Instant::now() + ALERT_LIGHT);
        }
        on_main(shell::push_island);
        if shell::main_window().is_none() {
            return false;
        }
        let url = format!("http://127.0.0.1:{}/api/aviso-isla", shell::port());
        let sent = crate::state::global()
            .http()
            .post(url)
            .json(&json!({"texto": phrase}))
            .timeout(Duration::from_secs(2))
            .send()
            .await;
        match sent {
            Ok(res) if res.status().is_success() => {
                shell::eval_main("window.__lunaAvisar && window.__lunaAvisar()");
                true
            }
            Ok(res) => {
                tracing::warn!("aviso-isla respondió {}", res.status());
                false
            }
            Err(e) => {
                tracing::warn!("aviso-isla: {e}");
                false
            }
        }
    } else {
        super::tray::notify(status, phrase);
        true
    }
}

async fn meeting_active() -> bool {
    let url = format!("http://127.0.0.1:{}/api/reunion", shell::port());
    let Ok(res) = crate::state::global().http().get(url).timeout(Duration::from_millis(1500)).send().await else {
        return false;
    };
    res.json::<Value>()
        .await
        .ok()
        .and_then(|v| v.get("reunion").cloned())
        .map(|v| match v {
            Value::Bool(b) => b,
            Value::Null => false,
            Value::Object(m) => !m.is_empty(),
            Value::String(s) => !s.is_empty(),
            _ => true,
        })
        .unwrap_or(false)
}

/// En reunión, en llamada, hablando/pensando, o con la ventana principal delante.
async fn assistant_busy() -> bool {
    if meeting_active().await {
        return true;
    }
    let away = {
        let st = STATE.lock();
        if crate::settings::truthy(st.last.get("llamada")) {
            return true;
        }
        let pose = st.last.get("pose").and_then(|v| v.as_str()).unwrap_or("");
        if matches!(pose, "thinking" | "talking" | "transcribing" | "writing" | "working") {
            return true;
        }
        st.away
    };
    if away {
        return false;
    }
    shell::main_window().map(|w| w.is_focused().unwrap_or(false) && w.is_visible().unwrap_or(false)).unwrap_or(false)
}

fn on_main(f: fn()) {
    if let Some(app) = shell::app() {
        let _ = app.run_on_main_thread(f);
    }
}

/// Apaga la luz de alerta pasados 15 s (`watch_alert_light`).
pub fn spawn_alert_light() {
    tauri::async_runtime::spawn(async {
        let mut tick = tokio::time::interval(Duration::from_millis(400));
        loop {
            tick.tick().await;
            if shell::quitting() {
                break;
            }
            let expired = {
                let st = STATE.lock();
                !st.alerta.is_empty() && st.alerta_hasta.is_some_and(|t| Instant::now() >= t)
            };
            if expired {
                on_main(|| shell::calm_security_alert(false));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_quita_repetidas() {
        assert_eq!(once("Hola mundo. hola  MUNDO! Otra cosa."), "Hola mundo. Otra cosa.");
    }

    #[test]
    fn linea_de_aviso() {
        let item = json!({"titulo": "Pagar luz", "nota": "pagar luz"});
        assert_eq!(alert_line(&item, "Pagar luz", false), "Te recuerdo: Pagar luz.");
        let item = json!({"accion": "programa"});
        assert_eq!(alert_line(&item, "Spotify", true), "Reminder: Spotify. Opening it now.");
    }
}
