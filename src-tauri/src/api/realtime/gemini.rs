//! Llamada con Gemini Live (BidiGenerateContent por websocket).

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
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinSet;

const LIVE_URL: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

struct Proceso {
    id: String,
    etiqueta: String,
    estado: String,
    resumen: String,
}

struct Live {
    client: Client,
    up: UnboundedSender<String>,
    chat_id: String,
    session: String,
    extended: bool,
    history: Mutex<Vec<Msg>>,
    user_parts: Mutex<Vec<String>>,
    model_parts: Mutex<Vec<String>>,
    tools_running: AtomicUsize,
    aside: Mutex<String>,
    last_narration: Mutex<Option<Instant>>,
    procesos: Mutex<Vec<Proceso>>,
    turn_idle: AtomicBool,
    last_model_audio: Mutex<Option<Instant>>,
    opening_left: AtomicBool,
    running: Mutex<JoinSet<()>>,
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

impl Live {
    fn send_up(&self, v: Value) {
        let _ = self.up.send(v.to_string());
    }

    fn spawn(self: &Arc<Self>, fut: impl std::future::Future<Output = ()> + Send + 'static) {
        self.running.lock().spawn(fut);
    }

    fn model_started(&self) {
        self.turn_idle.store(false, Ordering::SeqCst);
        *self.last_model_audio.lock() = Some(Instant::now());
    }

    fn model_idle(&self) {
        self.turn_idle.store(true, Ordering::SeqCst);
    }

    fn quiet_for(&self) -> Option<Duration> {
        self.last_model_audio.lock().map(|t| t.elapsed())
    }

