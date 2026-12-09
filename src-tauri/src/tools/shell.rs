//! Terminal del asistente: PowerShell en Windows, zsh en macOS, bash en Linux.
//! Cada llamada es un proceso nuevo; se sigue por sesión para poder pararlo (`stop_jobs`).

use once_cell::sync::Lazy;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

pub const COMMAND_TIMEOUT: u64 = 120;
pub const MAX_OUTPUT: usize = 24_000;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static JOBS: Lazy<Mutex<HashMap<String, Vec<u32>>>> = Lazy::new(|| Mutex::new(HashMap::new()));
static STOPPED: Lazy<Mutex<HashSet<u32>>> = Lazy::new(|| Mutex::new(HashSet::new()));

pub fn result(ok: bool, exit_code: i64, stdout: &str, stderr: &str, cwd: &str, truncated: bool) -> Value {
    json!({"ok": ok, "exit_code": exit_code, "stdout": stdout, "stderr": stderr, "cwd": cwd, "truncated": truncated})
}

// ---------------------------------------------------------------- texto de salida

const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—',
    '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

pub fn decode_cp1252(data: &[u8]) -> String {
    data.iter()
        .map(|&b| if (0x80..0xA0).contains(&b) { CP1252_HIGH[(b - 0x80) as usize] } else { b as char })
        .collect()
}

/// UTF-8; si sale con más de dos caracteres rotos, se lee como cp1252 (consola de Windows).
pub fn decode_output(data: &[u8]) -> String {
    if data.is_empty() {
        return String::new();
    }
    let as_utf8 = String::from_utf8_lossy(data);
    if as_utf8.matches('\u{fffd}').count() > 2 {
        return decode_cp1252(data);
    }
    as_utf8.into_owned()
}

/// Quita el ruido CLIXML que PowerShell mete en stderr.
pub fn strip_noise(text: &str) -> String {
    let marker = text.find("#< CLIXML").or_else(|| text.find("<Objs Version="));
    let text = match marker {
        Some(i) => &text[..i],
        None => text,
    };
    text.trim().to_string()
}

pub fn clip(text: &str) -> (String, bool) {
    let cleaned = strip_noise(&text.replace("\r\n", "\n"));
    if cleaned.chars().count() <= MAX_OUTPUT {
        return (cleaned, false);
    }
    let mut cut: String = cleaned.chars().take(MAX_OUTPUT).collect();
    cut.push_str("\n…[salida recortada]");
    (cut, true)
}

// ---------------------------------------------------------------- rutas

/// `os.path.expandvars`: $VAR, ${VAR} y, en Windows, %VAR%. Las que no existen se dejan igual.
pub fn expand_vars(text: &str) -> String {
    static DOLLAR: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"\$(\w+)|\$\{([^}]*)\}").unwrap());
    let out = DOLLAR
        .replace_all(text, |c: &regex::Captures| {
            let name = c.get(1).or_else(|| c.get(2)).map(|m| m.as_str()).unwrap_or("");
            std::env::var(name).unwrap_or_else(|_| c[0].to_string())
        })
        .into_owned();
    #[cfg(windows)]
    {
        static PCT: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new(r"%([^%]+)%").unwrap());
        return PCT
            .replace_all(&out, |c: &regex::Captures| std::env::var(&c[1]).unwrap_or_else(|_| c[0].to_string()))
            .into_owned();
    }
    #[allow(unreachable_code)]
    out
}

/// `os.path.expanduser` para "~" al principio.
pub fn expand_user(text: &str) -> String {
    if text == "~" {
        return crate::paths::home().to_string_lossy().into_owned();
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        return crate::paths::home().join(rest).to_string_lossy().into_owned();
    }
    text.to_string()
}

/// Normaliza sin tocar el disco (como `os.path.abspath`).
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let at_root = matches!(out.components().next_back(), None | Some(Component::RootDir) | Some(Component::Prefix(_)));
                if !at_root {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn absolute(path: &Path, base: &str) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let base = if base.trim().is_empty() { crate::paths::home() } else { PathBuf::from(base) };
        base.join(path)
    };
    normalize(&joined)
}

pub fn resolve_cwd(raw: &str, current: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return current.to_string();
    }
    let expanded = expand_vars(&expand_user(raw.trim_matches('"')));
    absolute(Path::new(&expanded), current).to_string_lossy().into_owned()
}

// ---------------------------------------------------------------- procesos

fn track_job(session_id: &str, pid: u32) {
    if session_id.is_empty() || pid == 0 {
        return;
    }
    JOBS.lock().entry(session_id.to_string()).or_default().push(pid);
}

fn forget_job(session_id: &str, pid: u32) {
    let mut jobs = JOBS.lock();
    if let Some(list) = jobs.get_mut(session_id) {
        list.retain(|p| *p != pid);
        if list.is_empty() {
            jobs.remove(session_id);
        }
    }
}

