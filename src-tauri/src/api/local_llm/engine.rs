//! Motor llama.cpp (`llama-server`): descarga la versión correcta para cada sistema, la arranca
//! oculta en un puerto libre de 127.0.0.1 y la sirve como API compatible con OpenAI.
//! Port de `motor_local.py` (Windows y macOS) ampliado a Linux y ARM.

use crate::download::{self, Control, Outcome};
use crate::paths;
use anyhow::{anyhow, bail, Result};
use once_cell::sync::{Lazy, OnceCell};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Versión fijada de llama.cpp (los nombres de los paquetes se comprobaron en GitHub).
pub const ENGINE_TAG: &str = "b13095";
/// Contexto del cerebro (igual que en Python).
pub const CONTEXT: u32 = 16384;
/// Contexto del oído (Qwen3-ASR).
pub const EAR_CONTEXT: u32 = 4096;

/// Un paquete de llama.cpp publicado en la release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// Parte final del nombre: `llama-<tag>-bin-<suffix>`.
    pub suffix: &'static str,
    pub bytes: u64,
    /// ¿Trae aceleración por GPU (Vulkan / Metal)?
    pub gpu: bool,
}

impl Asset {
    pub fn file_name(&self) -> String {
        format!("llama-{ENGINE_TAG}-bin-{}", self.suffix)
    }
    pub fn url(&self) -> String {
        format!("https://github.com/ggml-org/llama.cpp/releases/download/{ENGINE_TAG}/{}", self.file_name())
    }
}

const WIN_VULKAN_X64: Asset = Asset { suffix: "win-vulkan-x64.zip", bytes: 38_728_938, gpu: true };
const WIN_CPU_X64: Asset = Asset { suffix: "win-cpu-x64.zip", bytes: 25_645_111, gpu: false };
const WIN_CPU_ARM64: Asset = Asset { suffix: "win-cpu-arm64.zip", bytes: 13_574_263, gpu: false };
const MAC_ARM64: Asset = Asset { suffix: "macos-arm64.tar.gz", bytes: 17_239_380, gpu: true };
const MAC_X64: Asset = Asset { suffix: "macos-x64.tar.gz", bytes: 12_819_705, gpu: true };
const LINUX_VULKAN_X64: Asset = Asset { suffix: "ubuntu-vulkan-x64.tar.gz", bytes: 36_648_189, gpu: true };
const LINUX_X64: Asset = Asset { suffix: "ubuntu-x64.tar.gz", bytes: 23_835_501, gpu: false };
const LINUX_ARM64: Asset = Asset { suffix: "ubuntu-arm64.tar.gz", bytes: 19_374_087, gpu: false };

/// Paquetes posibles para este sistema, en orden de preferencia (el siguiente es el respaldo).
pub fn assets_for(os: &str, arch: &str, has_vulkan: bool) -> Vec<Asset> {
    let arm = matches!(arch, "aarch64" | "arm64");
    match os {
        "windows" if arm => vec![WIN_CPU_ARM64],
        "windows" => vec![WIN_VULKAN_X64, WIN_CPU_X64],
        "macos" if arm => vec![MAC_ARM64],
        "macos" => vec![MAC_X64],
        _ if arm => vec![LINUX_ARM64],
        _ if has_vulkan => vec![LINUX_VULKAN_X64, LINUX_X64],
        _ => vec![LINUX_X64],
    }
}

fn linux_has_vulkan() -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    [
        "/usr/lib/x86_64-linux-gnu/libvulkan.so.1",
        "/usr/lib64/libvulkan.so.1",
        "/usr/lib/libvulkan.so.1",
        "/lib/x86_64-linux-gnu/libvulkan.so.1",
    ]
    .iter()
    .any(|p| Path::new(p).is_file())
}

pub fn assets() -> Vec<Asset> {
    assets_for(std::env::consts::OS, std::env::consts::ARCH, linux_has_vulkan())
}

const EXE: &str = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
const LIB_EXT: &str = if cfg!(windows) {
    "dll"
} else if cfg!(target_os = "macos") {
    "dylib"
} else {
    "so"
};

