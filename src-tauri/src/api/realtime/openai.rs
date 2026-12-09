//! Llamada con OpenAI Realtime (`wss://api.openai.com/v1/realtime`).

use super::audio::{self, CALL_IN_RATE, CALL_OUT_RATE};
use super::camera;
use super::common::{self, Msg, CAMERA_TOOL, HANGUP_TOOL};
use super::deps;
use super::link::{self, Client, In};
use crate::settings::Keys;
use anyhow::{anyhow, Result};
use axum::extract::ws::WebSocket;
use base64::Engine;
use futures::stream::SplitStream;
use futures::StreamExt;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

const REALTIME_VOICES: &[&str] = &["alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse", "marin", "cedar"];

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn realtime_tools() -> Vec<Value> {
    common::call_declarations()
        .into_iter()
        .map(|d| json!({"type": "function", "name": d.name, "description": d.description, "parameters": d.parameters}))
        .collect()
}

struct Rt {
    client: Client,
    up: UnboundedSender<String>,
    chat_id: String,
    session: String,
}

impl Rt {
    fn send(&self, v: Value) {
        let _ = self.up.send(v.to_string());
    }

    /// Devuelve true si hay que colgar.
    async fn run_function(&self, name: &str, call_id: &str, mut args: Value) -> bool {
        if name == HANGUP_TOOL {
            self.client.json(json!({"tipo": "despedir"}));
            self.send(json!({
                "type": "conversation.item.create",
                "item": {
                    "type": "function_call_output",
                    "call_id": call_id,
                    "output": json!({"ok": true, "seguimiento": "La llamada se está cerrando. No digas nada más."}).to_string(),
                },
            }));
            return true;
        }
        if name == CAMERA_TOOL {
            let token = camera::cam_prepare();
            args["_token"] = json!(token);
            self.client.json(json!({"tipo": "camara", "id": token, "accion": camera::camera_action(&args)}));
        }
        let (preview, explanation, preview_cwd) = crate::tools::preview(name, &args, &common::session_cwd(&self.session));
        let tool_id = if call_id.is_empty() { name.to_string() } else { call_id.to_string() };
        self.client.json(json!({"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd}));
        let run = common::run_tool(name, args, &self.session, None).await;
        self.client.json(run.result_event(&tool_id));
        let ok = run.ok();
        let seguimiento = if run.image.is_some() {
            "La foto de la cámara está en el mensaje siguiente. Describe en voz alta solo lo que se ve ahí, sin inventar y sin saludar otra vez. La cámara sigue encendida."
        } else if ok {
            "Este proceso YA TERMINÓ. Di el resultado en voz alta, sin saludar otra vez."
        } else {
            "Este proceso YA TERMINÓ y no salió bien. Di qué falló, sin inventar."
        };
        let brief = json!({
            "ok": ok,
            "estado": "terminado",
            "salida": common::clip(&run.stdout(), 4000),
            "error": common::clip(&run.stderr(), 1000),
            "seguimiento": seguimiento,
        });
        self.send(json!({
            "type": "conversation.item.create",
            "item": {"type": "function_call_output", "call_id": call_id, "output": brief.to_string()},
        }));
        if let Some(img) = &run.image {
            self.send(camera::camera_realtime_item(img));
        }
        false
    }
}

pub async fn run(client: &Client, stream: &mut SplitStream<WebSocket>, chat_id: &str, keys: &Keys) -> Result<()> {
    let key = keys.openai.trim().to_string();
    if key.is_empty() {
        client.json(json!({"tipo": "error", "code": "falta_clave", "texto": "Falta la clave de ChatGPT."}));
        return Ok(());
    }
    let model = if keys.modelo_llamada_openai.is_empty() { crate::settings::DEFAULT_OPENAI_CALL_MODEL.to_string() } else { keys.modelo_llamada_openai.clone() };
    let mut voice = keys.voz_openai.clone();
    if !REALTIME_VOICES.contains(&voice.as_str()) {
        voice = if keys.genero == "hombre" { "cedar".into() } else { "marin".into() };
    }
    let chat = chat_id.to_string();
    let instructions = tokio::task::spawn_blocking(move || common::live_instructions(&chat, false)).await?;
    let mut history: Vec<Msg> = if chat_id.is_empty() { Vec::new() } else { common::live_history(chat_id) };

    let url = format!("wss://api.openai.com/v1/realtime?model={}", urlencoding::encode(&model));
    let ws = link::connect(&url, &[("Authorization", format!("Bearer {key}"))]).await?;
    let (sink, mut remote) = ws.split();
    let (up, writer) = link::upstream_writer(sink);
    let rt = Arc::new(Rt {
        client: client.clone(),
        up: up.clone(),
        chat_id: chat_id.to_string(),
        session: if chat_id.is_empty() { "llamada".into() } else { chat_id.to_string() },
    });
    rt.send(json!({
        "type": "session.update",
        "session": {
            "type": "realtime",
            "instructions": instructions,
            "output_modalities": ["audio"],
            "tool_choice": "auto",
            "tools": realtime_tools(),
            "audio": {
                "input": {
                    "format": {"type": "audio/pcm", "rate": CALL_OUT_RATE},
                    "transcription": {"model": "gpt-4o-mini-transcribe"},
                    "turn_detection": {"type": "server_vad", "interrupt_response": true, "create_response": true},
                },
                "output": {"format": {"type": "audio/pcm", "rate": CALL_OUT_RATE}, "voice": voice},
            },
        },
    }));
    let (opening, opening_context) = common::take_call_opening();
    client.json(json!({"tipo": "listo", "espera": !opening.is_empty()}));
    if !opening.is_empty() {
        let ctx = if opening_context.is_empty() { String::new() } else { format!("{opening_context}\n\n") };
        rt.send(json!({
            "type": "conversation.item.create",
            "item": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": format!("{ctx}Di en voz alta, una sola vez, sin saludar y sin repetir, exactamente esta frase y después cállate: {opening}")}]},
        }));
        rt.send(json!({"type": "response.create"}));
    }
    let speaking = Arc::new(AtomicBool::new(false));

    let from_client = {
        let rt = rt.clone();
        let speaking = speaking.clone();
        async move {
            loop {
                match link::recv(stream).await {
                    In::Closed => return Ok::<(), anyhow::Error>(()),
                    In::Audio(raw) => {
                        let pcm = audio::resample(&raw, CALL_IN_RATE, CALL_OUT_RATE);
                        if !pcm.is_empty() {
                            rt.send(json!({"type": "input_audio_buffer.append", "audio": b64(&pcm)}));
                        }
                    }
                    In::Json(body) => match link::tipo(&body) {
                        "colgar" => return Ok(()),
                        "interrumpir" => {
                            speaking.store(false, Ordering::SeqCst);
                            rt.send(json!({"type": "response.cancel"}));
                        }
                        "archivo" => {
                            let rutas = common::rutas_of(&body);
                            let contexto = common::dropped_files_context(&rutas).await;
                            let pedido = common::text_of(&body, "texto").trim().to_string();
                            let aviso = format!(
                                "{}{}",
                                if contexto.is_empty() { String::new() } else { format!("{contexto}\n\n") },
                                if pedido.is_empty() { "La persona soltó un archivo. Dime qué ves.".to_string() } else { pedido }
                            );
                            if !aviso.trim().is_empty() {
                                rt.send(json!({
                                    "type": "conversation.item.create",
                                    "item": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": common::clip(&aviso, 8000)}]},
                                }));
                                rt.send(json!({"type": "response.create"}));
                            }
                        }
                        _ => {}
                    },
                }
            }
        }
    };

    let from_remote = {
        let rt = rt.clone();
        let speaking = speaking.clone();
        let opening = !opening.is_empty();
        let history = &mut history;
        async move {
            let mut user_parts: Vec<String> = Vec::new();
            let mut model_parts: Vec<String> = Vec::new();
            let mut model_said: Vec<String> = Vec::new();
            let mut seen_calls: HashSet<String> = HashSet::new();
            let mut seen_user_items: HashSet<String> = HashSet::new();
            let mut said_model = String::new();
            while let Some(msg) = remote.next().await {
                let msg = msg.map_err(|e| anyhow!("openai realtime: {e}"))?;
                if let tokio_tungstenite::tungstenite::Message::Close(frame) = &msg {
                    return Err(anyhow!("openai realtime cerró: {}", frame.as_ref().map(|f| f.reason.to_string()).unwrap_or_default()));
                }
                let Some(event) = link::upstream_json(&msg) else { continue };
                let kind = common::text_of(&event, "type");
                match kind.as_str() {
                    "error" => {
                        let text = event.pointer("/error/message").and_then(Value::as_str).unwrap_or("No pude mantener la llamada.");
                        let text = common::clip(text, 240);
                        let low = text.to_lowercase();
                        if low.contains("cancel") || low.contains("no active response") {
                            continue;
                        }
                        rt.client.json(json!({"tipo": "error", "texto": text}));
                        return Ok(());
                    }
                    "input_audio_buffer.speech_started" | "response.cancelled" => {
                        speaking.store(false, Ordering::SeqCst);
                        rt.client.json(json!({"tipo": "corte"}));
                        continue;
                    }
                    "conversation.item.input_audio_transcription.delta" => {
                        let piece = event.get("delta").or_else(|| event.get("transcript")).and_then(Value::as_str).unwrap_or("");
                        if !piece.trim().is_empty() && deps::mouse_stop_requested(piece) {
                            deps::release_mouse();
                        }
                        continue;
                    }
                    "conversation.item.input_audio_transcription.completed" => {
                        let item_id = common::text_of(&event, "item_id");
                        if !item_id.is_empty() && !seen_user_items.insert(item_id) {
                            continue;
                        }
                        let transcript = common::text_of(&event, "transcript");
                        let clean = transcript.trim();
                        if !clean.is_empty() {
                            rt.client.json(json!({"tipo": "usuario", "texto": clean, "final": true}));
                            if deps::mouse_stop_requested(clean) {
                                deps::release_mouse();
                            }
                            for phrase in common::take_phrases(&mut user_parts, clean, true) {
                                history.push(common::user_msg(&phrase));
                            }
                        }
                        continue;
                    }
                    "response.output_audio.delta" | "response.audio.delta" => {
                        speaking.store(true, Ordering::SeqCst);
                        let data = base64::engine::general_purpose::STANDARD.decode(common::text_of(&event, "delta")).unwrap_or_default();
                        rt.client.bytes(data);
                        continue;
                    }
                    "response.output_audio_transcript.delta" | "response.audio_transcript.delta" => {
                        let piece = common::text_of(&event, "delta");
                        let spoken = model_said.concat();
                        if !piece.is_empty() {
                            if !spoken.is_empty() && piece.starts_with(&spoken) {
                                model_said = vec![piece];
                            } else if !spoken.ends_with(&piece) {
                                model_said.push(piece);
                            }
                        }
                        rt.client.json(json!({"tipo": "modelo", "texto": model_said.concat(), "final": false}));
                        continue;
                    }
                    "response.output_audio_transcript.done" | "response.audio_transcript.done" => {
                        let transcript = event.get("transcript").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| model_said.concat());
                        model_said.clear();
                        let clean = transcript.trim().to_string();
                        if !clean.is_empty() && clean == said_model {
                            continue;
                        }
                        said_model = clean.clone();
                        rt.client.json(json!({"tipo": "modelo", "texto": transcript, "final": true}));
                        if !clean.is_empty() && deps::mouse_release_promised(&clean) {
                            deps::release_mouse();
                        }
                        if !clean.is_empty() && !rt.chat_id.is_empty() {
                            for phrase in common::take_phrases(&mut model_parts, &clean, true) {
                                let title = common::save_live_turn(&rt.chat_id, history, &phrase);
                                rt.client.json(json!({"tipo": "chat", "id": rt.chat_id, "titulo": title}));
                            }
                        }
                        if opening {
                            rt.client.json(json!({"tipo": "micro"}));
                        }
                        continue;
                    }
                    _ => {}
                }
                let mut calls: Vec<Value> = Vec::new();
                if kind == "response.done" {
                    speaking.store(false, Ordering::SeqCst);
                    for item in event.pointer("/response/output").and_then(Value::as_array).into_iter().flatten() {
                        if item.get("type").and_then(Value::as_str) == Some("function_call") {
                            calls.push(item.clone());
                        }
                    }
                } else if kind == "response.function_call_arguments.done" {
                    calls.push(event.clone());
                }
                if calls.is_empty() {
                    continue;
                }
                let mut answered = false;
                let mut hangup = false;
                for item in calls {
                    let call_id = {
                        let c = common::text_of(&item, "call_id");
                        if c.is_empty() { common::text_of(&item, "id") } else { c }
                    };
                    let name = common::text_of(&item, "name");
                    if call_id.is_empty() || name.is_empty() || !seen_calls.insert(call_id.clone()) {
                        continue;
                    }
                    answered = true;
                    if rt.run_function(&name, &call_id, common::parse_args(item.get("arguments"))).await {
                        hangup = true;
                    }
                }
                if hangup {
                    return Ok(());
                }
                if answered {
                    rt.send(json!({"type": "response.create"}));
                }
            }
            Err(anyhow!("openai realtime se desconectó"))
        }
    };

    let hung = client.hung.clone();
    let result = tokio::select! {
        r = from_client => r,
        r = from_remote => r,
        _ = hung.cancelled() => Ok(()),
    };
    writer.abort();
    result
}
