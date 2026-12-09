//! Voz del sistema, el último recurso cuando no hay voz local ni en la nube:
//! - Windows: System.Speech (SAPI) en un PowerShell que queda abierto (sin ventana);
//! - macOS: `say` a un archivo WAVE (o AIFF si esa versión no acepta WAVE);
//! - Linux: `pico2wave` si está y conoce el idioma; si no, `espeak-ng` / `espeak`.

use super::wav::{self, Clip};
use anyhow::{bail, Context, Result};
use std::path::PathBuf;

fn temp_path(ext: &str) -> PathBuf {
    std::env::temp_dir().join(format!("dino-voz-{}.{ext}", uuid::Uuid::new_v4().simple()))
}

/// Sintetiza `text` con la voz del sistema. `lang`: es | en | hi. `male`: prefiere voz de hombre.
pub fn synthesize(text: &str, lang: &str, male: bool) -> Result<Clip> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Clip { rate: 22050, pcm: Vec::new() });
    }
    let clip = imp::synthesize(text, lang, male)?;
    Ok(Clip { rate: clip.rate, pcm: wav::trim_pcm(&clip.pcm, clip.rate) })
}

/// Abre la voz del sistema de antemano (en Windows arranca el PowerShell).
pub fn warm() {
    #[cfg(windows)]
    {
        let _ = imp::ensure_worker();
    }
}

/// Corta la voz del sistema si está a medias (Windows: reinicia el proceso).
pub fn stop() {
    #[cfg(windows)]
    imp::reset_if_busy();
}

