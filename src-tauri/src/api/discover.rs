//! Busca servidores de IA en este PC (Ollama, LM Studio, llama.cpp, Jan, vLLM…) para
//! "Tu servidor": dirección, tipo y modelos sin escribir nada. Si Ollama o LM Studio están
//! instalados pero apagados, los puede arrancar.
//!
//! `GET  /api/servidor/detectar` → `{"servidores": [...]}`
//! `POST /api/servidor/arrancar {"id": "ollama"}` → la entrada ya encendida.

use crate::error::{ApiError, ApiResult};
use crate::state::AppState;
use axum::{body::Bytes, routing::{get, post}, Json, Router};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

struct Known {
    id: &'static str,
    nombre: &'static str,
    port: u16,
    /// Tipo de "Tu servidor": `ollama` (API nativa) u `openai` (compatible).
    tipo: &'static str,
}

const KNOWN: &[Known] = &[
    Known { id: "ollama", nombre: "Ollama", port: 11434, tipo: "ollama" },
    Known { id: "lmstudio", nombre: "LM Studio", port: 1234, tipo: "openai" },
    Known { id: "llamacpp", nombre: "llama.cpp / LocalAI", port: 8080, tipo: "openai" },
    Known { id: "jan", nombre: "Jan", port: 1337, tipo: "openai" },
    Known { id: "vllm", nombre: "vLLM", port: 8000, tipo: "openai" },
    Known { id: "textgen", nombre: "Text Generation WebUI", port: 5000, tipo: "openai" },
    Known { id: "kobold", nombre: "KoboldCpp", port: 5001, tipo: "openai" },
    Known { id: "gpt4all", nombre: "GPT4All", port: 4891, tipo: "openai" },
];

pub fn router() -> Router<AppState> {
    Router::new().route("/api/servidor/detectar", get(detect)).route("/api/servidor/arrancar", post(start))
}

fn url_of(k: &Known) -> String {
    match k.tipo {
        "ollama" => format!("http://127.0.0.1:{}", k.port),
        _ => format!("http://127.0.0.1:{}/v1", k.port),
    }
}

/// Modelos si el servidor responde (respuesta rápida: es localhost).
async fn probe(k: &Known) -> Option<Vec<String>> {
    // En Windows un puerto cerrado tarda ~2 s en rechazar: primero un connect corto.
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], k.port));
    match tokio::time::timeout(Duration::from_millis(250), tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(_)) => {}
        _ => return None,
    }
    let http = crate::state::global().http();
    let (endpoint, list_key, name_keys): (String, &str, &[&str]) = match k.tipo {
        "ollama" => (format!("http://127.0.0.1:{}/api/tags", k.port), "models", &["name", "model"]),
        _ => (format!("http://127.0.0.1:{}/v1/models", k.port), "data", &["id", "name"]),
    };
    let resp = http.get(&endpoint).timeout(Duration::from_millis(1500)).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let data: Value = resp.json().await.ok()?;
    let arr = data.get(list_key).and_then(Value::as_array)?;
    let mut names: Vec<String> = arr
        .iter()
        .filter_map(|m| name_keys.iter().find_map(|key| m.get(*key).and_then(Value::as_str)).map(String::from))
        // Modelos de embeddings: no sirven para chatear.
        .filter(|n| !n.to_lowercase().contains("embed"))
        .collect();
    names.sort();
    names.dedup();
    Some(names)
}

/// Ejecutable con que se puede arrancar el servidor (si está instalado).
fn launcher(id: &str) -> Option<(PathBuf, Vec<&'static str>)> {
    let home = crate::paths::home();
    let exe = |name: &str| if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    match id {
        "ollama" => {
            let mut c: Vec<PathBuf> = Vec::new();
            if let Some(local) = dirs::data_local_dir() {
                c.push(local.join("Programs").join("Ollama").join(exe("ollama")));
            }
            c.push(PathBuf::from("/Applications/Ollama.app/Contents/Resources/ollama"));
            c.push(PathBuf::from("/usr/local/bin/ollama"));
            c.push(PathBuf::from("/usr/bin/ollama"));
            c.push(PathBuf::from("/opt/homebrew/bin/ollama"));
            c.extend(in_path(&exe("ollama")));
            c.into_iter().find(|p| p.is_file()).map(|p| (p, vec!["serve"]))
        }
        "lmstudio" => {
            let mut c = vec![home.join(".lmstudio").join("bin").join(exe("lms")), home.join(".cache").join("lm-studio").join("bin").join(exe("lms"))];
            c.extend(in_path(&exe("lms")));
            c.into_iter().find(|p| p.is_file()).map(|p| (p, vec!["server", "start"]))
        }
        _ => None,
    }
}

fn in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(name)).find(|p| p.is_file())
}

async fn entry(k: &'static Known) -> Option<Value> {
    let models = probe(k).await;
    let can_start = launcher(k.id).is_some();
    if models.is_none() && !can_start {
        return None;
    }
    // Los puertos genéricos (8000, 5000…) solo cuentan si responden como servidor de modelos.
    Some(json!({
        "id": k.id,
        "nombre": k.nombre,
        "url": url_of(k),
        "tipo": k.tipo,
        "activo": models.is_some(),
        "instalado": can_start || models.is_some(),
        "puedeArrancar": models.is_none() && can_start,
        "modelos": models.unwrap_or_default(),
    }))
}

/// Todos los servidores encontrados, primero los encendidos con más modelos.
pub async fn detect_all() -> Vec<Value> {
    let own = crate::api::local_llm::engine_port();
    let futures = KNOWN.iter().filter(|k| Some(k.port) != own).map(entry);
    let mut found: Vec<Value> = futures::future::join_all(futures).await.into_iter().flatten().collect();
    found.sort_by_key(|v| {
        (
            !v["activo"].as_bool().unwrap_or(false),
            std::cmp::Reverse(v["modelos"].as_array().map(Vec::len).unwrap_or(0)),
        )
    });
    found
}

async fn detect() -> Json<Value> {
    Json(json!({ "servidores": detect_all().await }))
}

async fn start(body: Bytes) -> ApiResult<Json<Value>> {
    let id = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["id"].as_str().map(String::from)).unwrap_or_default();
    let known = KNOWN.iter().find(|k| k.id == id).ok_or_else(|| ApiError::bad("Servidor desconocido."))?;
    if probe(known).await.is_none() {
        let (exe, args) = launcher(known.id).ok_or_else(|| ApiError::bad(format!("{} no está instalado en este PC.", known.nombre)))?;
        let mut cmd = std::process::Command::new(&exe);
        cmd.args(&args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Sin ventana y fuera del grupo de Dino: sigue vivo aunque Dino se cierre.
            cmd.creation_flags(0x0800_0000 | 0x0000_0200);
        }
        cmd.spawn().map_err(|e| ApiError::bad(format!("No pude abrir {}: {e}", known.nombre)))?;
        let mut ok = false;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if probe(known).await.is_some() {
                ok = true;
                break;
            }
        }
        if !ok {
            return Err(ApiError::bad(format!("{} no respondió. Ábrelo tú y vuelve a buscar.", known.nombre)));
        }
    }
    entry(known).await.map(Json).ok_or_else(|| ApiError::bad("fail"))
}
