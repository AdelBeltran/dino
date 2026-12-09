//! Toma nota de una reunión: escucha el audio del PC (y el micrófono), transcribe por tramos de 30 s
//! y anota lo importante en una nota de la carpeta "Reuniones"; al terminar escribe el resumen.
//! Port de `backend/reunion.py` + `meeting_chunk` / `meeting_summary` / `_meeting_tool` + `/api/reunion`.
//!
//! Audio: `cpal` (vía `rodio::cpal`). En Windows el audio del PC se oye con WASAPI loopback de la
//! salida predeterminada; en macOS/Linux con un dispositivo virtual (BlackHole, Loopback, monitor de
//! PulseAudio/PipeWire…).

use super::notes::{self, as_f64, body_map, clip, escape, py_str};
use crate::error::{ApiError, ApiResult};
use crate::events::{self, DesktopEvent};
use crate::state::AppState;
use axum::body::Bytes;
use axum::routing::get;
use axum::{Json, Router};
use base64::Engine;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const RATE: u32 = 16_000;
pub const CHUNK_SECONDS: f64 = 30.0;
pub const MAX_SECONDS: f64 = 4.0 * 3600.0;
pub const SILENCE_RMS: f32 = 0.0035;

const PC: &str = "pc";
const MIC: &str = "mic";

struct Inner {
    fase: String,
    nivel: f64,
    niveles: Vec<(&'static str, f64)>,
    buffers: Vec<(&'static str, Vec<f32>)>,
    puntos: Vec<(String, String)>,
    tramos: Vec<(String, String)>,
    error: String,
    fin: Option<f64>,
}

struct Session {
    titulo: String,
    nota_id: String,
    inicio: f64,
    mic: bool,
    stop: AtomicBool,
    inner: Mutex<Inner>,
    captures: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

static SESSION: Lazy<Mutex<Option<Arc<Session>>>> = Lazy::new(|| Mutex::new(None));

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn local_time(ts: f64) -> chrono::DateTime<chrono::Local> {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(ts as i64, 0).single().unwrap_or_else(chrono::Local::now)
}

fn round_to(x: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (x * f).round() / f
}

fn session_state(s: &Session) -> Value {
    let inner = s.inner.lock();
    let lista: Vec<Value> = inner
        .puntos
        .iter()
        .skip(inner.puntos.len().saturating_sub(60))
        .map(|(h, t)| json!({"hora": h, "texto": t}))
        .collect();
    json!({
        "activa": true,
        "fase": inner.fase,
        "titulo": s.titulo,
        "nota": s.nota_id,
        "inicio": s.inicio,
        "transcurrido": round_to(now_secs() - s.inicio, 1),
        "nivel": round_to(inner.nivel, 3),
        "puntos": inner.puntos.len(),
        "ultimo": inner.puntos.last().map(|(_, t)| t.clone()).unwrap_or_default(),
        "lista": lista,
        "tramos": inner.tramos.len(),
        "error": inner.error,
        "microfono": s.mic,
    })
}

/// Estado de la reunión en curso (`null` si no hay ninguna).
pub fn state() -> Value {
    let current = SESSION.lock().clone();
    match current {
        Some(s) => session_state(&s),
        None => Value::Null,
    }
}

pub fn active() -> bool {
    SESSION.lock().is_some()
}

// ---------------------------------------------------------------- audio

/// WAV PCM 16 bits mono a 16 kHz.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::with_capacity(samples.len() * 2 + 44));
    {
        let spec = hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        if let Ok(mut w) = hound::WavWriter::new(&mut cursor, spec) {
            for s in samples {
                let _ = w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16);
            }
            let _ = w.finalize();
        }
    }
    cursor.into_inner()
}

/// Pasa audio de cualquier frecuencia a 16 kHz (promedio por tramo; repite al subir).
struct Resampler {
    step: f64,
    pos: f64,
    sum: f32,
    n: u32,
    last: f32,
}

impl Resampler {
    fn new(in_rate: u32) -> Self {
        Self { step: in_rate.max(1) as f64 / RATE as f64, pos: 0.0, sum: 0.0, n: 0, last: 0.0 }
    }
    fn push(&mut self, x: f32, out: &mut Vec<f32>) {
        self.sum += x;
        self.n += 1;
        self.pos += 1.0;
        while self.pos >= self.step {
            let value = if self.n > 0 { self.sum / self.n as f32 } else { self.last };
            out.push(value);
            self.last = value;
            self.sum = 0.0;
            self.n = 0;
            self.pos -= self.step;
        }
    }
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

struct Feed {
    session: Arc<Session>,
    source: &'static str,
    channels: usize,
    resampler: Resampler,
    pending: Vec<f32>,
}

impl Feed {
    fn frames(&mut self, data: &[f32]) {
        let ch = self.channels.max(1);
        let mut out = std::mem::take(&mut self.pending);
        for frame in data.chunks(ch) {
            let mono = frame.iter().sum::<f32>() / frame.len() as f32;
            self.resampler.push(mono, &mut out);
        }
        self.pending = out;
        if self.pending.len() >= (RATE / 4) as usize {
            self.flush();
        }
    }
    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let block = std::mem::take(&mut self.pending);
        let level = rms(&block) as f64;
        let mut inner = self.session.inner.lock();
        if let Some((_, buf)) = inner.buffers.iter_mut().find(|(n, _)| *n == self.source) {
            buf.extend_from_slice(&block);
        }
        if let Some((_, l)) = inner.niveles.iter_mut().find(|(n, _)| *n == self.source) {
            *l = level;
        }
        let max = inner.niveles.iter().map(|(_, l)| *l).fold(0.0, f64::max);
        inner.nivel = (max * 8.0).min(1.0);
    }
}

mod capture {
    use super::*;
    use rodio::cpal;
    use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    const VIRTUAL: &[&str] = &["blackhole", "loopback", "soundflower", "aggregate", "monitor", "stereo mix", "mezcla estéreo", "what u hear"];