#[cfg(windows)]
mod imp {
    use super::*;
    use base64::Engine;
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Lee peticiones por stdin (base64) y responde "OK" o "ERR …" por cada una.
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = @($s.GetInstalledVoices() | Where-Object { $_.Enabled })
[Console]::Out.WriteLine('LISTO'); [Console]::Out.Flush()
while ($true) {
  $line = [Console]::In.ReadLine()
  if ($line -eq $null) { break }
  try {
    $p = $line.Split(' ')
    $dec = { param($b) [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b)) }
    $out = & $dec $p[0]; $lang = & $dec $p[1]; $gender = & $dec $p[2]; $text = & $dec $p[3]
    $pick = @($voices | Where-Object { $_.VoiceInfo.Culture.Name -like "$lang*" })
    $g = @($pick | Where-Object { $_.VoiceInfo.Gender.ToString() -eq $gender })
    if ($g.Count -gt 0) { $pick = $g }
    if ($pick.Count -gt 0) { $s.SelectVoice($pick[0].VoiceInfo.Name) }
    $s.SetOutputToWaveFile($out)
    $s.Speak($text)
    $s.SetOutputToNull()
    [Console]::Out.WriteLine('OK')
  } catch {
    try { $s.SetOutputToNull() } catch {}
    [Console]::Out.WriteLine('ERR ' + ($_.Exception.Message -replace '\s+', ' '))
  }
  [Console]::Out.Flush()
}
"#;

    struct Worker {
        child: Child,
        stdin: ChildStdin,
        stdout: BufReader<ChildStdout>,
    }

    static WORKER: Lazy<Mutex<Option<Worker>>> = Lazy::new(|| Mutex::new(None));
    static BUSY: AtomicBool = AtomicBool::new(false);

    fn spawn() -> Result<Worker> {
        let encoded = {
            let utf16: Vec<u8> = SCRIPT.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            base64::engine::general_purpose::STANDARD.encode(utf16)
        };
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("no pude abrir la voz de Windows")?;
        let stdin = child.stdin.take().context("sin stdin")?;
        let mut stdout = BufReader::new(child.stdout.take().context("sin stdout")?);
        let mut line = String::new();
        stdout.read_line(&mut line)?;
        if !line.trim().ends_with("LISTO") {
            let _ = child.kill();
            bail!("la voz de Windows no arrancó");
        }
        Ok(Worker { child, stdin, stdout })
    }

    pub fn ensure_worker() -> Result<()> {
        let mut guard = WORKER.lock();
        if guard.is_none() {
            *guard = Some(spawn()?);
        }
        Ok(())
    }

    pub fn reset_if_busy() {
        if BUSY.load(Ordering::Relaxed) {
            if let Some(mut w) = WORKER.try_lock().and_then(|mut g| g.take()) {
                let _ = w.child.kill();
            }
        }
    }

    pub fn synthesize(text: &str, lang: &str, male: bool) -> Result<Clip> {
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s.as_bytes());
        let out = temp_path("wav");
        let line = format!(
            "{} {} {} {}\n",
            b64(&out.to_string_lossy()),
            b64(if lang.is_empty() { "es" } else { lang }),
            b64(if male { "Male" } else { "Female" }),
            b64(text)
        );
        let mut guard = WORKER.lock();
        for attempt in 0..2 {
            if guard.is_none() {
                *guard = Some(spawn()?);
            }
            let w = guard.as_mut().expect("worker");
            BUSY.store(true, Ordering::Relaxed);
            let mut reply = String::new();
            let ok = w.stdin.write_all(line.as_bytes()).and_then(|_| w.stdin.flush()).is_ok() && w.stdout.read_line(&mut reply).map(|n| n > 0).unwrap_or(false);
            BUSY.store(false, Ordering::Relaxed);
            if !ok {
                if let Some(mut dead) = guard.take() {
                    let _ = dead.child.kill();
                }
                if attempt == 0 {
                    continue;
                }
                bail!("la voz de Windows se cerró");
            }
            let reply = reply.trim();
            if reply != "OK" {
                let _ = std::fs::remove_file(&out);
                bail!("voz de Windows: {}", reply.trim_start_matches("ERR ").trim());
            }
            break;
        }
        drop(guard);
        let data = std::fs::read(&out);
        let _ = std::fs::remove_file(&out);
        wav::parse_wav(&data?)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::process::Command;

    /// Voces de `say -v ?`: (nombre, idioma).
    static VOICES: Lazy<Mutex<Option<Vec<(String, String)>>>> = Lazy::new(|| Mutex::new(None));

    fn voice_for(lang: &str) -> Option<String> {
        let mut guard = VOICES.lock();
        if guard.is_none() {
            let list = Command::new("say")
                .args(["-v", "?"])
                .output()
                .ok()
                .map(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .filter_map(|l| {
                            let before = l.split('#').next()?.trim_end();
                            let (name, code) = before.rsplit_once(char::is_whitespace)?;
                            Some((name.trim().to_string(), code.trim().to_string()))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            *guard = Some(list);
        }
        let prefix = format!("{}_", if lang.is_empty() { "es" } else { lang });
        guard.as_ref()?.iter().find(|(_, code)| code.starts_with(&prefix)).map(|(n, _)| n.clone())
    }

    pub fn synthesize(text: &str, lang: &str, _male: bool) -> Result<Clip> {
        let input = temp_path("txt");
        std::fs::write(&input, text)?;
        let voice = voice_for(lang);
        let run = |out: &PathBuf, wave: bool| -> Result<Vec<u8>> {
            let mut cmd = Command::new("say");
            if let Some(v) = &voice {
                cmd.args(["-v", v]);
            }
            cmd.arg("-o").arg(out);
            if wave {
                cmd.args(["--file-format=WAVE", "--data-format=LEI16@22050"]);
            } else {
                cmd.args(["--data-format=LEI16@22050"]);
            }
            cmd.arg("-f").arg(&input);
            let status = cmd.status().context("no pude usar `say`")?;
            let data = std::fs::read(out);
            let _ = std::fs::remove_file(out);
            if !status.success() {
                bail!("`say` falló");
            }
            Ok(data?)
        };
        let wav_out = temp_path("wav");
        let result = match run(&wav_out, true) {
            Ok(d) => wav::parse_wav(&d),
            Err(_) => run(&temp_path("aiff"), false).and_then(|d| wav::parse_aiff(&d)),
        };
        let _ = std::fs::remove_file(&input);
        result
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use super::*;
    use std::process::Command;

    fn has(cmd: &str) -> bool {
        std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file()))
            .unwrap_or(false)
    }

    pub fn synthesize(text: &str, lang: &str, male: bool) -> Result<Clip> {
        let out = temp_path("wav");
        let lang = if lang.is_empty() { "es" } else { lang };
        let pico = match lang {
            "es" => Some("es-ES"),
            "en" => Some("en-US"),
            "fr" => Some("fr-FR"),
            "de" => Some("de-DE"),
            "it" => Some("it-IT"),
            _ => None,
        };
        let status = if let (Some(code), true) = (pico, has("pico2wave")) {
            Command::new("pico2wave").args(["-l", code, "-w"]).arg(&out).arg(text).status()
        } else {
            let bin = if has("espeak-ng") { "espeak-ng" } else if has("espeak") { "espeak" } else { bail!("no hay voz del sistema (instala espeak-ng)") };
            let voice = if male { lang.to_string() } else { format!("{lang}+f3") };
            Command::new(bin).args(["-v", &voice, "-w"]).arg(&out).arg("--").arg(text).status()
        }
        .context("no pude usar la voz del sistema")?;
        let data = std::fs::read(&out);
        let _ = std::fs::remove_file(&out);
        if !status.success() {
            bail!("la voz del sistema falló");
        }
        wav::parse_wav(&data?)
    }
}