pub fn engine_dir() -> PathBuf {
    paths::engines_dir().join(format!("llama-{ENGINE_TAG}"))
}
pub fn exe_path() -> PathBuf {
    engine_dir().join(EXE)
}
fn variant_path() -> PathBuf {
    engine_dir().join("variante.txt")
}
pub fn log_path(name: &str) -> PathBuf {
    paths::engines_dir().join(name)
}

/// Paquete instalado (si se sabe).
fn installed_asset() -> Option<Asset> {
    let text = std::fs::read_to_string(variant_path()).ok()?;
    assets().into_iter().find(|a| a.suffix == text.trim())
}

pub fn engine_installed() -> bool {
    let dir = engine_dir();
    if !dir.join(EXE).is_file() {
        return false;
    }
    std::fs::read_dir(&dir)
        .map(|it| {
            it.filter_map(|e| e.ok()).any(|e| {
                let name = e.file_name().to_string_lossy().to_lowercase();
                name.ends_with(&format!(".{LIB_EXT}")) || name.contains(&format!(".{LIB_EXT}."))
            })
        })
        .unwrap_or(false)
}

fn http() -> reqwest::Client {
    match crate::state::GLOBAL.get() {
        Some(s) => s.http().clone(),
        None => reqwest::Client::builder()
            .user_agent(concat!("Dino/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default(),
    }
}

/// Cliente para hablar con llama-server (sin proxy: siempre es 127.0.0.1).
pub static LOCAL_HTTP: Lazy<reqwest::Client> =
    Lazy::new(|| reqwest::Client::builder().no_proxy().build().unwrap_or_default());

/// Descarga `url` con un `Control`, cancelándola si `alive()` deja de ser cierto.
async fn fetch_watched(url: &str, dest: &Path, expected: Option<u64>, ctl: &Arc<Control>, alive: &(dyn Fn() -> bool + Sync)) -> Result<Outcome> {
    let client = http();
    let fut = download::fetch(&client, url, dest, expected, ctl);
    tokio::pin!(fut);
    loop {
        tokio::select! {
            res = &mut fut => return res,
            _ = tokio::time::sleep(Duration::from_millis(300)) => {
                if !alive() {
                    ctl.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
    }
}

/// Descarga y deja llama-server en `user/motor/llama-<tag>`. Devuelve `false` si se canceló.
pub async fn install_engine(asset: Asset, ctl: &Arc<Control>, alive: &(dyn Fn() -> bool + Sync)) -> Result<bool> {
    let root = paths::engines_dir();
    tokio::fs::create_dir_all(&root).await?;
    let archive = root.join(asset.file_name());
    match fetch_watched(&asset.url(), &archive, Some(asset.bytes), ctl, alive).await? {
        Outcome::Done => {}
        _ => {
            let _ = tokio::fs::remove_file(download::part_path(&archive)).await;
            return Ok(false);
        }
    }
    let target = engine_dir();
    let unpack = root.join(format!("llama-{ENGINE_TAG}.tmp"));
    let suffix = asset.suffix;
    tokio::task::spawn_blocking(move || -> Result<()> {
        let _ = std::fs::remove_dir_all(&unpack);
        let res = download::extract(&archive, &unpack);
        let _ = std::fs::remove_file(&archive);
        res?;
        let found = download::find_file(&unpack, EXE).ok_or_else(|| {
            let _ = std::fs::remove_dir_all(&unpack);
            anyhow!("motor-invalido")
        })?;
        let folder = found.parent().map(Path::to_path_buf).unwrap_or_else(|| unpack.clone());
        let _ = std::fs::remove_dir_all(&target);
        if std::fs::rename(&folder, &target).is_err() {
            copy_dir(&folder, &target)?;
        }
        let _ = std::fs::remove_dir_all(&unpack);
        if cfg!(unix) {
            for entry in std::fs::read_dir(&target)?.filter_map(|e| e.ok()) {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("llama-") || name.contains(&format!(".{LIB_EXT}")) {
                    download::make_executable(&entry.path());
                }
            }
        }
        std::fs::write(target.join("variante.txt"), suffix)?;
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("{e}"))??;
    Ok(true)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    for entry in walkdir::WalkDir::new(from).into_iter().filter_map(|e| e.ok()) {
        let rel = entry.path().strip_prefix(from)?;
        let dest = to.join(rel);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&dest)?;
        } else if entry.file_type().is_file() {
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::copy(entry.path(), &dest)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ runtime de Windows

#[cfg(windows)]
const RUNTIME_DLLS: &[&str] = &["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"];

/// ¿Están las DLL de Visual C++ que llama-server necesita? (fuera de Windows siempre sí).
pub fn runtime_installed() -> bool {
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let sys = Path::new(&root).join("System32");
        RUNTIME_DLLS.iter().all(|d| sys.join(d).is_file())
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Instala el runtime de Visual C++ en un PC nuevo (Windows). Devuelve si quedó instalado.
pub async fn install_runtime(ctl: &Arc<Control>, alive: &(dyn Fn() -> bool + Sync)) -> Result<bool> {
    if runtime_installed() {
        return Ok(true);
    }
    #[cfg(not(windows))]
    {
        let _ = (ctl, alive);
        Ok(true)
    }
    #[cfg(windows)]
    {
        let arch = if std::env::consts::ARCH == "aarch64" { "arm64" } else { "x64" };
        let url = format!("https://aka.ms/vs/17/release/vc_redist.{arch}.exe");
        let dest = std::env::temp_dir().join(format!("dino-vc_redist.{arch}.exe"));
        let _ = tokio::fs::remove_file(&dest).await;
        let _ = tokio::fs::remove_file(download::part_path(&dest)).await;
        match fetch_watched(&url, &dest, None, ctl, alive).await? {
            Outcome::Done => {}
            _ => {
                let _ = tokio::fs::remove_file(download::part_path(&dest)).await;
                return Ok(false);
            }
        }
        let mut cmd = tokio::process::Command::new(&dest);
        cmd.args(["/install", "/quiet", "/norestart"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn()?;
        let _ = tokio::time::timeout(Duration::from_secs(300), child.wait()).await;
        let _ = child.start_kill();
        let _ = tokio::fs::remove_file(&dest).await;
        Ok(runtime_installed())
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ------------------------------------------------------------------ procesos hijos

/// Un proceso hijo que se cierra al soltarlo.
struct Proc(Child);

impl Proc {
    fn alive(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if self.alive() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

/// Termina con gracia (SIGTERM en unix) y si no cierra en 4 s, lo mata. No bloquea a quien llama.
fn terminate(proc: Option<Proc>) {
    let Some(mut p) = proc else { return };
    if !p.alive() {
        return;
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        unsafe {
            kill(p.0.id() as i32, 15);
        }
        std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(4);
            while Instant::now() < until && p.alive() {
                std::thread::sleep(Duration::from_millis(100));
            }
            drop(p);
        });
    }
    #[cfg(not(unix))]
    {
        drop(p);
    }
}

/// Windows: un "job object" que mata a los hijos si Dino se cierra o se cae.
#[cfg(windows)]
mod job {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Io {
        counts: [u64; 6],
    }
    #[repr(C)]
    #[derive(Default)]
    struct Extended {
        basic: Basic,
        io: Io,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *mut c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }

    static JOB: once_cell::sync::OnceCell<usize> = once_cell::sync::OnceCell::new();

    fn job() -> Option<usize> {
        let h = *JOB.get_or_init(|| unsafe {
            let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if handle.is_null() {
                return 0;
            }
            let mut info = Extended::default();
            info.basic.limit_flags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            let ok = SetInformationJobObject(
                handle,
                9, // JobObjectExtendedLimitInformation
                &mut info as *mut Extended as *mut c_void,
                std::mem::size_of::<Extended>() as u32,
            );
            if ok == 0 {
                0
            } else {
                handle as usize
            }
        });
        (h != 0).then_some(h)
    }

    pub fn bind(child: &std::process::Child) {
        if let Some(j) = job() {
            unsafe {
                AssignProcessToJobObject(j as *mut c_void, child.as_raw_handle() as *mut c_void);
            }
        }
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(0)
}

async fn health(port: u16) -> bool {
    LOCAL_HTTP
        .get(format!("http://127.0.0.1:{port}/health"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

/// Última línea útil del registro (la última con "error"/"failed", o la última).
pub fn log_tail(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else { return String::new() };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let useful = lines.iter().rev().find(|l| {
        let low = l.to_lowercase();
        low.contains("error") || low.contains("failed")
    });
    let line = useful.or(lines.last()).copied().unwrap_or("");
    line.chars().take(240).collect()
}

// ------------------------------------------------------------------ servidor

/// Estado visible de un llama-server.
#[derive(Debug, Clone)]
pub struct EngineState {
    /// apagado | descargando-motor | instalando | cargando | listo | error
    pub estado: String,
    pub detalle: String,
    pub porcentaje: u8,
    pub modelo: String,
}

impl EngineState {
    fn off() -> Self {
        Self { estado: "apagado".into(), detalle: String::new(), porcentaje: 0, modelo: String::new() }
    }
    pub fn to_json(&self) -> Value {
        json!({"estado": self.estado, "detalle": self.detalle, "porcentaje": self.porcentaje, "modelo": self.modelo})
    }
}

struct Inner {
    state: EngineState,
    proc: Option<Proc>,
    port: u16,
    generation: u64,
    progress: Option<Arc<Control>>,
}

/// Un llama-server propio: el cerebro del chat o el oído de las llamadas.
pub struct LlamaServer {
    log_name: &'static str,
    context: u32,
    flags: &'static [&'static str],
    inner: Mutex<Inner>,
}

/// Sólo una instalación del motor a la vez (cerebro y oído comparten binario).
static INSTALL_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));
/// Runtime de tokio para lanzar tareas desde código síncrono.
pub static RUNTIME: OnceCell<tokio::runtime::Handle> = OnceCell::new();

pub fn spawn<F>(fut: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        h.spawn(fut);
    } else if let Some(h) = RUNTIME.get() {
        h.spawn(fut);
    } else {
        std::thread::spawn(move || {
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                rt.block_on(fut);
            }
        });
    }
}

enum Wait {
    Ready,
    Dead,
    Timeout,
    Stopped,
}

impl LlamaServer {
    fn build(log_name: &'static str, context: u32, flags: &'static [&'static str]) -> Self {
        Self {
            log_name,
            context,
            flags,
            inner: Mutex::new(Inner { state: EngineState::off(), proc: None, port: 0, generation: 0, progress: None }),
        }
    }

    fn set(&self, generation: u64, f: impl FnOnce(&mut EngineState)) {
        let mut g = self.inner.lock();
        if g.generation == generation {
            f(&mut g.state);
        }
    }

    fn current(&self, generation: u64) -> bool {
        self.inner.lock().generation == generation
    }

    /// Estado actual. Si decía "listo" pero el proceso murió, pasa a error "se-cerro".
    pub fn status(&self) -> EngineState {
        let mut g = self.inner.lock();
        let alive = g.proc.as_mut().map(|p| p.alive()).unwrap_or(false);
        let mut data = g.state.clone();
        if matches!(data.estado.as_str(), "descargando-motor" | "instalando") {
            if let Some(ctl) = &g.progress {
                data.porcentaje = ctl.percent();
            }
        }
        if data.estado == "listo" && !alive {
            data.estado = "error".into();
            data.detalle = "se-cerro".into();
        }
        data
    }

    pub fn ready(&self) -> bool {
        self.status().estado == "listo"
    }

    pub fn port(&self) -> u16 {
        self.inner.lock().port
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port())
    }

    pub fn log_file(&self) -> PathBuf {
        log_path(self.log_name)
    }

    /// Arranca (o deja como está si ya carga/sirve ese mismo modelo).
    pub fn start(&'static self, model_path: PathBuf, model_id: &str, extra: Vec<String>) {
        let cur = self.status();
        if cur.modelo == model_id && matches!(cur.estado.as_str(), "cargando" | "listo" | "descargando-motor" | "instalando") {
            return;
        }
        let old;
        let generation;
        {
            let mut g = self.inner.lock();
            g.generation += 1;
            generation = g.generation;
            old = g.proc.take();
            g.progress = None;
            g.state = EngineState { estado: "cargando".into(), detalle: String::new(), porcentaje: 0, modelo: model_id.to_string() };
        }
        terminate(old);
        let id = model_id.to_string();
        spawn(async move { self.run(model_path, extra, id, generation).await });
    }

    pub fn stop(&self) {
        let old = {
            let mut g = self.inner.lock();
            g.generation += 1;
            g.progress = None;
            g.state = EngineState::off();
            g.proc.take()
        };
        terminate(old);
    }

    /// Mata el proceso al instante (cierre de la app).
    pub fn kill_now(&self) {
        let old = {
            let mut g = self.inner.lock();
            g.generation += 1;
            g.state = EngineState::off();
            g.proc.take()
        };
        drop(old);
    }

    /// POST a `/v1<path>` con JSON y devuelve el JSON de la respuesta.
    pub async fn post(&self, path: &str, payload: &Value, timeout: Duration) -> Result<Value> {
        let res = LOCAL_HTTP.post(format!("{}{path}", self.base_url())).json(payload).timeout(timeout).send().await?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            bail!("motor local http {status}: {}", text.chars().take(300).collect::<String>());
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn ensure_engine(&self, generation: u64, skip: Option<Asset>) -> Result<bool> {
        let _guard = INSTALL_LOCK.lock().await;
        if engine_installed() && skip.is_none() {
            return Ok(true);
        }
        let list: Vec<Asset> = assets().into_iter().filter(|a| Some(*a) != skip).collect();
        if list.is_empty() {
            bail!("motor");
        }
        let alive = || self.current(generation);
        let mut last = anyhow!("motor");
        for asset in list {
            let ctl = Control::new();
            {
                let mut g = self.inner.lock();
                if g.generation != generation {
                    return Ok(false);
                }
                g.progress = Some(ctl.clone());
                g.state.estado = "descargando-motor".into();
                g.state.detalle = String::new();
                g.state.porcentaje = 0;
            }
            match install_engine(asset, &ctl, &alive).await {
                Ok(true) => return Ok(true),
                Ok(false) => return Ok(false),
                Err(e) => {
                    tracing::warn!("motor local: no pude instalar {}: {e}", asset.file_name());
                    last = e;
                }
            }
            if !self.current(generation) {
                return Ok(false);
            }
        }
        Err(last)
    }

    async fn ensure_runtime(&self, generation: u64) -> Result<bool> {
        if runtime_installed() {
            return Ok(true);
        }
        let ctl = Control::new();
        {
            let mut g = self.inner.lock();
            if g.generation != generation {
                return Ok(false);
            }
            g.progress = Some(ctl.clone());
            g.state.estado = "instalando".into();
            g.state.detalle = "runtime".into();
            g.state.porcentaje = 0;
        }
        let alive = || self.current(generation);
        install_runtime(&ctl, &alive).await
    }

    fn spawn_proc(&self, model_path: &Path, extra: &[String], gpu: bool) -> Result<(Proc, u16, PathBuf)> {
        let port = free_port();
        if port == 0 {
            bail!("sin-puerto");
        }
        let log = self.log_file();
        if let Some(p) = log.parent() {
            std::fs::create_dir_all(p)?;
        }
        let out = std::fs::File::create(&log)?;
        let err = out.try_clone()?;
        let dir = engine_dir();
        let mut cmd = Command::new(exe_path());
        cmd.arg("-m").arg(model_path);
        cmd.args(extra);
        cmd.args(["--host", "127.0.0.1", "--port", &port.to_string(), "-c", &self.context.to_string(), "-np", "1", "--no-webui"]);
        cmd.args(self.flags);
        if !gpu {
            cmd.args(["-ngl", "0", "--device", "none"]);
            if extra.iter().any(|a| a == "--mmproj") {
                cmd.arg("--no-mmproj-offload");
            }
        }
        cmd.current_dir(&dir).stdin(Stdio::null()).stdout(out).stderr(err);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(target_os = "linux")]
        {
            let lib = match std::env::var("LD_LIBRARY_PATH") {
                Ok(v) if !v.is_empty() => format!("{}:{v}", dir.display()),
                _ => dir.display().to_string(),
            };
            cmd.env("LD_LIBRARY_PATH", lib);
            use std::os::unix::process::CommandExt;
            extern "C" {
                fn prctl(option: i32, ...) -> i32;
            }
            // Si Dino muere, el sistema cierra también llama-server (PR_SET_PDEATHSIG = SIGTERM).
            unsafe {
                cmd.pre_exec(|| {
                    prctl(1, 15);
                    Ok(())
                });
            }
        }
        #[cfg(target_os = "macos")]
        {
            cmd.env("DYLD_LIBRARY_PATH", &dir);
        }
        let child = cmd.spawn()?;
        #[cfg(windows)]
        job::bind(&child);
        Ok((Proc(child), port, log))
    }

    async fn wait_ready(&self, port: u16, generation: u64, seconds: u64) -> Wait {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            if !self.current(generation) {
                return Wait::Stopped;
            }
            let alive = {
                let mut g = self.inner.lock();
                g.proc.as_mut().map(|p| p.alive()).unwrap_or(false)
            };
            if !alive {
                return Wait::Dead;
            }
            if health(port).await {
                return Wait::Ready;
            }
            if Instant::now() >= deadline {
                return Wait::Timeout;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    async fn run(&'static self, model_path: PathBuf, extra: Vec<String>, model_id: String, generation: u64) {
        if let Err(e) = self.run_inner(&model_path, &extra, &model_id, generation).await {
            let msg: String = e.to_string().chars().take(240).collect();
            tracing::warn!("motor local ({}): {msg}", self.log_name);
            self.set(generation, |s| {
                s.estado = "error".into();
                s.detalle = if msg.is_empty() { "no-cargo".into() } else { msg };
                s.porcentaje = 0;
            });
        }
    }

    async fn run_inner(&'static self, model_path: &Path, extra: &[String], model_id: &str, generation: u64) -> Result<()> {
        let mut skip: Option<Asset> = None;
        // Carga del modelo: unos 3 min + 1 s por cada 60 MB (los modelos grandes tardan en leerse del disco).
        let size = std::fs::metadata(model_path).map(|m| m.len()).unwrap_or(0);
        let load_secs = 180 + size / 60_000_000;
        loop {
            match self.ensure_engine(generation, skip).await {
                Ok(true) => {}
                Ok(false) => {
                    if self.current(generation) && !engine_installed() {
                        self.set(generation, |s| {
                            s.estado = "error".into();
                            s.detalle = "motor".into();
                        });
                    }
                    return Ok(());
                }
                Err(e) => {
                    let detail = e.to_string();
                    bail!("{}", if detail.is_empty() { "motor".into() } else { detail });
                }
            }
            if !self.current(generation) {
                return Ok(());
            }
            match self.ensure_runtime(generation).await {
                Ok(true) => {}
                Ok(false) => {
                    if self.current(generation) {
                        bail!("runtime");
                    }
                    return Ok(());
                }
                Err(e) => bail!("{}", e.to_string().chars().take(240).collect::<String>()),
            }
            if !self.current(generation) {
                return Ok(());
            }
            {
                let mut g = self.inner.lock();
                if g.generation != generation {
                    return Ok(());
                }
                g.progress = None;
                g.state = EngineState { estado: "cargando".into(), detalle: String::new(), porcentaje: 0, modelo: model_id.to_string() };
            }
            let variant = installed_asset();
            let tries: &[bool] = if variant.map(|a| a.gpu).unwrap_or(true) { &[true, false] } else { &[true] };
            let mut last_error = String::new();
            let mut all_dead = true;
            for &gpu in tries {
                let (proc, port, log) = self.spawn_proc(model_path, extra, gpu)?;
                {
                    let mut g = self.inner.lock();
                    if g.generation != generation {
                        drop(g);
                        terminate(Some(proc));
                        return Ok(());
                    }
                    g.proc = Some(proc);
                    g.port = port;
                }
                match self.wait_ready(port, generation, load_secs).await {
                    Wait::Ready => {
                        self.set(generation, |s| {
                            s.estado = "listo".into();
                            s.detalle = String::new();
                            s.porcentaje = 100;
                            s.modelo = model_id.to_string();
                        });
                        return Ok(());
                    }
                    Wait::Stopped => return Ok(()),
                    outcome => {
                        all_dead &= matches!(outcome, Wait::Dead);
                        last_error = log_tail(&log);
                        let mut g = self.inner.lock();
                        if g.generation == generation {
                            let p = g.proc.take();
                            drop(g);
                            terminate(p);
                        }
                    }
                }
            }
            // Si el paquete con GPU no arranca ni en CPU, se prueba una vez con el paquete de respaldo.
            if all_dead && skip.is_none() {
                if let Some(v) = variant {
                    if assets().iter().any(|a| *a != v) {
                        tracing::warn!("motor local: {} no arrancó; pruebo el paquete de respaldo", v.file_name());
                        skip = Some(v);
                        continue;
                    }
                }
            }
            let detail = if !last_error.is_empty() { last_error } else if all_dead { "no-cargo".into() } else { "tiempo".into() };
            self.set(generation, |s| {
                s.estado = "error".into();
                s.detalle = detail;
                s.porcentaje = 0;
            });
            return Ok(());
        }
    }
}

const BRAIN_FLAGS: &[&str] = &["--jinja", "--reasoning", "off"];

/// El cerebro: el modelo de texto del chat.
pub static BRAIN: Lazy<LlamaServer> = Lazy::new(|| LlamaServer::build("motor.log", CONTEXT, BRAIN_FLAGS));
/// El oído de las llamadas (Qwen3-ASR con `--mmproj`), por si la voz local lo usa.
pub static EAR: Lazy<LlamaServer> = Lazy::new(|| LlamaServer::build("oido.log", EAR_CONTEXT, &[]));

/// ¿Alguien (la llamada local) está usando el oído llama.cpp?
pub fn ear_in_use() -> bool {
    EAR.status().estado != "apagado"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_assets_per_platform() {
        assert_eq!(assets_for("windows", "x86_64", false)[0].suffix, "win-vulkan-x64.zip");
        assert_eq!(assets_for("windows", "x86_64", false)[1].suffix, "win-cpu-x64.zip");
        assert_eq!(assets_for("windows", "aarch64", false)[0].suffix, "win-cpu-arm64.zip");
        assert_eq!(assets_for("macos", "aarch64", false)[0].suffix, "macos-arm64.tar.gz");
        assert_eq!(assets_for("macos", "x86_64", false)[0].suffix, "macos-x64.tar.gz");
        assert_eq!(assets_for("linux", "x86_64", true)[0].suffix, "ubuntu-vulkan-x64.tar.gz");
        assert_eq!(assets_for("linux", "x86_64", false)[0].suffix, "ubuntu-x64.tar.gz");
        assert_eq!(assets_for("linux", "aarch64", true)[0].suffix, "ubuntu-arm64.tar.gz");
        assert_eq!(
            WIN_VULKAN_X64.url(),
            "https://github.com/ggml-org/llama.cpp/releases/download/b13095/llama-b13095-bin-win-vulkan-x64.zip"
        );
    }

    #[test]
    fn log_tail_prefers_errors() {
        let dir = std::env::temp_dir().join(format!("dino-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.log");
        std::fs::write(&p, "load\nerror: out of memory\nbye\n").unwrap();
        assert_eq!(log_tail(&p), "error: out of memory");
        std::fs::write(&p, "a\nb\n").unwrap();
        assert_eq!(log_tail(&p), "b");
        let _ = std::fs::remove_dir_all(dir);
    }
}