/// Mata el proceso y todo lo que lanzó.
pub fn kill_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(unix)]
    {
        // El proceso corre en su propio grupo (process_group(0)): se mata el grupo entero.
        for target in [format!("-{pid}"), pid.to_string()] {
            let _ = std::process::Command::new("kill")
                .args(["-9", &target])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn kill_process(pid: u32) {
    if pid != 0 {
        STOPPED.lock().insert(pid);
    }
    kill_tree(pid);
}

/// Para todo lo que corre en esa sesión y suelta el mouse. Devuelve cuántos procesos paró.
pub fn stop_jobs(session_id: &str) -> usize {
    if session_id.is_empty() {
        return 0;
    }
    let listed = JOBS.lock().remove(session_id).unwrap_or_default();
    for pid in &listed {
        STOPPED.lock().insert(*pid);
    }
    if !listed.is_empty() {
        let pids = listed.clone();
        std::thread::spawn(move || pids.into_iter().for_each(kill_process));
    }
    super::screen::parar();
    listed.len()
}

#[cfg(windows)]
fn build_command(command: &str) -> tokio::process::Command {
    use base64::Engine;
    let script = format!(
        "$ProgressPreference = 'SilentlyContinue'\n$InformationPreference = 'SilentlyContinue'\n[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n$OutputEncoding = [System.Text.Encoding]::UTF8\n{command}\n"
    );
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let mut cmd = tokio::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(unix)]
fn unix_env(cmd: &mut tokio::process::Command) {
    if std::env::var_os("LANG").is_none() {
        cmd.env("LANG", if cfg!(target_os = "macos") { "es_ES.UTF-8" } else { "C.UTF-8" });
    }
    // Una app abierta desde el Finder / el menú hereda un PATH mínimo: se suman las rutas habituales.
    let current = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let mut parts: Vec<String> = Vec::new();
    let extra_front: &[&str] = if cfg!(target_os = "macos") { &["/opt/homebrew/bin", "/usr/local/bin"] } else { &["/usr/local/bin"] };
    for p in extra_front.iter().map(|s| s.to_string()).chain(current.split(':').map(String::from)).chain(["/usr/sbin".into(), "/sbin".into()]) {
        if !p.is_empty() && !parts.contains(&p) {
            parts.push(p);
        }
    }
    cmd.env("PATH", parts.join(":"));
    cmd.process_group(0);
}

#[cfg(target_os = "macos")]
fn build_command(command: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("/bin/zsh");
    cmd.args(["-lc", command]);
    unix_env(&mut cmd);
    cmd
}

#[cfg(all(unix, not(target_os = "macos")))]
fn build_command(command: &str) -> tokio::process::Command {
    let shell = if Path::new("/bin/bash").exists() { "/bin/bash" } else { "/bin/sh" };
    let mut cmd = tokio::process::Command::new(shell);
    cmd.args(["-lc", command]);
    unix_env(&mut cmd);
    cmd
}

#[cfg(windows)]
const OPEN_FAIL: &str = "No pude abrir PowerShell";
#[cfg(not(windows))]
const OPEN_FAIL: &str = "No pude abrir la terminal";

/// Corre un script en la terminal del sistema y devuelve
/// `{"ok","exit_code","stdout","stderr","cwd","truncated"}` como la versión Python.
pub async fn run_shell(command: &str, cwd: &str, session_id: &str) -> Value {
    let mut cmd = build_command(command);
    cmd.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return result(false, 1, "", &format!("{OPEN_FAIL}: {e}"), cwd, false),
    };
    let pid = child.id().unwrap_or(0);
    track_job(session_id, pid);
    let waited = tokio::time::timeout(Duration::from_secs(COMMAND_TIMEOUT), child.wait_with_output()).await;
    let timed_out = waited.is_err();
    if timed_out {
        // El futuro soltó al hijo (kill_on_drop); además se mata el árbol completo.
        let _ = tokio::task::spawn_blocking(move || kill_process(pid)).await;
    }
    let stopped = STOPPED.lock().remove(&pid);
    forget_job(session_id, pid);
    if stopped {
        return result(false, 130, "", "Lo paraste.", cwd, false);
    }
    if timed_out {
        return result(false, 124, "", &format!("El comando superó {COMMAND_TIMEOUT} segundos y se detuvo."), cwd, false);
    }
    let output = match waited {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return result(false, 1, "", &format!("{OPEN_FAIL}: {e}"), cwd, false),
        Err(_) => unreachable!(),
    };
    let (stdout, cut_out) = clip(&decode_output(&output.stdout));
    let (stderr, cut_err) = clip(&decode_output(&output.stderr));
    let code = output.status.code().map(|c| c as i64).unwrap_or(1);
    result(output.status.success(), code, &stdout, &stderr, cwd, cut_out || cut_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_and_clip() {
        assert_eq!(decode_output("hola ñ".as_bytes()), "hola ñ");
        assert_eq!(decode_output(&[0x61, 0xf1, 0xe9, 0xe1, 0x80]), "añéá€");
        assert_eq!(strip_noise("ok\n#< CLIXML\n<Objs>"), "ok");
        let long = "x".repeat(MAX_OUTPUT + 5);
        let (c, cut) = clip(&long);
        assert!(cut && c.ends_with("…[salida recortada]"));
    }

    #[test]
    fn cwd_resolution() {
        let base = if cfg!(windows) { "C:\\Users\\a" } else { "/home/a" };
        assert_eq!(resolve_cwd("", base), base);
        let up = resolve_cwd("..", base);
        assert_eq!(up, if cfg!(windows) { "C:\\Users" } else { "/home" });
        let sub = resolve_cwd("\"docs\"", base);
        assert!(sub.ends_with("docs"));
    }

    #[tokio::test]
    async fn runs_shell() {
        let cwd = std::env::temp_dir().to_string_lossy().to_string();
        let r = run_shell("echo hola", &cwd, "test").await;
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["stdout"], "hola");
        let r = run_shell("exit 3", &cwd, "test").await;
        assert_eq!(r["exit_code"], 3);
    }
}