    fn pick(source: &str) -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
        let host = cpal::default_host();
        if source == MIC {
            let device = host.default_input_device().ok_or("no hay un micrófono predeterminado")?;
            let config = device.default_input_config().map_err(|e| e.to_string())?;
            return Ok((device, config));
        }
        #[cfg(windows)]
        {
            // WASAPI: abrir la salida como entrada activa el modo loopback.
            if let Some(device) = host.default_output_device() {
                if let Ok(config) = device.default_output_config() {
                    return Ok((device, config));
                }
            }
        }
        if let Ok(devices) = host.input_devices() {
            for device in devices {
                #[allow(deprecated)]
                let label = device.name().unwrap_or_default().to_lowercase();
                if VIRTUAL.iter().any(|k| label.contains(k)) {
                    if let Ok(config) = device.default_input_config() {
                        return Ok((device, config));
                    }
                }
            }
        }
        if cfg!(target_os = "macos") {
            Err("Para oír el audio del Mac instala BlackHole (gratis) y envía el sonido a ese dispositivo".into())
        } else if cfg!(windows) {
            Err("no encontré la salida de audio predeterminada".into())
        } else {
            Err("no encontré un monitor de la salida de audio (PulseAudio/PipeWire)".into())
        }
    }

    pub(super) fn run(source: &'static str, session: Arc<Session>) {
        let result = (|| -> Result<(), String> {
            let (device, config) = pick(source)?;
            let format = config.sample_format();
            let stream_config: cpal::StreamConfig = config.config();
            let feed = Arc::new(Mutex::new(Feed {
                session: session.clone(),
                source,
                channels: stream_config.channels as usize,
                resampler: Resampler::new(stream_config.sample_rate.0),
                pending: Vec::new(),
            }));
            let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let fail = failure.clone();
            let on_error = move |e: cpal::StreamError| {
                *fail.lock() = Some(e.to_string());
            };
            macro_rules! build {
                ($t:ty, $conv:expr) => {{
                    let feed = feed.clone();
                    let conv = $conv;
                    device.build_input_stream(
                        &stream_config,
                        move |data: &[$t], _: &cpal::InputCallbackInfo| {
                            let floats: Vec<f32> = data.iter().map(|x| conv(*x)).collect();
                            feed.lock().frames(&floats);
                        },
                        on_error,
                        None,
                    )
                }};
            }
            let stream = match format {
                cpal::SampleFormat::F32 => build!(f32, |x: f32| x),
                cpal::SampleFormat::F64 => build!(f64, |x: f64| x as f32),
                cpal::SampleFormat::I16 => build!(i16, |x: i16| x as f32 / 32768.0),
                cpal::SampleFormat::U16 => build!(u16, |x: u16| (x as f32 - 32768.0) / 32768.0),
                cpal::SampleFormat::I32 => build!(i32, |x: i32| x as f32 / 2_147_483_648.0),
                cpal::SampleFormat::U8 => build!(u8, |x: u8| (x as f32 - 128.0) / 128.0),
                cpal::SampleFormat::I8 => build!(i8, |x: i8| x as f32 / 128.0),
                other => return Err(format!("formato de audio {other:?} no soportado")),
            }
            .map_err(|e| e.to_string())?;
            stream.play().map_err(|e| e.to_string())?;
            while !session.stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(100));
                if let Some(e) = failure.lock().take() {
                    drop(stream);
                    feed.lock().flush();
                    return Err(e);
                }
            }
            drop(stream);
            feed.lock().flush();
            Ok(())
        })();
        if let Err(e) = result {
            let what = if source == PC { "el audio del PC" } else { "el micrófono" };
            session.inner.lock().error = format!("No pude escuchar {what}: {e}");
        }
    }
}

