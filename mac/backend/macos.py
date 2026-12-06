"""Rutas de Dino en macOS.

En la versión de código todo vive junto a desktop.py, igual que en Windows.
Dino.app es de solo lectura. Al abrirlo, la comprobación del arranque instala
lo que falte en la carpeta donde está la app: interfaz, datos, voces, oído.
Otra carpeta es otra instalación, desde cero.
user y errores.log también quedan ahí. user no se copia de ningún otro sitio
ni entra en la compilación. Si se borra, la instalación vuelve a salir.
"""

from __future__ import annotations

import shutil
import sys
import threading
import traceback
from datetime import datetime
from pathlib import Path

APP_NAME = "Dino"
_SYNCED = False
# Lo que viaja dentro de Dino.app y se copia a la carpeta de soporte.
# VERSION va al final: si la copia se corta, la próxima vez se repite.
_BUNDLED = ("frontend", "data", "backend/requirements.txt", "VERSION")
# Carpetas que se reemplazan completas al cambiar de versión (las demás se mezclan).
_REPLACE = {"frontend"}


def frozen() -> bool:
    return bool(getattr(sys, "frozen", False))


def source_root() -> Path:
    return Path(__file__).resolve().parents[1]


def bundle_dir() -> Path:
    """Donde PyInstaller dejó los archivos del paquete (Contents/Resources o Frameworks)."""
    if frozen():
        base = Path(getattr(sys, "_MEIPASS", Path(sys.executable).resolve().parent))
        resources = Path(sys.executable).resolve().parent.parent / "Resources"
        for candidate in (base, resources):
            if (candidate / "frontend").exists():
                return candidate
        return base
    return source_root()


def support_dir() -> Path:
    return Path.home() / "Library" / "Application Support" / APP_NAME


def app_bundle() -> Path | None:
    """Ruta de Dino.app cuando corre empaquetado."""
    if not frozen():
        return None
    exe = Path(sys.executable).resolve()
    for parent in exe.parents:
        if parent.suffix == ".app":
            return parent
    return None


def _version(folder: Path) -> str:
    try:
        return (folder / "VERSION").read_text(encoding="utf-8").strip()
    except OSError:
        return ""


def sync_bundle() -> Path:
    """Copia la interfaz y los datos del bundle junto a Dino.app si cambió la versión.

    No toca user ni errores.log. Si la app está en otra carpeta, esa carpeta empieza vacía.
    """
    global _SYNCED
    target = placed_dir()
    if _SYNCED:
        return target
    source = bundle_dir()
    target.mkdir(parents=True, exist_ok=True)
    fresh = _version(source) != _version(target) or not (target / "frontend" / "dist" / "index.html").is_file()
    if fresh:
        for name in _BUNDLED:
            src = source / name
            dst = target / name
            if not src.exists():
                continue
            dst.parent.mkdir(parents=True, exist_ok=True)
            if src.is_dir():
                if name in _REPLACE and dst.exists():
                    shutil.rmtree(dst, ignore_errors=True)
                shutil.copytree(src, dst, dirs_exist_ok=True, symlinks=True)
            else:
                shutil.copy2(src, dst)
    _SYNCED = True
    return target


def app_root() -> Path:
    if frozen():
        # La prueba de librerías al compilar no instala nada junto a dist-app.
        if "--check-libs" in sys.argv:
            return bundle_dir()
        return sync_bundle()
    return source_root()


def _writable(folder: Path) -> bool:
    try:
        folder.mkdir(parents=True, exist_ok=True)
        probe = folder / ".dino-write"
        probe.write_text("ok", encoding="utf-8")
        probe.unlink()
        return True
    except OSError:
        return False


def placed_dir() -> Path:
    """Carpeta donde la persona dejó el programa.

    Con el código es la carpeta del proyecto. Con Dino.app es la carpeta que
    contiene la aplicación, no el interior del bundle.
    """
    if not frozen():
        return source_root()
    bundle = app_bundle()
    if bundle is not None:
        parent = bundle.parent
        if "AppTranslocation" not in str(parent) and _writable(parent):
            return parent
    fallback = support_dir()
    fallback.mkdir(parents=True, exist_ok=True)
    return fallback


def user_dir() -> Path:
    """Crea user/ vacía junto al programa. Si la persona la borra, la instalación vuelve a salir."""
    folder = placed_dir() / "user"
    folder.mkdir(parents=True, exist_ok=True)
    return folder


def error_log_path() -> Path:
    return placed_dir() / "errores.log"


def write_error(text: str, origen: str = "dino") -> None:
    """Añade un fallo a errores.log, en la carpeta donde está el programa."""
    body = (text or "").strip()
    if not body:
        return
    stamp = datetime.now().isoformat(timespec="seconds")
    block = f"\n----- {stamp} {origen} -----\n{body}\n"
    try:
        path = error_log_path()
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("a", encoding="utf-8") as handle:
            handle.write(block)
    except OSError:
        pass


_LOG_HOOK = False


def install_error_log() -> None:
    """Cualquier error no atrapado de Python queda en errores.log."""
    global _LOG_HOOK
    if _LOG_HOOK:
        return
    _LOG_HOOK = True

    def hook(kind, value, tb) -> None:
        if kind not in (KeyboardInterrupt, SystemExit):
            write_error("".join(traceback.format_exception(kind, value, tb)), "python")
        sys.__excepthook__(kind, value, tb)

    sys.excepthook = hook

    def thread_hook(args) -> None:
        if args.exc_type not in (KeyboardInterrupt, SystemExit):
            write_error(
                "".join(traceback.format_exception(args.exc_type, args.exc_value, args.exc_traceback)),
                "hilo",
            )

    threading.excepthook = thread_hook
