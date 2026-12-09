//! El que habla: recibe trozos numerados (`orden`) de una conversación (`epoca`), los sintetiza
//! uno detrás de otro mientras suena el anterior y los reproduce en orden con rodio, guardando el
//! volumen de cada trozo para mover la boca (`/api/hablando`). Port de `Speaker` de server.py.

use super::synth::{self, Source};
use super::text;
use super::wav::{self, Clip, MOUTH_STEP};
use once_cell::sync::Lazy;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    epoch: i64,
    next: i64,
    ready: HashMap<i64, (i64, Option<Clip>)>,
    pending: i64,
    playing: bool,
    clip: u64,
    clip_start: Option<Instant>,
    levels: Vec<f64>,
}

pub struct Speaker {
    st: Mutex<State>,
    cv: Condvar,
    /// Una síntesis a la vez (la siguiente frase se prepara mientras suena la anterior).
    slots: Arc<tokio::sync::Semaphore>,
}

static SPEAKER: Lazy<&'static Speaker> = Lazy::new(|| {
    let sp: &'static Speaker = Box::leak(Box::new(Speaker {
        st: Mutex::new(State::default()),
        cv: Condvar::new(),
        slots: Arc::new(tokio::sync::Semaphore::new(1)),
    }));
    std::thread::Builder::new().name("voz-salida".into()).spawn(move || sp.run()).expect("hilo de voz");
    sp
});

pub fn speaker() -> &'static Speaker {
    &SPEAKER
}

impl Speaker {
    pub fn speaking(&self) -> bool {
        let st = self.st.lock();
        st.playing || st.pending > 0
    }

    /// Estado de la boca para `/api/hablando?clip=`.
    pub fn mouth(&self, clip: u64) -> Value {
        let st = self.st.lock();
        let mut out = json!({ "hablando": st.playing || st.pending > 0 });
        if st.playing && !st.levels.is_empty() {
            if let Some(start) = st.clip_start {
                out["clip"] = json!(st.clip);
                out["pos"] = json!((start.elapsed().as_secs_f64() * 1000.0).round() / 1000.0);
                out["paso"] = json!(MOUTH_STEP);
                if clip != st.clip {
                    out["niveles"] = json!(st.levels);
                }
            }
        }
        out
    }

    /// Calla todo lo de la conversación `epoca` (y anteriores).
    pub fn stop(&self, epoca: i64) {
        let mut st = self.st.lock();
        if st.epoch > epoca {
            return;
        }
        st.epoch = epoca + 1;
        st.ready.clear();
        st.next = 0;
        st.pending = 0;
        self.cv.notify_all();
    }

    pub fn silence(&self) {
        let epoch = self.st.lock().epoch;
        self.stop(epoch);
        super::system::stop();
    }

    /// Empieza una conversación nueva con este texto (corta lo que estuviera sonando).
    pub fn announce(&self, text: &str, source: Source) -> i64 {
        let epoca = self.st.lock().epoch + 1;
        self.say(text, 0, epoca, source);
        epoca
    }

    /// Encola una frase al final de lo que se está diciendo.
    pub fn utter(&self, text: &str, source: Source) {
        let (epoca, orden) = {
            let st = self.st.lock();
            (st.epoch, st.next + st.pending)
        };
        self.say(text, orden, epoca, source);
    }

    /// Lee un texto largo: lo parte en frases y las encola (la primera corta lo anterior si `fresh`).
    pub fn speak_long(&self, text: &str, source: Source, fresh: bool) {
        let plain = text::speech_plain(text);
        let parts = text::split_sentences(&plain, 180);
        for (i, part) in parts.iter().enumerate() {
            if i == 0 && fresh {
                self.announce(part, source.clone());
            } else {
                self.utter(part, source.clone());
            }
        }
    }

    /// Reproduce un audio ya sintetizado, cortando lo anterior (prueba de voces).
    pub fn play_now(&self, clip: Clip) -> i64 {
        let mut st = self.st.lock();
        let epoca = st.epoch + 1;
        st.epoch = epoca;
        st.ready.clear();
        st.next = 0;
        st.pending = 1;
        st.ready.insert(0, (epoca, Some(clip)));
        self.cv.notify_all();
        epoca
    }