fn take(s: &Session) -> Option<Vec<f32>> {
    let parts: Vec<Vec<f32>> = {
        let mut inner = s.inner.lock();
        inner.buffers.iter_mut().map(|(_, b)| std::mem::take(b)).collect()
    };
    let size = parts.iter().map(|p| p.len()).max().unwrap_or(0);
    if size == 0 {
        return None;
    }
    let mut mixed = vec![0f32; size];
    for part in parts {
        for (i, v) in part.into_iter().enumerate() {
            mixed[i] += v;
        }
    }
    Some(mixed)
}

// ---------------------------------------------------------------- nota

fn render(s: &Session, resumen: &str) -> String {
    let inner = s.inner.lock();
    let started = local_time(s.inicio);
    let mut meta = format!("Reunión del {} · inicio {}", started.format("%Y-%m-%d"), started.format("%H:%M"));
    if let Some(fin) = inner.fin {
        meta.push_str(&format!(" · fin {}", local_time(fin).format("%H:%M")));
    }
    let mut parts = vec![format!("<p class=\"meta\">{}</p>", escape(&meta, true))];
    if !resumen.is_empty() {
        parts.push(notes::to_html(resumen.trim()));
    }
    parts.push(format!("<h2>Puntos importantes{}</h2>", if resumen.is_empty() { "" } else { " (durante la reunión)" }));
    if inner.puntos.is_empty() {
        parts.push("<p><em>Todavía nada importante.</em></p>".into());
    } else {
        let items: String = inner
            .puntos
            .iter()
            .map(|(h, t)| format!("<li><span class=\"hora\">{}</span> {}</li>", escape(h, true), escape(t, true)))
            .collect();
        parts.push(format!("<ul>{items}</ul>"));
    }
    let body: String = inner
        .tramos
        .iter()
        .map(|(h, t)| format!("<p class=\"tramo\"><span class=\"hora\">{}</span> {}</p>", escape(h, true), escape(t, true)))
        .collect();
    let body = if body.is_empty() { "<p><em>Todavía no hay audio con voz.</em></p>".to_string() } else { body };
    parts.push(format!("<details><summary>Transcripción completa</summary>{body}</details>"));
    parts.concat()
}

async fn save(s: &Arc<Session>, resumen: &str) {
    let html = render(s, resumen);
    let id = s.nota_id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut data = Map::new();
        data.insert("contenido".into(), Value::String(html));
        notes::update(&id, &data)
    })
    .await;
    match result {
        Ok(Err(notes::NoteError::Missing)) => s.inner.lock().error = "La nota de la reunión se borró.".into(),
        Ok(Err(notes::NoteError::Broken(e))) | Ok(Err(notes::NoteError::Invalid(e))) => s.inner.lock().error = e,
        _ => {}
    }
}

