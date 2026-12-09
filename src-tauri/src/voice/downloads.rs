//! Descargas de voces y oídos (más el motor sherpa-onnx si falta), con progreso y cancelación.
//! Una descarga a la vez por tipo (voz / oído), como en la versión Python.

use super::catalog::{self, Asset, Kind, Package};
use crate::download::{self, Control, Outcome};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Default, Clone)]
pub struct Job {
    /// Id del catálogo que se descarga (o se descargó por última vez).
    pub id: String,
    /// idle | descargando | listo | error
    pub estado: String,
    /// Bytes ya terminados antes del archivo en curso.
    pub done_before: u64,
    /// Total de la descarga (motor incluido si faltaba).
    pub total: u64,
    /// "" o "cancelar".
    pub orden: String,
    pub detalle: String,
    pub ctl: Option<Arc<Control>>,
}

impl Job {
    pub fn received(&self) -> u64 {
        self.done_before + self.ctl.as_ref().map(|c| c.got.load(Ordering::Relaxed)).unwrap_or(0)
    }
}

static VOZ: Lazy<Mutex<Job>> = Lazy::new(|| Mutex::new(Job { estado: "idle".into(), ..Default::default() }));
static OIDO: Lazy<Mutex<Job>> = Lazy::new(|| Mutex::new(Job { estado: "idle".into(), ..Default::default() }));

pub fn job(kind: Kind) -> &'static Mutex<Job> {
    match kind {
        Kind::Voz => &VOZ,
        Kind::Oido => &OIDO,
    }
}

pub fn snapshot(kind: Kind) -> Job {
    job(kind).lock().clone()
}

pub fn downloading(kind: Kind) -> bool {
    job(kind).lock().estado == "descargando"
}

/// Ruta temporal donde se baja cada archivo.
fn asset_dest(kind: Kind, pkg: &Package, asset: &Asset) -> PathBuf {
    if asset.is_archive() {
        kind.dir().join(format!("{}.{}", pkg.key, asset.file_name()))
    } else {
        catalog::package_dir(kind, pkg).join(asset.file_name())
    }
}

fn engine_dest(asset: &Asset) -> PathBuf {
    crate::paths::engines_dir().join(asset.file_name())
}

/// Bytes que faltan para tener `pkg` listo (motor incluido si no está).
pub fn needed_bytes(kind: Kind, pkg: &Package) -> u64 {
    let mut total = 0;
    if !catalog::package_installed(kind, pkg) {
        total += pkg.bytes();
    }
    if !catalog::engine_installed() {
        total += catalog::engine_package().map(|p| p.bytes()).unwrap_or(0);
    }
    total
}

/// Bytes de `pkg` (y del motor) que ya están en disco a medio bajar.
pub fn on_disk(kind: Kind, pkg: &Package) -> u64 {
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let mut total = 0;
    if !catalog::package_installed(kind, pkg) {
        for a in &pkg.assets {
            let dest = asset_dest(kind, pkg, a);
            total += size(&dest).max(size(&download::part_path(&dest))).min(a.bytes);
        }
    }
    if !catalog::engine_installed() {
        if let Some(e) = catalog::engine_package() {
            for a in &e.assets {
                let dest = engine_dest(a);
                total += size(&dest).max(size(&download::part_path(&dest))).min(a.bytes);
            }
        }
    }
    total
}

fn http() -> reqwest::Client {
    crate::state::GLOBAL.get().map(|s| s.http().clone()).unwrap_or_else(|| {
        static C: Lazy<reqwest::Client> = Lazy::new(|| {
            reqwest::Client::builder().user_agent(concat!("Dino/", env!("CARGO_PKG_VERSION"))).build().expect("cliente http")
        });
        C.clone()
    })
}

enum Step {
    Done,
    Cancelled,
}

async fn fetch_one(kind: Kind, url: &str, dest: &Path, bytes: u64) -> anyhow::Result<Step> {
    let ctl = Control::new();
    {
        let mut j = job(kind).lock();
        if j.orden == "cancelar" {
            return Ok(Step::Cancelled);
        }
        j.ctl = Some(ctl.clone());
    }
    let mut last_err = None;
    for attempt in 0..4u64 {
        ctl.got.store(0, Ordering::Relaxed);
        match download::fetch(&http(), url, dest, Some(bytes), &ctl).await {
            Ok(Outcome::Done) => {
                let mut j = job(kind).lock();
                j.done_before += bytes;
                j.ctl = None;
                return Ok(Step::Done);
            }
            Ok(_) => return Ok(Step::Cancelled),
            Err(e) => {
                if job(kind).lock().orden == "cancelar" {
                    return Ok(Step::Cancelled);
                }
                tracing::warn!("descarga {url}: {e} (intento {})", attempt + 1);
                last_err = Some(e);
                tokio::time::sleep(std::time::Duration::from_millis(800 * (attempt + 1))).await;
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("la descarga falló")))
}

async fn extract(archive: PathBuf, into: PathBuf) -> anyhow::Result<()> {
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        download::extract(&archive, &into)?;
        let _ = std::fs::remove_file(&archive);
        Ok(())
    })
    .await??;
    Ok(())
}

