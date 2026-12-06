"""Idioma de la voz local (espeak-ng). Si no viene con el programa, se descarga."""

from __future__ import annotations

import importlib.util
import json
import platform
import shutil
import sys
import threading
import urllib.request
import zipfile
from pathlib import Path

PIPER_VERSION = "1.8.0"
_LOCK = threading.Lock()


def _mark(folder: Path) -> bool:
    return (folder / "phontab").is_file() and (folder / "es_dict").is_file()


def bundled_dir() -> Path | None:
    """Datos que ya vienen junto a Piper, sin cargar la librería nativa."""
    if getattr(sys, "frozen", False):
        folder = Path(getattr(sys, "_MEIPASS", "")) / "piper" / "espeak-ng-data"
        if _mark(folder):
            return folder
    spec = importlib.util.find_spec("piper")
    origin = getattr(spec, "origin", None) if spec else None
    if not origin or origin == "namespace":
        return None
    folder = Path(origin).resolve().parent / "espeak-ng-data"
    return folder if _mark(folder) else None


def stored_dir(user_dir: Path) -> Path:
    return user_dir / "voz" / "espeak-ng-data"


def espeak_ready(user_dir: Path) -> bool:
    return bundled_dir() is not None or _mark(stored_dir(user_dir))


def _wheel_url() -> str:
    system = platform.system().lower()
    machine = platform.machine().lower()
    if system == "windows":
        needle = "win_amd64"
    elif system == "darwin":
        needle = "arm64" if machine in {"arm64", "aarch64"} else "macosx_10_9_x86_64"
    elif machine in {"arm64", "aarch64"}:
        needle = "aarch64"
    else:
        needle = "manylinux_2_17_x86_64"
    request = urllib.request.Request(
        f"https://pypi.org/pypi/piper-tts/{PIPER_VERSION}/json",
        headers={"User-Agent": "Dino-Updater/1.0"},
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        payload = json.loads(response.read().decode("utf-8"))
    for item in payload.get("urls") or []:
        name = str(item.get("filename") or "")
        if item.get("packagetype") == "bdist_wheel" and needle in name:
            return str(item["url"])
    raise RuntimeError("No encontré el idioma de la voz para descargar.")


def _extract_espeak(wheel: Path, dest: Path) -> None:
    prefix = "piper/espeak-ng-data/"
    staging = dest.parent / f"{dest.name}.tmp"
    shutil.rmtree(staging, ignore_errors=True)
    staging.mkdir(parents=True, exist_ok=True)
    found = False
    with zipfile.ZipFile(wheel) as archive:
        for info in archive.infolist():
            name = info.filename.replace("\\", "/")
            if not name.startswith(prefix) or name.endswith("/"):
                continue
            rel = Path(name[len(prefix):])
            if not rel.parts or ".." in rel.parts:
                continue
            found = True
            target = staging / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            with archive.open(info) as src, target.open("wb") as out:
                shutil.copyfileobj(src, out)
    if not found or not _mark(staging):
        shutil.rmtree(staging, ignore_errors=True)
        raise RuntimeError("La descarga de la voz no traía el idioma.")
    shutil.rmtree(dest, ignore_errors=True)
    staging.replace(dest)


def _download(dest: Path, on_progress=None) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    part = dest.parent / "espeak.whl.part"
    request = urllib.request.Request(_wheel_url(), headers={"User-Agent": "Dino-Updater/1.0"})
    with urllib.request.urlopen(request, timeout=120) as response:
        total = int(response.headers.get("Content-Length") or 0) or 34_000_000
        got = 0
        with part.open("wb") as handle:
            while True:
                chunk = response.read(256 * 1024)
                if not chunk:
                    break
                handle.write(chunk)
                got += len(chunk)
                if on_progress:
                    on_progress(min(99, int(got * 100 / total)))
    try:
        _extract_espeak(part, dest)
    finally:
        part.unlink(missing_ok=True)
    if on_progress:
        on_progress(100)


def ensure_espeak_data(user_dir: Path, on_progress=None) -> Path:
    """Devuelve la carpeta de espeak. Si falta, la descarga en user/voz."""
    bundled = bundled_dir()
    if bundled is not None:
        return bundled
    dest = stored_dir(user_dir)
    if _mark(dest):
        return dest
    with _LOCK:
        if _mark(dest):
            return dest
        _download(dest, on_progress)
    if not _mark(dest):
        raise RuntimeError("No pude preparar el idioma de la voz.")
    return dest