// ---------------------------------------------------------------- IA: tramos y resumen

const MEETING_CHUNK_PROMPT: &str = "Este audio es un tramo de unos 30 segundos de una reunión que suena en el PC. \
1) Transcribe en el idioma original lo que se dice, limpio y sin muletillas. Si no hay voz, deja texto vacío. \
2) Saca solo los puntos importantes nuevos de este tramo: decisiones, tareas con responsable, fechas, cifras, acuerdos, problemas. \
Cada punto en una frase corta. No repitas los que ya están anotados. Si no hay nada importante, lista vacía. \
Responde solo JSON: {\"texto\": \"...\", \"puntos\": [\"...\"]}";

const POINTS_SYSTEM: &str = "Sacas los puntos importantes de un tramo de reunión. Responde solo con líneas que empiezan por '- ', \
una por punto, cortas. Si no hay nada importante responde NADA.";

fn http() -> reqwest::Client {
    crate::state::GLOBAL.get().map(|s| s.http().clone()).unwrap_or_default()
}

fn language() -> String {
    crate::settings::read_identity().get("idioma").and_then(|v| v.as_str()).unwrap_or("es").to_string()
}

/// `_local_text`: completa con el modelo local (llama-server, API compatible con OpenAI).
pub async fn local_text(system: &str, user: &str, max_tokens: u32) -> anyhow::Result<String> {
    let base = crate::api::local_llm::ensure_running()
        .await
        .map_err(|e| anyhow::anyhow!("el modelo local todavía no está listo: {e}"))?;
    let payload = json!({
        "model": crate::api::local_llm::chosen_id(),
        "temperature": 0.2,
        "stream": false,
        "max_tokens": max_tokens,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
    });
    let url = format!("{}/chat/completions", base.trim_end_matches('/'));
    let data: Value = http().post(url).json(&payload).timeout(Duration::from_secs(240)).send().await?.error_for_status()?.json().await?;
    Ok(data["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string())
}

fn point_lines(answer: &str) -> Vec<String> {
    answer
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("- "))
        .map(|l| l[2..].to_string())
        .take(5)
        .collect()
}

async fn gemini_chunk(key: &str, wav: &[u8], before: &str) -> anyhow::Result<(String, Vec<String>)> {
    let model = crate::settings::chat_model("gemini");
    let body = json!({
        "contents": [{
            "role": "user",
            "parts": [
                {"text": format!("{MEETING_CHUNK_PROMPT}\n\nPuntos ya anotados:\n{before}")},
                {"inlineData": {"mimeType": "audio/wav", "data": base64::engine::general_purpose::STANDARD.encode(wav)}},
            ],
        }],
        "generationConfig": {"temperature": 0.1, "responseMimeType": "application/json"},
    });
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let resp = http().post(url).header("x-goog-api-key", key).json(&body).timeout(Duration::from_secs(180)).send().await?;
    let status = resp.status();
    let data: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let msg = data["error"]["message"].as_str().unwrap_or("error de Gemini").to_string();
        anyhow::bail!("Gemini respondió {status}: {msg}");
    }
    let text: String = data["candidates"][0]["content"]["parts"]
        .as_array()
        .map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().concat())
        .unwrap_or_default();
    let parsed: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"texto": text, "puntos": []}));
    let parsed = if parsed.is_object() { parsed } else { json!({}) };
    let points = parsed["puntos"]
        .as_array()
        .map(|a| a.iter().map(notes::py_str_raw).filter(|p| !p.trim().is_empty()).take(5).collect())
        .unwrap_or_default();
    Ok((py_str(parsed.get("texto")), points))
}