    pub fn say(&self, text: &str, orden: i64, epoca: i64, source: Source) {
        let phrase = text::spoken_text(text);
        {
            let mut st = self.st.lock();
            if epoca < st.epoch {
                return;
            }
            if epoca > st.epoch {
                st.epoch = epoca;
                st.ready.clear();
                st.next = 0;
                st.pending = 0;
                self.cv.notify_all();
            }
            st.pending += 1;
            if phrase.is_empty() {
                st.ready.insert(orden, (epoca, None));
                self.cv.notify_all();
                return;
            }
        }
        let slots = self.slots.clone();
        let job = async move {
            let sp = speaker();
            let permit = slots.acquire_owned().await;
            let mut clip = None;
            if sp.st.lock().epoch == epoca {
                let started = Instant::now();
                match synth::synthesize(&phrase, &source).await {
                    Ok(c) if !c.is_empty() => {
                        tracing::info!("voz {:.1}s: {phrase}", started.elapsed().as_secs_f64());
                        clip = Some(c);
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("voz error: {e}"),
                }
            }
            drop(permit);
            let mut st = sp.st.lock();
            if st.epoch != epoca {
                return;
            }
            st.ready.insert(orden, (epoca, clip));
            sp.cv.notify_all();
        };
        match tokio::runtime::Handle::try_current() {
            Ok(h) => {
                h.spawn(job);
            }
            Err(_) => match super::runtime() {
                Some(h) => {
                    h.spawn(job);
                }
                None => {
                    // Sin runtime (no debería pasar): se descarta este trozo para no bloquear la cola.
                    let mut st = self.st.lock();
                    st.ready.insert(orden, (epoca, None));
                    self.cv.notify_all();
                }
            },
        }
    }

    fn run(&'static self) {
        let mut out: Option<rodio::OutputStream> = None;
        let mut last_play = Instant::now();
        loop {
            let (epoca, clip) = {
                let mut st = self.st.lock();
                loop {
                    let next = st.next;
                    if let Some(item) = st.ready.remove(&next) {
                        st.next += 1;
                        break item;
                    }
                    self.cv.wait(&mut st);
                }
            };
            let live = {
                let mut st = self.st.lock();
                let live = clip.is_some() && epoca == st.epoch;
                st.playing = live;
                if !live && epoca == st.epoch {
                    st.pending = (st.pending - 1).max(0);
                }
                live
            };
            if !live {
                continue;
            }
            // El dispositivo predeterminado puede haber cambiado: se reabre tras un rato sin hablar.
            if last_play.elapsed() > Duration::from_secs(45) {
                out = None;
            }
            self.play(&mut out, clip.expect("clip"), epoca);
            last_play = Instant::now();
            let mut st = self.st.lock();
            st.playing = false;
            st.levels.clear();
            if epoca == st.epoch {
                st.pending = (st.pending - 1).max(0);
            }
        }
    }

    fn play(&self, out: &mut Option<rodio::OutputStream>, clip: Clip, epoca: i64) {
        let (seconds, levels) = wav::levels(&clip);
        if out.is_none() {
            match rodio::OutputStreamBuilder::open_default_stream() {
                Ok(mut s) => {
                    s.log_on_drop(false);
                    *out = Some(s);
                }
                Err(e) => {
                    tracing::warn!("voz salida: {e}");
                    return;
                }
            }
        }
        let Some(stream) = out.as_ref() else { return };
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.append(rodio::buffer::SamplesBuffer::new(1, clip.rate.max(1), clip.to_f32()));
        {
            let mut st = self.st.lock();
            st.clip += 1;
            st.clip_start = Some(Instant::now());
            st.levels = levels;
        }
        let deadline = Instant::now() + Duration::from_secs_f64(seconds.max(0.2) + 3.0);
        loop {
            if self.st.lock().epoch != epoca {
                sink.stop();
                return;
            }
            if sink.empty() || Instant::now() > deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}
