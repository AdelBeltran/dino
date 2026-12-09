//! Llamada en cascada para proveedores sin API de voz en tiempo real (local, Claude, tu servidor):
//! detector de voz por energía → oído (voz a texto) → modelo con herramientas → voz → audio al navegador.
//! Con el modelo local el turno es el mismo de Python (`run_openai_turn(..., voz=True)` →
//! `chat::local_voice_stream`); con Claude y tu servidor se abre la sesión del proveedor con las
//! instrucciones de llamada.

use super::audio::{self, CALL_IN_RATE, CALL_OUT_RATE};
use super::camera;
use super::common::{self, Msg, CAMERA_TOOL, HANGUP_TOOL};
use super::deps;
use super::link::{self, Client, In};
use crate::providers::{self, Finish, ToolResult};
use crate::settings::Keys;
use anyhow::Result;
use axum::extract::ws::WebSocket;
use futures::stream::SplitStream;
use futures::StreamExt;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct Line {
    epoch: u64,
    text: String,
    /// Mostrar el texto en el chat cuando suene (si no, ya se mostró mientras llegaba).
    show: bool,
}

struct Call0 {
    client: Client,
    chat: String,
    session: String,
    provider: String,
    key: String,
    lang: String,
    local: bool,
    system: String,
    history: Mutex<Vec<Msg>>,
    /// Hasta cuándo suena lo que ya se mandó al navegador.
    until: Mutex<Option<Instant>>,
    epoch: AtomicU64,
    /// Trozos que la voz todavía no terminó de sintetizar o mandar.
    pending: AtomicU64,
    spoken: Mutex<VecDeque<String>>,
    lines: mpsc::UnboundedSender<Line>,
    turn: Mutex<Option<(CancellationToken, tokio::task::JoinHandle<()>)>>,
    utter_lock: tokio::sync::Mutex<()>,
}

impl Call0 {
    fn playing(&self) -> bool {
        self.until.lock().map(|t| Instant::now() < t).unwrap_or(false)
    }