    /// Deja que la frase que ya está sonando termine de generarse.
    async fn esperar_frase(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if self.turn_idle.load(Ordering::SeqCst) {
                return;
            }
            if let Some(q) = self.quiet_for() {
                if q > Duration::from_millis(450) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn decir_ahora(&self, text: &str, forzar: bool, tope: usize) {
        let clean = common::squash(text);
        if clean.is_empty() {
            return;
        }
        if !forzar {
            if let Some(t) = *self.last_narration.lock() {
                if t.elapsed() < Duration::from_secs(4) {
                    return;
                }
            }
            self.esperar_frase(Duration::from_secs(4)).await;
            if !self.turn_idle.load(Ordering::SeqCst) && self.quiet_for().map(|q| q < Duration::from_millis(450)).unwrap_or(false) {
                return;
            }
        }
        *self.last_narration.lock() = Some(Instant::now());
        self.send_up(json!({
            "clientContent": {
                "turns": [{"role": "user", "parts": [{"text": common::clip(&clean, tope)}]}],
                "turnComplete": true,
            }
        }));
    }

    fn texto_seguimiento(&self) -> String {
        let procesos = self.procesos.lock();
        let start = procesos.len().saturating_sub(6);
        procesos[start..]
            .iter()
            .map(|p| {
                let extra = if p.resumen.is_empty() { String::new() } else { format!(" {}", p.resumen) };
                format!("- {}: {}.{extra}", p.etiqueta, p.estado)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn set_proceso(&self, id: &str, etiqueta: &str, estado: &str, resumen: &str) {
        let mut procesos = self.procesos.lock();
        let item = Proceso { id: id.into(), etiqueta: common::clip(etiqueta, 160), estado: estado.into(), resumen: resumen.into() };
        if let Some(p) = procesos.iter_mut().find(|p| p.id == id) {
            *p = item;
        } else {
            procesos.push(item);
        }
    }

    fn note(&self, kind: &str, text: &str, finished: bool) {
        if text.trim().is_empty() && !finished {
            return;
        }
        self.client.json(json!({"tipo": kind, "texto": text, "final": finished}));
    }

    fn save(&self, reply: &str) -> String {
        let mut history = self.history.lock();
        common::save_live_turn(&self.chat_id, &mut history, reply)
    }

    fn flush(&self, tell: bool) {
        let said = common::close_open_phrase(&mut self.user_parts.lock());
        if !said.is_empty() {
            self.history.lock().push(common::user_msg(&said));
        }
        let reply = common::close_open_phrase(&mut self.model_parts.lock());
        if reply.is_empty() || self.chat_id.is_empty() {
            return;
        }
        let title = self.save(&reply);
        if tell {
            self.client.json(json!({"tipo": "chat", "id": self.chat_id, "titulo": title}));
        }
    }

    async fn on_server_content(self: &Arc<Self>, content: &Value) {
        if content.get("interrupted").and_then(Value::as_bool).unwrap_or(false) {
            self.model_idle();
            self.client.json(json!({"tipo": "corte"}));
            self.flush(true);
        }
        if let Some(text) = content.pointer("/interimInputTranscription/text").and_then(Value::as_str) {
            if !text.is_empty() {
                self.note("usuario", text, false);
                if deps::mouse_stop_requested(text) {
                    deps::release_mouse();
                }
            }
        }
        if let Some(heard) = content.get("inputTranscription") {
            let text = heard.get("text").and_then(Value::as_str).unwrap_or("");
            let finished = heard.get("finished").and_then(Value::as_bool).unwrap_or(false);
            if !text.is_empty() {
                self.note("usuario", text, finished);
                let pending_model = common::close_open_phrase(&mut self.model_parts.lock());
                if !pending_model.is_empty() && !self.chat_id.is_empty() {
                    let title = self.save(&pending_model);
                    self.client.json(json!({"tipo": "chat", "id": self.chat_id, "titulo": title}));
                }
                let phrases = common::take_phrases(&mut self.user_parts.lock(), text, finished);
                if deps::mouse_stop_requested(text) || phrases.iter().any(|p| deps::mouse_stop_requested(p)) {
                    deps::release_mouse();
                }
                {
                    let mut history = self.history.lock();
                    for p in &phrases {
                        history.push(common::user_msg(p));
                    }
                }
                let phrase = phrases.last().cloned().unwrap_or_default();
                if !phrase.is_empty() && !deps::mouse_stop_requested(&phrase) {
                    let estado = self.texto_seguimiento();
                    if self.tools_running.load(Ordering::SeqCst) > 0 {
                        *self.aside.lock() = common::clip(&phrase, 400);
                    }
                    if !estado.is_empty() {
                        let en_curso = self.procesos.lock().iter().any(|p| p.estado == "en curso");
                        let cue = if en_curso {
                            "La persona te habla ahora. Mira el seguimiento y dile la verdad: lo que sigue en curso todavía no terminó. Respóndele. "
                        } else {
                            "La persona te habla. Si pregunta por lo que estabas haciendo, ese proceso YA TERMINÓ: dale el resultado y no digas que sigues. Si habla de otra cosa, atiéndele eso. "
                        };
                        self.decir_ahora(&format!("{cue}Seguimiento:\n{estado}\nDijo: {}", common::clip(&phrase, 400)), true, 500).await;
                    }
                }
            }
        }
        if let Some(spoken) = content.get("outputTranscription") {
            let text = spoken.get("text").and_then(Value::as_str).unwrap_or("");
            let finished = spoken.get("finished").and_then(Value::as_bool).unwrap_or(false);
            if !text.is_empty() {
                self.model_started();
                self.note("modelo", text, finished);
                let pending_user = common::close_open_phrase(&mut self.user_parts.lock());
                if !pending_user.is_empty() {
                    self.history.lock().push(common::user_msg(&pending_user));
                }
                let phrases = common::take_phrases(&mut self.model_parts.lock(), text, finished);
                if deps::mouse_release_promised(text) || phrases.iter().any(|p| deps::mouse_release_promised(p)) {
                    deps::release_mouse();
                }
                if !self.chat_id.is_empty() {
                    for p in phrases {
                        let title = self.save(&p);
                        self.client.json(json!({"tipo": "chat", "id": self.chat_id, "titulo": title}));
                    }
                }
            }
        }
        for part in content.pointer("/modelTurn/parts").and_then(Value::as_array).into_iter().flatten() {
            let Some(data) = part.pointer("/inlineData/data").and_then(Value::as_str) else { continue };
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                if !bytes.is_empty() {
                    self.model_started();
                    self.client.bytes(bytes);
                }
            }
        }
        if let Some(status) = content.get("interactionStatus") {
            let label = match status {
                Value::String(s) => s.to_uppercase(),
                other => other.to_string().to_uppercase(),
            };
            if label.contains("IN_PROGRESS") {
                self.client.json(json!({"tipo": "pensando"}));
            } else if label.contains("IDLE") {
                self.client.json(json!({"tipo": "reposo"}));
            }
        }
        if content.get("turnComplete").and_then(Value::as_bool).unwrap_or(false) {
            self.model_idle();
            if self.opening_left.swap(false, Ordering::SeqCst) {
                self.client.json(json!({"tipo": "micro"}));
            }
            self.flush(true);
            if !self.extended {
                self.client.json(json!({"tipo": "reposo"}));
            }
        }
    }

    async fn run_calls(self: Arc<Self>, calls: Vec<Value>) {
        for (index, fc) in calls.into_iter().enumerate() {
            let name = common::text_of(&fc, "name");
            let fc_id = common::text_of(&fc, "id");
            let mut args = common::parse_args(fc.get("args"));
            let tool_id = if fc_id.is_empty() { format!("live-{index}") } else { fc_id.clone() };
            if name == HANGUP_TOOL {
                self.esperar_frase(Duration::from_secs(4)).await;
                self.client.json(json!({"tipo": "despedir"}));
                self.send_up(json!({"toolResponse": {"functionResponses": [{
                    "id": fc_id, "name": name,
                    "response": {"ok": true, "seguimiento": "La llamada se está cerrando. No digas nada más."},
                }]}}));
                continue;
            }
            if name == CAMERA_TOOL {
                let token = camera::cam_prepare();
                args["_token"] = json!(token);
                self.client.json(json!({"tipo": "camara", "id": token, "accion": camera::camera_action(&args)}));
            }
            let (preview, explanation, preview_cwd) = crate::tools::preview(&name, &args, &common::session_cwd(&self.session));
            self.client.json(json!({"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd}));
            let etiqueta = [&explanation, &preview, &name].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default();
            self.set_proceso(&tool_id, &etiqueta, "en curso", "");

            let me = self.clone();
            let handle = tokio::runtime::Handle::current();
            let on_step: crate::tools::StepFn = Arc::new(move |step: Value| {
                let text = match step {
                    Value::String(s) => s,
                    other => other.get("texto").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| other.to_string()),
                };
                let me = me.clone();
                handle.spawn(async move {
                    me.decir_ahora(
                        &format!("Narra en voz alta, en una frase corta, lo que acaba de pasar. No digas que la tarea ya terminó y no llames otra herramienta. Pasó esto: {text}"),
                        false,
                        500,
                    )
                    .await;
                });
            });
            let me = self.clone();
            let label = etiqueta.clone();
            let pulse = tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(12)).await;
                    me.decir_ahora(
                        &format!("Seguimiento: este proceso SIGUE en curso y todavía no terminó. Di una frase corta de que sigues en ello, sin decir que ya terminó y sin llamar herramientas: {label}"),
                        false,
                        500,
                    )
                    .await;
                }
            });
            self.tools_running.fetch_add(1, Ordering::SeqCst);
            let run = common::run_tool(&name, args, &self.session, Some(on_step)).await;
            pulse.abort();
            self.tools_running.fetch_sub(1, Ordering::SeqCst);

            let ok = run.ok();
            let out = run.stdout();
            let err = run.stderr();
            let salida = common::clip(&common::squash(if out.is_empty() { &err } else { &out }), 900);
            let hubo = !out.trim().is_empty();
            self.set_proceso(&tool_id, &etiqueta, "terminado", &format!("{}{salida}", if ok { "Salió bien. " } else { "No salió bien. " }));
            self.client.json(run.result_event(&tool_id));
            let seguimiento = if name == CAMERA_TOOL && ok {
                "La cámara respondió. Termina primero la frase que ya estás diciendo. Después continúa con lo que pediste, sin saludar otra vez y sin empezar de cero."
            } else if ok && hubo {
                "Este proceso YA TERMINÓ bien. Cuando termines la frase que ya estás diciendo, continúa con el resultado. No empieces de cero ni saludes otra vez. Di solo el título. En el chat el título es el enlace: escríbelo [título](url) y no leas la dirección."
            } else if ok {
                "Este proceso YA TERMINÓ bien. No imprimió texto, pero sí se ejecutó. Si era abrir una página, ya quedó abierta. No digas que falló."
            } else {
                "Este proceso YA TERMINÓ y no salió bien. Di qué falló, sin inventar."
            };
            let mut brief = json!({
                "ok": ok,
                "estado": "terminado",
                "seguimiento": seguimiento,
                "salida": common::clip(&out, 4000),
                "error": common::clip(&run.stderr(), 1000),
            });
            let aside = std::mem::take(&mut *self.aside.lock());
            if !aside.is_empty() {
                brief["mientras_tanto"] = json!(format!("La persona habló durante la tarea y hay que atender eso antes de seguir: {aside}"));
            }
            let mut response = json!({"id": fc_id, "name": name, "response": brief});
            if let Some(img) = &run.image {
                response["response"]["nota"] = json!("La imagen adjunta es lo que ve la cámara ahora. Sigue encendida. Describe solo esta imagen, en continuación de lo que ya dijiste. No repitas el saludo.");
                response["parts"] = json!([{"inlineData": {"mimeType": "image/jpeg", "data": img}}]);
            }
            self.esperar_frase(Duration::from_secs(4)).await;
            self.send_up(json!({"toolResponse": {"functionResponses": [response]}}));
        }
    }
}

pub async fn run(client: &Client, stream: &mut SplitStream<WebSocket>, chat_id: &str, keys: &Keys) -> Result<()> {
    let model = keys.modelo_llamada.clone();
    let extended = model.ends_with("extended-thinking");
    let history = if chat_id.is_empty() { Vec::new() } else { common::live_history(chat_id) };
    let chat = chat_id.to_string();
    let instructions = tokio::task::spawn_blocking(move || common::live_instructions(&chat, extended)).await?;
    let declarations: Vec<Value> = common::call_declarations()
        .into_iter()
        .map(|d| json!({"name": d.name, "description": d.description, "parametersJsonSchema": d.parameters, "behavior": "NON_BLOCKING"}))
        .collect();
    let mut generation = json!({
        "responseModalities": ["AUDIO"],
        "speechConfig": {"voiceConfig": {"prebuiltVoiceConfig": {"voiceName": keys.voz_gemini}}},
    });
    if extended {
        generation["thinkingConfig"] = json!({"thinkingLevel": "LOW"});
    }
    let setup = json!({"setup": {
        "model": format!("models/{model}"),
        "generationConfig": generation,
        "systemInstruction": {"parts": [{"text": instructions}]},
        "tools": [{"functionDeclarations": declarations}],
        "inputAudioTranscription": {},
        "outputAudioTranscription": {},
    }});

    let url = format!("{LIVE_URL}?key={}", urlencoding::encode(&keys.gemini));
    let ws = link::connect(&url, &[]).await?;
    let (sink, mut remote) = ws.split();
    let (up, writer) = link::upstream_writer(sink);
    let _ = up.send(setup.to_string());
    // Espera a que Gemini confirme la configuración.
    let ready = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(msg) = remote.next().await {
            let msg = msg.map_err(|e| anyhow!("gemini live: {e}"))?;
            if let tokio_tungstenite::tungstenite::Message::Close(frame) = &msg {
                return Err(anyhow!("gemini live cerró: {}", frame.as_ref().map(|f| f.reason.to_string()).unwrap_or_default()));
            }
            if link::upstream_json(&msg).map(|v| v.get("setupComplete").is_some()).unwrap_or(false) {
                return Ok(());
            }
        }
        Err(anyhow!("gemini live cerró sin responder"))
    })
    .await;
    match ready {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            writer.abort();
            return Err(e);
        }
        Err(_) => {
            writer.abort();
            return Err(anyhow!("gemini live no respondió"));
        }
    }

