//! Comandos Tauri que reemplazan la `js_api` de pywebview (MainApi + IslandApi).
//! El frontend los llama vía `window.pywebview.api.*` (ver `src/bridge.ts`).
//! Los síncronos corren en el hilo principal (dueño de las ventanas), como exige Win32.

use super::shell::{self, STATE};
use super::windows;
use serde_json::{json, Value};

// ---------------------------------------------------------------- MainApi

/// La ventana principal manda su estado para la isla (pose, texto, mascota, llamada…).
#[tauri::command]
pub fn estado(data: Value) {
    let Value::Object(map) = data else {
        STATE.lock().last = Default::default();
        shell::push_island();
        return;
    };
    let mut mascot = map.get("mascota").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if mascot == "nova" {
        mascot = "atlas".into();
    }
    let name = map.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    STATE.lock().last = map;
    if matches!(mascot.as_str(), "luna" | "dino" | "panter" | "atlas") && !name.is_empty() {
        shell::set_mascot(&mascot, &name);
    }
    shell::push_island();
}

/// Barras del ecualizador para la isla (sólo cuando la isla está a la vista).
#[tauri::command]
pub fn nivel(who: String, bars: Vec<Value>) {
    if !shell::away() {
        return;
    }
    let speaker = if who == "yo" || who == "ia" { who } else { String::new() };
    let values: Vec<f64> = bars
        .iter()
        .take(12)
        .map(|v| {
            let n = v.as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
            (n * 100.0).round() / 100.0
        })
        .collect();
    shell::eval_island(&format!("window.__lunaNivel && window.__lunaNivel({}, {})", json!(speaker), json!(values)));
}

#[tauri::command]
pub fn calmar(colgar: Option<bool>) {
    shell::calm_security_alert(colgar.unwrap_or(false));
}

/// Diálogo nativo para elegir varios archivos. Devuelve rutas absolutas.
#[tauri::command]
pub async fn elegir_archivos(app: tauri::AppHandle) -> Vec<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file().set_title("Elegir archivos");
    if let Some(main) = shell::main_window() {
        dialog = dialog.set_parent(&main);
    }
    dialog.pick_files(move |picked| {
        let _ = tx.send(picked);
    });
    match rx.await {
        Ok(Some(paths)) => paths
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------- IslandApi

#[tauri::command]
pub fn abrir() {
    shell::bring_back();
}

#[tauri::command]
pub fn ultimo() -> Value {
    shell::island_payload(&STATE.lock())
}

#[tauri::command]
pub fn forma(x: f64, y: f64, w: f64, h: f64, scale: f64) {
    windows::shape_island(x, y, w, h, scale);
}

#[tauri::command]
pub fn agarrar() {
    windows::start_drag();
}

#[tauri::command]
pub fn arrastrar() {
    windows::drag_island();
}

#[tauri::command]
pub fn soltar() {
    windows::drop_island();
}

#[tauri::command]
pub fn cancelar() {
    let had_alert = {
        let mut st = STATE.lock();
        let had = !st.alerta.is_empty() || !st.alerta_tipo.is_empty();
        st.alerta.clear();
        st.alerta_tipo.clear();
        st.alerta_hasta = None;
        had
    };
    if had_alert {
        shell::push_island();
    }
    shell::eval_main("window.__lunaCancelar && window.__lunaCancelar()");
}

#[tauri::command]
pub fn silenciar(apagado: bool) {
    STATE.lock().last.insert("mudo".into(), json!(apagado));
    shell::push_island();
    shell::eval_main(&format!("window.__lunaMudo && window.__lunaMudo({apagado})"));
}

#[tauri::command]
pub fn llamar() {
    shell::eval_main("window.__lunaLlamar && window.__lunaLlamar()");
}

#[tauri::command]
pub fn panel(alto: Option<f64>) {
    windows::resize_island(alto.unwrap_or(0.0));
}

/// Archivos soltados sobre la isla: se pasan a la principal (máx. 10).
#[tauri::command]
pub fn archivo(rutas: Vec<Value>) -> bool {
    let clean: Vec<String> = rutas
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty())
        .take(10)
        .collect();
    if clean.is_empty() || shell::main_window().is_none() {
        return false;
    }
    shell::eval_main(&format!("window.__lunaArchivo && window.__lunaArchivo({})", json!(clean)));
    true
}

#[tauri::command]
pub fn alterado() {
    shell::tampered();
}
