//! Descargas reanudables con progreso, pausa y cancelación, más extracción de .zip/.tar.gz/.tar.bz2.
//! Lo usan el motor local (llama.cpp), las voces y el oído.

use anyhow::{anyhow, bail, Context, Result};
use futures::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

/// Control compartido de una descarga en curso.
#[derive(Default, Debug)]
pub struct Control {
    pub cancel: AtomicBool,
    pub pause: AtomicBool,
    /// Bytes recibidos en total (incluye lo que ya había en el .part).
    pub got: AtomicU64,
    /// Tamaño total esperado (0 si no se sabe).
    pub total: AtomicU64,
}

impl Control {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.pause.load(Ordering::Relaxed)
    }
    pub fn percent(&self) -> u8 {
        let t = self.total.load(Ordering::Relaxed);
        if t == 0 {
            return 0;
        }
        ((self.got.load(Ordering::Relaxed) as f64 / t as f64) * 100.0).min(99.0) as u8
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Paused,
    Cancelled,
}

pub fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

/// Descarga `url` en `dest` reanudando desde `dest.part` si existe. `expected` (bytes) es opcional.
pub async fn fetch(http: &reqwest::Client, url: &str, dest: &Path, expected: Option<u64>, ctl: &Control) -> Result<Outcome> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    if let Some(exp) = expected {
        if let Ok(meta) = tokio::fs::metadata(dest).await {
            if meta.len() == exp {
                ctl.got.fetch_add(exp, Ordering::Relaxed);
                return Ok(Outcome::Done);
            }
        }
    }
    let part = part_path(dest);
    let mut start = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    if let Some(exp) = expected {
        if start > exp {
            let _ = tokio::fs::remove_file(&part).await;
            start = 0;
        }
    }
    let mut req = http.get(url);
    if start > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={start}-"));
    }
    let res = req.send().await.with_context(|| format!("no pude conectar con {url}"))?;
    let status = res.status();
    if !(status.is_success()) {
        bail!("la descarga respondió {status}");
    }
    if start > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
        start = 0; // el servidor ignoró el rango: empezamos de cero
    }
    let total = expected.unwrap_or_else(|| res.content_length().map(|l| l + start).unwrap_or(0));
    ctl.got.fetch_add(start, Ordering::Relaxed);
    if total > 0 {
        ctl.total.fetch_max(total, Ordering::Relaxed);
    }
    let mut file = if start > 0 {
        tokio::fs::OpenOptions::new().append(true).open(&part).await?
    } else {
        tokio::fs::File::create(&part).await?
    };
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        if ctl.cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = tokio::fs::remove_file(&part).await;
            return Ok(Outcome::Cancelled);
        }
        if ctl.pause.load(Ordering::Relaxed) {
            file.flush().await?;
            return Ok(Outcome::Paused);
        }
        let chunk = chunk.context("la descarga se cortó")?;
        file.write_all(&chunk).await?;
        ctl.got.fetch_add(chunk.len() as u64, Ordering::Relaxed);
    }
    file.flush().await?;
    drop(file);
    let size = tokio::fs::metadata(&part).await?.len();
    if let Some(exp) = expected {
        if size != exp {
            bail!("el archivo quedó incompleto ({size} de {exp} bytes)");
        }
    }
    tokio::fs::rename(&part, dest).await?;
    Ok(Outcome::Done)
}

/// Extrae un archivo comprimido (según su extensión) dentro de `into`.
pub fn extract(archive: &Path, into: &Path) -> Result<()> {
    std::fs::create_dir_all(into)?;
    let name = archive.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_lowercase();
    let file = std::fs::File::open(archive)?;
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(file)?;
        zip.extract(into)?;
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        tar::Archive::new(flate2::read::GzDecoder::new(file)).unpack(into)?;
    } else if name.ends_with(".tar.bz2") {
        tar::Archive::new(bzip2::read::BzDecoder::new(file)).unpack(into)?;
    } else if name.ends_with(".tar") {
        tar::Archive::new(file).unpack(into)?;
    } else {
        return Err(anyhow!("formato desconocido: {name}"));
    }
    Ok(())
}

/// Busca recursivamente un archivo por nombre exacto.
pub fn find_file(root: &Path, file_name: &str) -> Option<PathBuf> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .find(|e| e.file_type().is_file() && e.file_name().to_string_lossy() == file_name)
        .map(|e| e.into_path())
}

/// Marca un binario como ejecutable (unix).
pub fn make_executable(_path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(_path) {
            let mut p = meta.permissions();
            p.set_mode(0o755);
            let _ = std::fs::set_permissions(_path, p);
        }
    }
}

/// Espacio libre en disco (bytes) del volumen que contiene `path`.
pub fn disk_free(path: &Path) -> u64 {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            break;
        }
    }
    fs2::available_space(&probe).unwrap_or(0)
}

/// Memoria física total y disponible (bytes).
pub fn memory() -> (u64, u64) {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    (sys.total_memory(), sys.available_memory())
}