async fn openai_transcribe(key: &str, wav: &[u8]) -> anyhow::Result<String> {
    let lang = language();
    let mut last = anyhow::anyhow!("sin respuesta");
    for model in ["gpt-4o-transcribe", "whisper-1"] {
        let part = reqwest::multipart::Part::bytes(wav.to_vec()).file_name("tramo.wav").mime_str("audio/wav")?;
        let form = reqwest::multipart::Form::new().text("model", model).text("language", lang.clone()).part("file", part);
        let resp = http()
            .post("https://api.openai.com/v1/audio/transcriptions")
            .bearer_auth(key)
            .multipart(form)
            .timeout(Duration::from_secs(180))
            .send()
            .await?;
        let status = resp.status();
        let data: Value = resp.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(data["text"].as_str().unwrap_or("").trim().to_string());
        }
        last = anyhow::anyhow!("OpenAI respondió {status}: {}", data["error"]["message"].as_str().unwrap_or("error"));
    }
    Err(last)
}

/// `meeting_chunk`: transcribe un tramo y saca los puntos nuevos.
pub async fn process_chunk(wav: Vec<u8>, previos: Vec<String>) -> anyhow::Result<(String, Vec<String>)> {
    let (provider, keys) = tokio::task::spawn_blocking(|| (crate::settings::resolve_provider().0, crate::settings::read_keys())).await?;
    let before = if previos.is_empty() { "(ninguno)".to_string() } else { previos.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n") };
    let ask_points = |text: String| format!("Ya anotados:\n{before}\n\nTramo nuevo:\n{text}");
    if provider == "local" {
        let text = crate::voice::ear::transcribe(wav, &language())
            .await
            .map_err(|e| anyhow::anyhow!("el oído del modelo local no está listo: {e}"))?;
        let mut points = Vec::new();
        if !text.trim().is_empty() {
            let answer = local_text(POINTS_SYSTEM, &ask_points(text.clone()), 300).await?;
            points = point_lines(&answer);
        }
        return Ok((text, points));
    }
    if !keys.gemini.is_empty() {
        return gemini_chunk(&keys.gemini, &wav, &before).await;
    }
    let text = if !keys.openai.is_empty() {
        openai_transcribe(&keys.openai, &wav).await?
    } else {
        crate::voice::ear::transcribe(wav, &language()).await.map_err(|e| {
            anyhow::anyhow!("para tomar nota de reuniones necesito una clave de Gemini u OpenAI, o el oído local ({e})")
        })?
    };
    let mut points = Vec::new();
    if !text.trim().is_empty() && !provider.is_empty() {
        let answer = crate::providers::complete_text(POINTS_SYSTEM, &ask_points(text.clone())).await?;
        points = point_lines(&answer);
    }
    Ok((text, points))
}

/// `meeting_summary`: resumen final en markdown.
pub async fn summarize(titulo: &str, transcript: &str, puntos: &[String]) -> anyhow::Result<String> {
    let provider = tokio::task::spawn_blocking(|| crate::settings::resolve_provider().0).await?;
    let ask = |t: &str| {
        format!(
            "Reunión: {titulo}\n\nPuntos anotados durante la reunión:\n{}\n\nTranscripción:\n{t}\n\n\
Escribe en el idioma de la reunión, en markdown simple, exactamente estas secciones: \
'## Resumen' (3 a 6 frases), '## Decisiones' (lista), '## Pendientes' (lista con responsable y fecha si se dijeron) \
y '## Temas tratados' (lista corta). Si una sección no tiene nada, escribe '- Ninguno'. No inventes nada.",
            puntos.iter().map(|p| format!("- {p}")).collect::<Vec<_>>().join("\n")
        )
    };
    if provider == "local" {
        let chars: Vec<char> = transcript.chars().collect();
        let tail: String = chars[chars.len().saturating_sub(14_000)..].iter().collect();
        return local_text("Resumes reuniones con precisión.", &ask(&tail), 900).await;
    }
    crate::providers::complete_text("Resumes reuniones con precisión.", &ask(transcript)).await
}

// ---------------------------------------------------------------- ciclo de la sesión

async fn handle(s: &Arc<Session>, samples: Option<Vec<f32>>) {
    let Some(mut samples) = samples else { return };
    if samples.len() < RATE as usize || rms(&samples) < SILENCE_RMS {
        return;
    }
    let mut peak = samples.iter().fold(0f32, |m, v| m.max(v.abs()));
    if peak == 0.0 {
        peak = 1.0;
    }
    if peak < 0.5 {
        let gain = (0.7 / peak).min(4.0);
        samples.iter_mut().for_each(|v| *v *= gain);
    }
    let stamp = chrono::Local::now().format("%H:%M").to_string();
    let previos: Vec<String> = {
        let inner = s.inner.lock();
        inner.puntos.iter().skip(inner.puntos.len().saturating_sub(15)).map(|(_, t)| t.clone()).collect()
    };
    let audio = tokio::task::spawn_blocking(move || wav(&samples)).await.unwrap_or_default();
    match process_chunk(audio, previos).await {
        Err(e) => {
            let mut inner = s.inner.lock();
            inner.error = format!("No pude transcribir un tramo: {e}");
            inner.tramos.push((stamp, "(no pude transcribir este tramo)".into()));
        }
        Ok((text, points)) => {
            let mut inner = s.inner.lock();
            let text = text.trim().to_string();
            if !text.is_empty() {
                inner.tramos.push((stamp.clone(), text));
                inner.error.clear();
            }
            for p in points {
                let p = p.trim_matches(|c| c == ' ' || c == '-' || c == '•' || c == '\n').to_string();
                if !p.is_empty() {
                    inner.puntos.push((stamp.clone(), p));
                }
            }
        }
    }
    save(s, "").await;
}

async fn worker(s: Arc<Session>) {
    let mut next_cut = now_secs() + CHUNK_SECONDS;
    while !s.stop.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if now_secs() - s.inicio > MAX_SECONDS {
            s.stop.store(true, Ordering::SeqCst);
            break;
        }
        if now_secs() >= next_cut {
            next_cut = now_secs() + CHUNK_SECONDS;
            let chunk = take(&s);
            handle(&s, chunk).await;
        }
    }
    // Espera a que las capturas suelten el audio que les quedaba (máx. 2 s).
    for _ in 0..20 {
        if s.captures.lock().iter().all(|h| h.is_finished()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    s.inner.lock().fase = "resumiendo".into();
    let chunk = take(&s);
    handle(&s, chunk).await;
    s.inner.lock().fin = Some(now_secs());
    let (transcript, puntos) = {
        let inner = s.inner.lock();
        (
            inner.tramos.iter().map(|(h, t)| format!("[{h}] {t}")).collect::<Vec<_>>().join("\n"),
            inner.puntos.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>(),
        )
    };
    let mut resumen = String::new();
    if !transcript.is_empty() {
        resumen = match summarize(&s.titulo, &transcript, &puntos).await {
            Ok(r) => r,
            Err(e) => format!("## Resumen\n(No pude hacer el resumen final: {e})"),
        };
    }
    save(&s, &resumen).await;
    let mut current = SESSION.lock();
    if current.as_ref().map(|c| Arc::ptr_eq(c, &s)).unwrap_or(false) {
        *current = None;
    }
}

/// Empieza a tomar nota. Devuelve el estado.
pub async fn start(titulo: &str, mic: bool) -> Result<Value, String> {
    if active() {
        return Err("Ya estoy tomando nota de una reunión. Detenla antes de empezar otra.".into());
    }
    let now = chrono::Local::now();
    let title = {
        let t = clip(titulo.trim(), 120);
        if t.is_empty() { format!("Reunión {}", now.format("%Y-%m-%d %H:%M")) } else { t }
    };
    let t2 = title.clone();
    let note = tokio::task::spawn_blocking(move || {
        let mut data = Map::new();
        data.insert("titulo".into(), json!(t2));
        data.insert("carpeta".into(), json!("Reuniones"));
        data.insert("contenido".into(), json!(""));
        notes::create(&data)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| match e {
        notes::NoteError::Invalid(m) | notes::NoteError::Broken(m) => m,
        notes::NoteError::Missing => "La nota de la reunión se borró.".into(),
    })?;
    let mut sources: Vec<&'static str> = vec![PC];
    if mic {
        sources.push(MIC);
    }
    let session = Arc::new(Session {
        titulo: title,
        nota_id: py_str(note.get("id")),
        inicio: now_secs(),
        mic,
        stop: AtomicBool::new(false),
        inner: Mutex::new(Inner {
            fase: "escuchando".into(),
            nivel: 0.0,
            niveles: vec![(PC, 0.0), (MIC, 0.0)],
            buffers: sources.iter().map(|s| (*s, Vec::new())).collect(),
            puntos: Vec::new(),
            tramos: Vec::new(),
            error: String::new(),
            fin: None,
        }),
        captures: Mutex::new(Vec::new()),
    });
    {
        let mut current = SESSION.lock();
        if current.is_some() {
            return Err("Ya estoy tomando nota de una reunión. Detenla antes de empezar otra.".into());
        }
        *current = Some(session.clone());
    }
    save(&session, "").await;
    for source in sources {
        let s = session.clone();
        match std::thread::Builder::new().name(format!("reunion-{source}")).spawn(move || capture::run(source, s)) {
            Ok(h) => session.captures.lock().push(h),
            Err(e) => session.inner.lock().error = format!("No pude escuchar: {e}"),
        }
    }
    tokio::spawn(worker(session.clone()));
    Ok(session_state(&session))
}

/// Deja de escuchar; el resumen se escribe en segundo plano.
pub fn stop() -> Option<Value> {
    let current = SESSION.lock().clone()?;
    current.stop.store(true, Ordering::SeqCst);
    current.inner.lock().fase = "resumiendo".into();
    Some(json!({"titulo": current.titulo, "nota": current.nota_id}))
}

async fn reunion_tool(args: &Value) -> Value {
    let action = {
        let a = py_str(args.get("accion")).trim().to_lowercase();
        if a.is_empty() { "estado".to_string() } else { a }
    };
    match action.as_str() {
        "iniciar" => {
            let mic = args.get("microfono") != Some(&Value::Bool(false));
            match start(&py_str(args.get("titulo")), mic).await {
                Ok(item) => json!({
                    "ok": true,
                    "texto": format!(
                        "Empecé a tomar nota de «{}» escuchando el audio del PC{}. Voy anotando lo importante en la carpeta Reuniones de Notas. Mientras tanto no respondo a mi nombre ni hablo, para no interrumpir. Para terminar, la persona toca el botón rojo de la isla o Terminar en Ajustes, Notas. Díselo en una frase y cuelga la llamada.",
                        py_str(item.get("titulo")),
                        if notes::opt_truthy(item.get("microfono")) { " y el micrófono" } else { "" }
                    ),
                    "nota": item["nota"],
                }),
                Err(e) => json!({"ok": false, "texto": e}),
            }
        }
        "detener" => match stop() {
            None => json!({"ok": true, "texto": "No estaba tomando nota de ninguna reunión."}),
            Some(last) => json!({
                "ok": true,
                "texto": format!("Dejé de escuchar. Estoy terminando el resumen de «{}» en Notas; queda listo en unos segundos.", py_str(last.get("titulo"))),
                "nota": last["nota"],
            }),
        },
        _ => {
            let current = state();
            if current.is_null() {
                return json!({"ok": true, "texto": "No estoy tomando nota de ninguna reunión."});
            }
            let minutes = (as_f64(current.get("transcurrido")).unwrap_or(0.0) / 60.0).floor() as i64;
            let last = py_str(current.get("ultimo"));
            json!({
                "ok": true,
                "texto": format!(
                    "Tomando nota de «{}» hace {minutes} min; llevo {} puntos importantes. Último: {}",
                    py_str(current.get("titulo")),
                    current["puntos"],
                    if last.is_empty() { "(nada aún)".to_string() } else { last }
                ),
            })
        }
    }
}

/// Cuelga la llamada para no interrumpir la reunión (como `hang_up_for_meeting` del escritorio).
fn hang_up_for_meeting() {
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        for _ in 0..16 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if !super::island::call_live() {
                return;
            }
            if !["talking", "thinking", "working"].contains(&super::island::island_pose().as_str()) {
                break;
            }
        }
        if active() {
            events::emit(DesktopEvent::EvalMain("window.__lunaCancelar && window.__lunaCancelar()".into()));
        }
    });
}