    let (opening, opening_context) = common::take_call_opening();
    client.json(json!({"tipo": "listo", "espera": !opening.is_empty(), "micPausa": true}));
    let live = Arc::new(Live {
        client: client.clone(),
        up: up.clone(),
        chat_id: chat_id.to_string(),
        session: if chat_id.is_empty() { "llamada".into() } else { chat_id.to_string() },
        extended,
        history: Mutex::new(history),
        user_parts: Mutex::new(Vec::new()),
        model_parts: Mutex::new(Vec::new()),
        tools_running: AtomicUsize::new(0),
        aside: Mutex::new(String::new()),
        last_narration: Mutex::new(None),
        procesos: Mutex::new(Vec::new()),
        turn_idle: AtomicBool::new(true),
        last_model_audio: Mutex::new(None),
        opening_left: AtomicBool::new(!opening.is_empty()),
        running: Mutex::new(JoinSet::new()),
    });
    if !opening.is_empty() {
        let ctx = if opening_context.is_empty() { String::new() } else { format!("{opening_context}\n\n") };
        live.send_up(json!({"clientContent": {
            "turns": [{"role": "user", "parts": [{"text": format!("{ctx}Di en voz alta, una sola vez, sin saludar y sin repetir, exactamente esta frase y después cállate: {opening}")}]}],
            "turnComplete": true,
        }}));
    }