    fn say(&self, text: &str, show: bool) {
        let clean = common::speech_plain(text);
        if clean.is_empty() || self.client.hung.is_cancelled() {
            return;
        }
        self.pending.fetch_add(1, Ordering::SeqCst);
        if self.lines.send(Line { epoch: self.epoch.load(Ordering::SeqCst), text: clean, show }).is_err() {
            self.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }

    async fn wait_playback(&self) {
        tokio::time::sleep(Duration::from_millis(50)).await;
        for _ in 0..400 {
            if self.client.hung.is_cancelled() || (!self.playing() && self.pending.load(Ordering::SeqCst) == 0) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn hush(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        *self.until.lock() = None;
        deps::silence_speaker();
    }

    fn repeats_us(&self, text: &str) -> bool {
        static W: once_cell::sync::Lazy<Regex> = once_cell::sync::Lazy::new(|| Regex::new(r"\w+").unwrap());
        let lower = text.to_lowercase();
        let words: Vec<&str> = W.find_iter(&lower).map(|m| m.as_str()).filter(|w| w.chars().count() > 1).collect();
        if words.len() < 3 {
            return false;
        }
        let said_text = self.spoken.lock().iter().cloned().collect::<Vec<_>>().join(" ").to_lowercase();
        let said: HashSet<&str> = W.find_iter(&said_text).map(|m| m.as_str()).collect();
        if said.is_empty() {
            return false;
        }
        let hits = words.iter().filter(|w| said.contains(*w)).count();
        hits as f64 / words.len() as f64 >= 0.75
    }

    fn stop_turn(&self) {
        if let Some((token, _)) = self.turn.lock().take() {
            token.cancel();
        }
    }

    fn stop_reply(&self) {
        self.hush();
        self.stop_turn();
        crate::tools::stop_jobs(&self.session);
        if self.session != "llamada" {
            crate::tools::stop_jobs("llamada");
        }
        self.client.json(json!({"tipo": "corte"}));
    }

    async fn on_utterance(self: Arc<Self>, pcm: Vec<u8>) {
        let mark = self.epoch.load(Ordering::SeqCst);
        if pcm.len() < (CALL_IN_RATE as f64 * 2.0 * 0.35) as usize {
            return;
        }
        let _g = self.utter_lock.lock().await;
        let said = match crate::voice::ear::transcribe(audio::wav_bytes(&pcm, CALL_IN_RATE), &self.lang).await {
            Ok(t) => t.trim().to_string(),
            Err(e) => {
                tracing::warn!("llamada oído: {e}");
                return;
            }
        };
        if self.client.hung.is_cancelled() || mark != self.epoch.load(Ordering::SeqCst) {
            return;
        }
        if said.chars().filter(|c| c.is_alphanumeric()).count() < 2 || self.repeats_us(&said) {
            return;
        }
        self.client.json(json!({"tipo": "usuario", "texto": said, "final": true}));
        if deps::mouse_stop_requested(&said) {
            deps::release_mouse();
        }
        let previous = self.turn.lock().take();
        if let Some((token, handle)) = previous {
            token.cancel();
            let _ = handle.await;
        }
        if self.playing() || self.pending.load(Ordering::SeqCst) > 0 {
            self.hush();
            self.client.json(json!({"tipo": "corte"}));
        }
        let token = CancellationToken::new();
        let me = self.clone();
        let t = token.clone();
        let handle = tokio::spawn(async move { me.run_reply(said, t).await });
        *self.turn.lock() = Some((token, handle));
    }

    async fn run_reply(self: Arc<Self>, said: String, token: CancellationToken) {
        self.history.lock().push(common::user_msg(&said));
        let partial = Arc::new(Mutex::new(String::new()));
        let farewell = Arc::new(AtomicBool::new(false));
        let stored = Arc::new(AtomicBool::new(false));
        self.client.json(json!({"tipo": "pensando"}));
        let work = {
            let me = self.clone();
            let (partial, farewell, stored) = (partial.clone(), farewell.clone(), stored.clone());
            async move {
                if me.local {
                    me.local_turn(&partial, &farewell, &stored).await;
                } else {
                    me.provider_turn(&partial, &farewell).await;
                }
            }
        };
        let finished = tokio::select! {
            _ = work => true,
            _ = token.cancelled() => false,
        };
        let reply = partial.lock().trim().to_string();
        if !finished {
            // Cortado: se guarda lo que alcanzó a decir.
            if !stored.load(Ordering::SeqCst) {
                let mut h = self.history.lock();
                common::save_live_turn(&self.chat, &mut h, &reply);
            }
            return;
        }
        if stored.load(Ordering::SeqCst) {
            // El turno local ya guardó la charla: solo falta el historial de la llamada.
            if !reply.is_empty() {
                self.history.lock().push(common::assistant_msg(&reply));
            }
        } else {
            let title = {
                let mut h = self.history.lock();
                common::save_live_turn(&self.chat, &mut h, &reply)
            };
            if !title.is_empty() {
                self.client.json(json!({"tipo": "chat", "id": self.chat, "titulo": title}));
            }
        }
        self.client.json(json!({"tipo": "modelo", "texto": "", "final": true}));
        self.wait_playback().await;
        if farewell.load(Ordering::SeqCst) {
            self.client.json(json!({"tipo": "despedir"}));
        }
        self.client.json(json!({"tipo": "reposo"}));
    }

    /// Texto que llega por partes: se muestra y se lee en cuanto hay unas palabras.
    fn stream_text(&self, piece: &str, buffer: &mut String, partial: &Mutex<String>) {
        if piece.is_empty() {
            return;
        }
        partial.lock().push_str(piece);
        self.client.json(json!({"tipo": "modelo", "texto": piece, "final": false}));
        buffer.push_str(piece);
        let (ready, rest) = common::take_early_speech(buffer, false);
        if !ready.is_empty() {
            *buffer = rest;
            self.say(&ready, false);
        }
    }

    fn flush_speech(&self, buffer: &mut String) {
        let (ready, _) = common::take_early_speech(buffer, true);
        buffer.clear();
        if !ready.is_empty() {
            self.say(&ready, false);
        }
    }

    /// Modelo local: el mismo turno de voz que el chat (`chat::local_voice_stream`).
    async fn local_turn(&self, partial: &Mutex<String>, farewell: &AtomicBool, stored: &AtomicBool) {
        let body = crate::api::chat::ChatIn { session_id: self.session.clone(), chat_id: self.chat.clone(), messages: self.history.lock().clone() };
        let stream = crate::api::chat::local_voice_stream(body);
        futures::pin_mut!(stream);
        let mut buffer = String::new();
        while let Some(raw) = stream.next().await {
            if self.client.hung.is_cancelled() {
                return;
            }
            let (event, data) = crate::api::chat::parse_sse(&raw);
            match event.as_str() {
                "delta" | "message" => {
                    let piece = common::text_of(&data, "text");
                    self.stream_text(&piece, &mut buffer, partial);
                }
                "tool" => {
                    self.flush_speech(&mut buffer);
                    let mut msg = json!({"tipo": "tool"});
                    merge(&mut msg, &data);
                    self.client.json(msg);
                }
                "tool_result" => {
                    let mut msg = json!({"tipo": "tool_result"});
                    merge(&mut msg, &data);
                    self.client.json(msg);
                }
                "camara" => {
                    let mut msg = json!({"tipo": "camara"});
                    merge(&mut msg, &data);
                    self.client.json(msg);
                }
                "despedir" => farewell.store(true, Ordering::SeqCst),
                "status" if common::text_of(&data, "state") == "thinking" => self.client.json(json!({"tipo": "pensando"})),
                "error" => {
                    let text = common::text_of(&data, "text");
                    self.client.json(json!({"tipo": "error", "texto": if text.is_empty() { "No pude responder.".to_string() } else { text }}));
                }
                "chat" => self.client.json(json!({"tipo": "chat", "id": data.get("id").cloned().unwrap_or(Value::Null), "titulo": data.get("titulo").cloned().unwrap_or(Value::Null)})),
                "done" => {
                    stored.store(true, Ordering::SeqCst);
                    break;
                }
                _ => {}
            }
        }
        self.flush_speech(&mut buffer);
    }

    /// Claude / tu servidor: sesión del proveedor con las instrucciones de la llamada y herramientas.
    async fn provider_turn(&self, partial: &Mutex<String>, farewell: &AtomicBool) {
        let turns = crate::api::chat::history_turns(&self.history.lock().clone());
        let tools = common::call_declarations();
        let mut session = match providers::open_session(&self.provider, &self.key, self.system.clone(), &turns, &tools).await {
            Ok(s) => s,
            Err(e) => {
                self.client.json(json!({"tipo": "error", "texto": e.text}));
                return;
            }
        };
        let mut buffer = String::new();
        for step in 0..providers::MAX_STEPS {
            let result = {
                let buffer = &mut buffer;
                let mut sink = |piece: &str| self.stream_text(piece, buffer, partial);
                session.step(&mut sink).await
            };
            let out = match result {
                Ok(s) => s,
                Err(e) => {
                    self.flush_speech(&mut buffer);
                    self.client.json(json!({"tipo": "error", "texto": e.text}));
                    return;
                }
            };
            match out.finish {
                Finish::Continue => {
                    self.client.json(json!({"tipo": "pensando"}));
                    continue;
                }
                Finish::Done | Finish::Refusal | Finish::TooLong => {
                    if out.finish == Finish::Refusal {
                        self.stream_text("Esta vez el servicio no quiso responder a eso. Prueba a decirlo de otra forma o pídeme otra cosa.", &mut buffer, partial);
                    }
                    self.flush_speech(&mut buffer);
                    return;
                }
                Finish::Tools => {}
            }
            self.flush_speech(&mut buffer);
            let mut results = Vec::with_capacity(out.calls.len());
            for (index, call) in out.calls.into_iter().enumerate() {
                let tool_id = format!("{step}-{index}");
                if let Some(why) = &call.invalid {
                    results.push(ToolResult::error(&call.id, &call.name, why));
                    continue;
                }
                let mut args = call.args;
                if call.name == CAMERA_TOOL {
                    let token = camera::cam_prepare();
                    args["_token"] = json!(token);
                    self.client.json(json!({"tipo": "camara", "id": token, "accion": camera::camera_action(&args)}));
                }
                let (preview, explanation, preview_cwd) = crate::tools::preview(&call.name, &args, &common::session_cwd(&self.session));
                self.client.json(json!({"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd}));
                let run = common::run_tool(&call.name, args, &self.session, None).await;
                if call.name == HANGUP_TOOL {
                    farewell.store(true, Ordering::SeqCst);
                }
                self.client.json(run.result_event(&tool_id));
                results.push(ToolResult::from_payload(&call.id, &call.name, run.payload));
            }
            session.add_results(results);
            if farewell.load(Ordering::SeqCst) {
                return;
            }
            self.client.json(json!({"tipo": "pensando"}));
        }
        self.stream_text("Llegué al límite de pasos de esta respuesta. Dime si sigo desde aquí.", &mut buffer, partial);
        self.flush_speech(&mut buffer);
    }
}

fn merge(target: &mut Value, data: &Value) {
    if let (Some(t), Some(d)) = (target.as_object_mut(), data.as_object()) {
        for (k, v) in d {
            t.insert(k.clone(), v.clone());
        }
    }
}

async fn speaker(call: Arc<Call0>, mut rx: mpsc::UnboundedReceiver<Line>) {
    while let Some(line) = rx.recv().await {
        if line.epoch == call.epoch.load(Ordering::SeqCst) {
            match deps::call_speech(&line.text).await {
                Ok(pcm) if !pcm.is_empty() && line.epoch == call.epoch.load(Ordering::SeqCst) => {
                    if line.show {
                        call.client.json(json!({"tipo": "modelo", "texto": line.text, "final": false}));
                    }
                    {
                        let mut spoken = call.spoken.lock();
                        spoken.push_back(line.text.clone());
                        while spoken.len() > 8 {
                            spoken.pop_front();
                        }
                    }
                    let secs = pcm.len() as f64 / 2.0 / CALL_OUT_RATE as f64;
                    {
                        let mut until = call.until.lock();
                        let now = Instant::now();
                        let start = until.filter(|t| *t > now).unwrap_or(now);
                        *until = Some(start + Duration::from_secs_f64(secs.max(0.8)));
                    }
                    call.client.bytes(pcm);
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!("llamada voz: {e}");
                    if line.show {
                        call.client.json(json!({"tipo": "modelo", "texto": line.text, "final": false}));
                    }
                }
            }
        }
        call.pending.fetch_sub(1, Ordering::SeqCst);
    }
}

pub async fn run(client: &Client, stream: &mut SplitStream<WebSocket>, chat_id: &str, keys: &Keys) -> Result<()> {
    let local = keys.activa == "local";
    let (in_tx, mut frames) = mpsc::unbounded_channel::<Vec<u8>>();
    let stop = CancellationToken::new();
    let hooks: Arc<Mutex<Option<Arc<Call0>>>> = Arc::new(Mutex::new(None));
    let session = if chat_id.is_empty() { "llamada".to_string() } else { chat_id.to_string() };

    // Lector del navegador: el audio va a la cola; las órdenes se atienden al momento.
    let pump_in = {
        let hooks = hooks.clone();
        let stop = stop.clone();
        let session = session.clone();
        async move {
            loop {
                match link::recv(stream).await {
                    In::Closed => break,
                    In::Audio(raw) => {
                        let _ = in_tx.send(raw);
                    }
                    In::Json(body) => {
                        let t = link::tipo(&body).to_string();
                        if matches!(t.as_str(), "colgar" | "parar" | "interrumpir" | "callar") {
                            deps::silence_speaker();
                            let call = hooks.lock().clone();
                            if let Some(call) = &call {
                                call.stop_turn();
                            }
                            crate::tools::stop_jobs(&session);
                            if session != "llamada" {
                                crate::tools::stop_jobs("llamada");
                            }
                            if t == "colgar" {
                                break;
                            }
                            if let Some(call) = call {
                                call.stop_reply();
                            }
                            continue;
                        }
                        if t == "archivo" {
                            if let Some(call) = hooks.lock().clone() {
                                let rutas = common::rutas_of(&body);
                                let texto = common::text_of(&body, "texto").trim().to_string();
                                tokio::spawn(async move {
                                    let contexto = common::dropped_files_context(&rutas).await;
                                    if contexto.is_empty() || texto.is_empty() {
                                        return;
                                    }
                                    {
                                        let mut h = call.history.lock();
                                        h.push(common::user_msg(&contexto));
                                        h.push(common::assistant_msg(&texto));
                                    }
                                    call.say(&texto, true);
                                });
                            }
                        }
                    }
                }
            }
            stop.cancel();
        }
    };

    let main = async {
        // 1) El cerebro.
        let (provider, key) = if local {
            if !crate::api::local_llm::chosen_installed() {
                client.json(json!({"tipo": "error", "code": "local", "texto": "Elige y descarga un modelo local en Ajustes para llamar."}));
                return;
            }
            client.json(json!({"tipo": "cargando"}));
            if !matches!(tokio::time::timeout(Duration::from_secs(180), crate::api::local_llm::ensure_running()).await, Ok(Ok(_))) {
                client.json(json!({"tipo": "error", "code": "local", "texto": "No pude cargar el modelo local para la llamada."}));
                return;
            }
            ("local".to_string(), String::new())
        } else {
            let (p, k) = crate::settings::resolve_provider();
            if p.is_empty() || p != keys.activa {
                let texto = if keys.activa == "servidor" { "Falta la dirección de tu servidor. Ábrela en Ajustes." } else { "Falta la clave de Claude." };
                client.json(json!({"tipo": "error", "code": "falta_clave", "texto": texto}));
                return;
            }
            (p, k)
        };
        let lang = crate::settings::read_identity().get("idioma").and_then(Value::as_str).unwrap_or("es").to_string();
        // 2) El oído (voz a texto local): tiene que estar descargado; se calienta antes de escuchar.
        let ear_ok = crate::voice::ear::installed() && {
            match crate::voice::ear::warm(&lang).await {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("llamada oído: {e}");
                    false
                }
            }
        };
        if !ear_ok {
            client.json(json!({
                "tipo": "error",
                "code": "sin-oido",
                "texto": "Falta el oído para transcribir la llamada. Descárgalo en Ajustes, Inteligencia, pestaña Local.",
            }));
            return;
        }
        // 3) La voz.
        if !deps::call_voice_ready().await {
            client.json(json!({"tipo": "error", "code": "voz", "texto": "No pude preparar la voz para hablar en la llamada."}));
            return;
        }
        while frames.try_recv().is_ok() {}

        let chat = if chat_id.is_empty() { format!("llamada-{}", &uuid::Uuid::new_v4().simple().to_string()[..12]) } else { chat_id.to_string() };
        common::hold_background(&chat);
        let history = common::live_history(chat_id);
        if local {
            let warm = history.clone();
            tokio::spawn(async move {
                if let Err(e) = crate::api::chat::warm_local_call(&warm).await {
                    tracing::debug!("llamada local calentar: {e}");
                }
            });
        }
        let prompt_chat = chat_id.to_string();
        let system = if local { String::new() } else { tokio::task::spawn_blocking(move || common::live_instructions(&prompt_chat, false)).await.unwrap_or_default() };
        let (lines_tx, lines_rx) = mpsc::unbounded_channel();
        let call = Arc::new(Call0 {
            client: client.clone(),
            chat: chat.clone(),
            session: session.clone(),
            provider,
            key,
            lang,
            local,
            system,
            history: Mutex::new(history),
            until: Mutex::new(None),
            epoch: AtomicU64::new(0),
            pending: AtomicU64::new(0),
            spoken: Mutex::new(VecDeque::new()),
            lines: lines_tx,
            turn: Mutex::new(None),
            utter_lock: tokio::sync::Mutex::new(()),
        });
        *hooks.lock() = Some(call.clone());
        let voice_task = tokio::spawn(speaker(call.clone(), lines_rx));

        let (opening, opening_context) = common::take_call_opening();
        client.json(json!({"tipo": "listo", "espera": !opening.is_empty()}));
        if !opening.is_empty() {
            if !opening_context.is_empty() {
                let mut h = call.history.lock();
                h.push(common::user_msg(&opening_context));
                h.push(common::assistant_msg(&opening));
            }
            call.say(&opening, true);
            client.json(json!({"tipo": "modelo", "texto": "", "final": true}));
            call.wait_playback().await;
            client.json(json!({"tipo": "micro"}));
        }
        let notices = {
            let call = call.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    for texto in common::take_call_notices() {
                        call.history.lock().push(common::assistant_msg(&texto));
                        call.say(&texto, true);
                        call.client.json(json!({"tipo": "modelo", "texto": "", "final": true}));
                        call.wait_playback().await;
                    }
                }
            })
        };

        // 4) Detector de voz por energía (igual que la versión Python).
        let mut before: VecDeque<Vec<u8>> = VecDeque::with_capacity(8);
        let mut voiced: Vec<u8> = Vec::new();
        let mut speaking = false;
        let (mut loud, mut quiet, mut floor) = (0.0f32, 0.0f32, 200.0f32);
        let mut heard: Option<Instant> = None;
        loop {
            let raw = tokio::select! {
                _ = stop.cancelled() => break,
                _ = client.hung.cancelled() => break,
                r = frames.recv() => match r { Some(r) => r, None => break },
            };
            let samples = audio::samples(&raw);
            if samples.is_empty() {
                continue;
            }
            let level = audio::rms(&samples);
            let ms = samples.len() as f32 * 1000.0 / CALL_IN_RATE as f32;
            let now = Instant::now();
            let playing = call.playing() || call.pending.load(Ordering::SeqCst) > 0;
            if playing {
                heard = Some(now);
            }
            // Mientras habla, y un segundo después, el micrófono oye su propia voz: eso no es una frase tuya.
            let until = *call.until.lock();
            let echo = playing
                || until.map(|t| now < t + Duration::from_millis(450)).unwrap_or(false)
                || heard.map(|t| now < t + Duration::from_millis(1050)).unwrap_or(false);
            if echo {
                speaking = false;
                voiced.clear();
                loud = 0.0;
                quiet = 0.0;
                before.clear();
                continue;
            }
            let gate = (floor * 3.0).max(500.0);
            if !speaking {
                if before.len() == 8 {
                    before.pop_front();
                }
                before.push_back(raw);
                if level > gate {
                    loud += ms;
                } else {
                    loud = 0.0;
                    floor = floor * 0.97 + level * 0.03;
                }
                if loud >= 200.0 {
                    speaking = true;
                    quiet = 0.0;
                    voiced = before.iter().flatten().copied().collect();
                }
                continue;
            }
            voiced.extend_from_slice(&raw);
            quiet = if level > gate * 0.5 { 0.0 } else { quiet + ms };
            if quiet >= 450.0 || voiced.len() >= CALL_IN_RATE as usize * 2 * 25 {
                speaking = false;
                loud = 0.0;
                before.clear();
                let pcm = std::mem::take(&mut voiced);
                tokio::spawn(call.clone().on_utterance(pcm));
            }
        }
        notices.abort();
        voice_task.abort();
    };

    tokio::select! {
        _ = main => {}
        _ = pump_in => {}
    }
    if let Some(call) = hooks.lock().take() {
        call.stop_turn();
        common::release_background(&call.chat);
    }
    Ok(())
}