/// `_meeting_tool`. `asked = true` cuando la pide el asistente (exige `confirmado`).
pub async fn meeting_tool(args: &Value, asked: bool) -> Value {
    let starting = py_str(args.get("accion")).to_lowercase() == "iniciar";
    if asked && starting && args.get("confirmado") != Some(&Value::Bool(true)) && !active() {
        return json!({
            "ok": false,
            "texto": "Todavía no inicies. Pregúntale una sola vez: ¿lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti? Si dice nota normal, usa gestionar_notas. Si dice reunión, llama iniciar con confirmado true. Si dice que aprendas, llama guardar_memoria y no crees una nota.",
        });
    }
    let found = reunion_tool(args).await;
    if starting && notes::opt_truthy(found.get("ok")) {
        hang_up_for_meeting();
    }
    found
}

/// Herramienta `tomar_nota_reunion`.
pub async fn tool(args: &serde_json::Value) -> serde_json::Value {
    meeting_tool(args, true).await
}

// ---------------------------------------------------------------- rutas

async fn get_reunion() -> Json<Value> {
    Json(json!({ "reunion": state() }))
}

async fn post_reunion(body: Bytes) -> ApiResult<Json<Value>> {
    let body = body_map(&body)?;
    if !body.get("accion").map(|v| v.is_string()).unwrap_or(false) {
        return Err(ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, "Falta la acción."));
    }
    let args: Map<String, Value> = body.into_iter().filter(|(k, v)| ["accion", "titulo", "microfono"].contains(&k.as_str()) && !v.is_null()).collect();
    let found = meeting_tool(&Value::Object(args), false).await;
    if !notes::opt_truthy(found.get("ok")) {
        let msg = py_str(found.get("texto"));
        return Err(ApiError::bad(if msg.is_empty() { "No pude.".to_string() } else { msg }));
    }
    Ok(Json(json!({"ok": true, "texto": found.get("texto").cloned().unwrap_or(Value::Null), "reunion": state()})))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/api/reunion", get(get_reunion).post(post_reunion))
}