    // Avisos de tareas programadas que terminan durante la llamada.
    {
        let me = live.clone();
        live.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(400)).await;
                for texto in common::take_call_notices() {
                    me.esperar_frase(Duration::from_secs(10)).await;
                    me.decir_ahora(
                        &format!("Una tarea programada acaba de terminar. Di en voz alta, una sola vez, sin saludar y sin repetir, exactamente esta frase y después sigue escuchando: {texto}"),
                        true,
                        900,
                    )
                    .await;
                }
            }
        });
    }

    let pump_in = {
        let live = live.clone();
        async move {
            loop {
                match link::recv(stream).await {
                    In::Closed => return Ok::<(), anyhow::Error>(()),
                    In::Audio(raw) => live.send_up(json!({"realtimeInput": {"audio": {"data": b64(&raw), "mimeType": "audio/pcm;rate=16000"}}})),
                    In::Json(body) => match link::tipo(&body) {
                        "colgar" => return Ok(()),
                        "pausa_mic" => live.send_up(json!({"realtimeInput": {"audioStreamEnd": true}})),
                        "interrumpir" => live.client.json(json!({"tipo": "corte"})),
                        "archivo" => {
                            let rutas = common::rutas_of(&body);
                            let texto = common::text_of(&body, "texto").trim().to_string();
                            let me = live.clone();
                            live.spawn(async move {
                                let contexto = common::dropped_files_context(&rutas).await;
                                if !contexto.is_empty() && !texto.is_empty() {
                                    me.decir_ahora(&format!("{contexto}\n\nDime ahora mismo, en voz alta, exactamente esto: {texto}"), true, 4000).await;
                                }
                            });
                        }
                        _ => {}
                    },
                }
            }
        }
    };

    let pump_out = {
        let live = live.clone();
        async move {
            while let Some(msg) = remote.next().await {
                let msg = msg.map_err(|e| anyhow!("gemini live: {e}"))?;
                if let tokio_tungstenite::tungstenite::Message::Close(frame) = &msg {
                    return Err(anyhow!("gemini live cerró: {}", frame.as_ref().map(|f| f.reason.to_string()).unwrap_or_default()));
                }
                let Some(event) = link::upstream_json(&msg) else { continue };
                if let Some(content) = event.get("serverContent") {
                    live.on_server_content(content).await;
                }
                if let Some(calls) = event.pointer("/toolCall/functionCalls").and_then(Value::as_array) {
                    if !calls.is_empty() {
                        let me = live.clone();
                        live.spawn(me.run_calls(calls.clone()));
                    }
                }
            }
            Err(anyhow!("gemini live se desconectó"))
        }
    };

    let hung = client.hung.clone();
    let result = tokio::select! {
        r = pump_in => r,
        r = pump_out => r,
        _ = hung.cancelled() => Ok(()),
    };
    live.running.lock().abort_all();
    writer.abort();
    live.flush(false);
    result
}