async fn install_engine(kind: Kind) -> anyhow::Result<Step> {
    if catalog::engine_installed() {
        return Ok(Step::Done);
    }
    let pkg = catalog::engine_package().ok_or_else(|| anyhow::anyhow!("el motor de voz local no existe para este sistema"))?;
    let dir = catalog::engine_dir();
    for a in &pkg.assets {
        let dest = engine_dest(a);
        if let Step::Cancelled = fetch_one(kind, &a.url, &dest, a.bytes).await? {
            return Ok(Step::Cancelled);
        }
        let _ = std::fs::remove_dir_all(&dir);
        extract(dest, dir.clone()).await?;
    }
    let lib_dir = super::sherpa::find_lib_dir(&dir).ok_or_else(|| anyhow::anyhow!("el motor descargado está incompleto"))?;
    for e in std::fs::read_dir(&lib_dir)?.flatten() {
        download::make_executable(&e.path());
    }
    std::fs::write(dir.join(catalog::MARKER), catalog::ENGINE_VERSION)?;
    Ok(Step::Done)
}

async fn install_package(kind: Kind, pkg: &Package) -> anyhow::Result<Step> {
    if catalog::package_installed(kind, pkg) {
        return Ok(Step::Done);
    }
    let dir = catalog::package_dir(kind, pkg);
    std::fs::create_dir_all(&dir)?;
    for a in &pkg.assets {
        let dest = asset_dest(kind, pkg, a);
        if let Step::Cancelled = fetch_one(kind, &a.url, &dest, a.bytes).await? {
            return Ok(Step::Cancelled);
        }
        if a.is_archive() {
            extract(dest, dir.clone()).await?;
        }
    }
    let d = dir.clone();
    tokio::task::spawn_blocking(move || catalog::prune(&d)).await?;
    std::fs::write(dir.join(catalog::MARKER), pkg.key.as_bytes())?;
    Ok(Step::Done)
}

/// Borra los restos de una descarga cancelada o fallida (archivos .part y carpeta a medias).
pub fn remove_partial(kind: Kind, pkg: &Package) {
    for a in &pkg.assets {
        let dest = asset_dest(kind, pkg, a);
        let _ = std::fs::remove_file(download::part_path(&dest));
        if a.is_archive() {
            let _ = std::fs::remove_file(&dest);
        }
    }
    if !catalog::package_installed(kind, pkg) {
        let _ = std::fs::remove_dir_all(catalog::package_dir(kind, pkg));
    }
    if !catalog::engine_installed() {
        if let Some(e) = catalog::engine_package() {
            for a in &e.assets {
                let dest = engine_dest(a);
                let _ = std::fs::remove_file(download::part_path(&dest));
                let _ = std::fs::remove_file(&dest);
            }
        }
    }
}

/// Empieza a descargar en segundo plano. `on_done` se llama al terminar bien.
pub fn start(kind: Kind, id: String, pkg: Package, on_done: fn(Kind, &str)) {
    {
        let mut j = job(kind).lock();
        *j = Job {
            id: id.clone(),
            estado: "descargando".into(),
            done_before: 0,
            total: needed_bytes(kind, &pkg),
            orden: String::new(),
            detalle: String::new(),
            ctl: None,
        };
    }
    let run = async move {
        let result = async {
            if let Step::Cancelled = install_engine(kind).await? {
                return Ok::<Step, anyhow::Error>(Step::Cancelled);
            }
            install_package(kind, &pkg).await
        }
        .await;
        let mut j = job(kind).lock();
        j.ctl = None;
        match result {
            Ok(Step::Done) => {
                j.estado = "listo".into();
                j.orden.clear();
                drop(j);
                on_done(kind, &id);
            }
            Ok(Step::Cancelled) => {
                j.estado = "idle".into();
                j.orden.clear();
                j.done_before = 0;
                drop(j);
                remove_partial(kind, &pkg);
            }
            Err(e) => {
                let cancelled = j.orden == "cancelar";
                j.estado = if cancelled { "idle".into() } else { "error".into() };
                j.detalle = e.to_string();
                j.orden.clear();
                drop(j);
                tracing::warn!("descarga {id}: {e}");
                if cancelled {
                    remove_partial(kind, &pkg);
                }
            }
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(h) => {
            h.spawn(run);
        }
        Err(_) => {
            if let Some(h) = super::runtime() {
                h.spawn(run);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn done(_: Kind, _: &str) {}

    /// Descarga real (motor + Moonshine tiny) en una DINO_HOME vacía.
    #[tokio::test]
    #[ignore]
    async fn real_download() {
        let ear = catalog::ear("moonshine-tiny-en").unwrap();
        start(Kind::Oido, ear.id.clone(), ear.pkg.clone(), done);
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let j = snapshot(Kind::Oido);
            println!("{} {}/{}", j.estado, j.received(), j.total);
            if j.estado != "descargando" {
                assert_eq!(j.estado, "listo", "{}", j.detalle);
                break;
            }
        }
        assert!(catalog::engine_installed());
        assert!(catalog::package_installed(Kind::Oido, &ear.pkg));
        assert!(catalog::find_dir(&catalog::package_dir(Kind::Oido, &ear.pkg), "test_wavs").is_none());
    }
}

/// Pide cancelar la descarga en curso.
pub fn cancel(kind: Kind) {
    let mut j = job(kind).lock();
    if j.estado == "descargando" {
        j.orden = "cancelar".into();
        if let Some(c) = &j.ctl {
            c.cancel.store(true, Ordering::Relaxed);
        }
    }
}