pub fn on_startup(_state: AppState) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling() {
        let mut r = Resampler::new(48_000);
        let mut out = Vec::new();
        for i in 0..48_000 {
            r.push(if i % 2 == 0 { 0.5 } else { 0.5 }, &mut out);
        }
        assert_eq!(out.len(), 16_000);
        assert!((out[100] - 0.5).abs() < 1e-6);
        let mut r = Resampler::new(8_000);
        let mut out = Vec::new();
        for _ in 0..8_000 {
            r.push(0.25, &mut out);
        }
        assert_eq!(out.len(), 16_000);
    }

    #[test]
    fn wav_header() {
        let data = wav(&[0.0, 0.5, -0.5, 2.0]);
        assert_eq!(&data[..4], b"RIFF");
        assert_eq!(data.len(), 44 + 8);
    }

    #[test]
    fn points() {
        assert_eq!(point_lines("- uno\nNADA\n  - dos\n-tres"), vec!["uno", "dos"]);
    }

    #[test]
    fn rendering() {
        let s = Session {
            titulo: "R".into(),
            nota_id: "x".into(),
            inicio: 0.0,
            mic: false,
            stop: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                fase: "escuchando".into(),
                nivel: 0.0,
                niveles: vec![],
                buffers: vec![],
                puntos: vec![("10:00".into(), "a < b".into())],
                tramos: vec![],
                error: String::new(),
                fin: None,
            }),
            captures: Mutex::new(vec![]),
        };
        let html = render(&s, "");
        assert!(html.contains("<li><span class=\"hora\">10:00</span> a &lt; b</li>"));
        assert!(html.contains("Todavía no hay audio con voz."));
        // La nota conserva las clases permitidas al limpiarse.
        assert_eq!(notes::sanitize(&html), html);
    }
}
