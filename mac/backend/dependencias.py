"""Comprueba lo que Dino necesita en macOS y descarga/instala lo que falte, sin pedirle nada al usuario.

En el programa quedan la voz de ChatGPT, la de Gemini y el oído para despertar.
Lo que se descarga va a user, para que una actualización no lo borre:
- user/voces, user/libs y la voz Supertonic: solo si elige Local.
- frontend/dist: la interfaz (solo en la versión de código; Dino.app ya la trae).
Los permisos de macOS (micrófono, accesibilidad, pantalla) no se pueden conceder solos:
se piden una vez para que el sistema muestre su aviso.
"""

from __future__ import annotations

import json
import os
import platform
import shutil
import subprocess
import tarfile
import tempfile
import threading
import urllib.request
import zipfile
from pathlib import Path
from typing import Callable

Say = Callable[[str, str, "float | None"], None]

ARCH = "arm64" if platform.machine().lower() in {"arm64", "aarch64"} else "x64"
NODE_VERSION = "22.12.0"
NODE_URL = f"https://nodejs.org/dist/v{NODE_VERSION}/node-v{NODE_VERSION}-darwin-{ARCH}.tar.gz"
VOSK_NAME = "vosk-model-small-es-0.42"
VOSK_URL = f"https://alphacephei.com/vosk/models/{VOSK_NAME}.zip"
PIPER_BASE = "https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_MX"
VOICES = (("es_MX-claude-high", "claude/high"), ("es_MX-ald-medium", "ald/medium"))
_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Dino"
_NODE_LOCK = threading.Lock()


def _quiet(_status: str, _detail: str = "", _progress: float | None = None) -> None:
    return None


def _download(url: str, target: Path, say: Say, label: str) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.with_name(target.name + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": _UA})
    with urllib.request.urlopen(request, timeout=60) as response, part.open("wb") as handle:
        total = int(response.headers.get("Content-Length") or 0)
        done = 0
        last = -1
        while True:
            chunk = response.read(1024 * 256)
            if not chunk:
                break
            handle.write(chunk)
            done += len(chunk)
            if total:
                percent = int(done * 100 / total)
                if percent != last:
                    last = percent
                    say(label, f"{percent}% · {total / (1024 * 1024):.0f} MB", percent / 100)
    if total and done < total:
        part.unlink(missing_ok=True)
        raise OSError(f"La descarga de {url} quedó incompleta.")
    part.replace(target)
    say(label, "Descargado", None)


def _inside(base: Path, name: str) -> bool:
    return (base / name).resolve().is_relative_to(base.resolve())


def _extract_tar(archive: Path, dest: Path) -> None:
    with tarfile.open(archive) as tar:
        for member in tar.getmembers():
            if not _inside(dest, member.name):
                raise OSError("El archivo descargado trae una ruta no permitida.")
        tar.extractall(dest)


def _extract_zip(archive: Path, dest: Path) -> None:
    with zipfile.ZipFile(archive) as bundle:
        for name in bundle.namelist():
            if not _inside(dest, name):
                raise OSError("El archivo descargado trae una ruta no permitida.")
        bundle.extractall(dest)


# ---------- Node.js ----------


def _user_dir() -> Path:
    from backend.macos import user_dir

    return user_dir()


def node_bin(root: Path) -> Path | None:
    local = _user_dir() / "node" / "bin" / "node"
    legacy = root / "tools" / "node" / "bin" / "node"
    candidates = [local, legacy, shutil.which("node"), "/opt/homebrew/bin/node", "/usr/local/bin/node"]
    for candidate in candidates:
        if candidate and Path(candidate).is_file() and os.access(candidate, os.X_OK):
            return Path(candidate)
    return None


def _npm(root: Path) -> list[str] | None:
    node = node_bin(root)
    if node is None:
        return None
    cli = node.resolve().parent.parent / "lib" / "node_modules" / "npm" / "bin" / "npm-cli.js"
    if cli.is_file():
        return [str(node), str(cli)]
    npm = shutil.which("npm")
    return [npm] if npm else None


def ensure_node(root: Path, say: Say = _quiet) -> Path:
    with _NODE_LOCK:
        node = node_bin(root)
        if node is not None and _npm(root):
            return node
        tools = _user_dir()
        tools.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=tools) as tmp:
            archive = Path(tmp) / "node.tar.gz"
            _download(NODE_URL, archive, say, "Descargando Node.js…")
            say("Instalando Node.js…", "Se guarda en tu carpeta user.", None)
            unpacked = Path(tmp) / "x"
            unpacked.mkdir()
            _extract_tar(archive, unpacked)
            inner = next((p for p in unpacked.iterdir() if p.is_dir()), None)
            if inner is None:
                raise OSError("El paquete de Node.js vino vacío.")
            dest = tools / "node"
            if dest.exists():
                shutil.rmtree(dest, ignore_errors=True)
            shutil.move(str(inner), str(dest))
        node = dest / "bin" / "node"
        node.chmod(0o755)
        if not _npm(root):
            raise OSError("Node.js quedó instalado sin npm.")
        return node


def _run_npm(root: Path, args: list[str], cwd: Path, timeout: int = 1800) -> None:
    npm = _npm(root)
    if not npm:
        raise OSError("No encontré npm.")
    env = dict(os.environ)
    node = node_bin(root)
    extra = [str(node.parent)] if node else []
    env["PATH"] = os.pathsep.join(extra + [env.get("PATH", ""), "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"])
    env.setdefault("npm_config_update_notifier", "false")
    result = subprocess.run(
        [*npm, *args],
        cwd=str(cwd),
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if result.returncode != 0:
        tail = (result.stderr or result.stdout or "").strip()[-600:]
        raise OSError(f"npm {' '.join(args)} falló: {tail}")


# ---------- interfaz (versión de código) ----------


def frontend_ready(root: Path) -> bool:
    return (root / "frontend" / "dist" / "index.html").is_file()


def ensure_frontend(root: Path, say: Say = _quiet) -> None:
    folder = root / "frontend"
    if frontend_ready(root) or not (folder / "package.json").is_file():
        return
    ensure_node(root, say)
    if not (folder / "node_modules" / ".bin" / "vite").exists():
        say("Instalando las librerías de la interfaz…", "Solo la primera vez.", None)
        command = "ci" if (folder / "package-lock.json").is_file() else "install"
        _run_npm(root, [command, "--no-audit", "--no-fund"], folder)
    say("Construyendo la interfaz…", "Solo la primera vez.", None)
    _run_npm(root, ["run", "build"], folder)
    if not frontend_ready(root):
        raise OSError("La interfaz no quedó construida.")


# ---------- oído y voces ----------


def vosk_ready(root: Path) -> bool:
    return (root / "data" / "vosk" / VOSK_NAME / "am").is_dir()


def ensure_vosk(root: Path, say: Say = _quiet) -> None:
    if vosk_ready(root):
        return
    base = root / "data" / "vosk"
    base.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=base) as tmp:
        archive = Path(tmp) / "vosk.zip"
        _download(VOSK_URL, archive, say, "Descargando el oído para despertar…")
        say("Instalando el oído para despertar…", "", None)
        unpacked = Path(tmp) / "x"
        unpacked.mkdir()
        _extract_zip(archive, unpacked)
        source = unpacked / VOSK_NAME
        if not (source / "am").is_dir():
            raise OSError("El modelo del oído vino incompleto.")
        dest = base / VOSK_NAME
        if dest.exists():
            shutil.rmtree(dest, ignore_errors=True)
        shutil.move(str(source), str(dest))


def _voice_folders(root: Path) -> list[Path]:
    from backend.macos import user_dir

    return [user_dir() / "voces", root / "data" / "voces"]


def _voice_file(root: Path, name: str) -> Path | None:
    for folder in _voice_folders(root):
        path = folder / name
        if path.is_file() and path.stat().st_size > 0:
            return path
    return None


def voices_ready(root: Path) -> bool:
    return all(
        _voice_file(root, f"{voice}{suffix}") is not None
        for voice, _ in VOICES
        for suffix in (".onnx", ".onnx.json")
    )


_VOICE_LOCK = threading.Lock()


def ensure_voices(root: Path, say: Say = _quiet) -> None:
    """Baja las dos voces de Piper a user/voces. Solo se llama si la persona eligió Local."""
    from backend.macos import user_dir

    with _VOICE_LOCK:
        _ensure_voices(root, user_dir() / "voces", say)


def _ensure_voices(root: Path, folder: Path, say: Say) -> None:
    for voice, path in VOICES:
        for suffix in (".onnx", ".onnx.json"):
            name = f"{voice}{suffix}"
            if _voice_file(root, name) is not None:
                continue
            _download(f"{PIPER_BASE}/{path}/{name}", folder / name, say, f"Descargando la voz {voice}…")


_ONNX_LOCK = threading.Lock()


def ensure_onnxruntime(user_dir: Path, say: Say = _quiet) -> None:
    """Baja onnxruntime a user/libs. Hace falta para la voz local, no para ChatGPT ni Gemini."""
    import sys

    try:
        import onnxruntime  # noqa: F401
        return
    except Exception:
        pass
    libs = user_dir / "libs"
    if (libs / "onnxruntime" / "__init__.py").is_file():
        if str(libs) not in sys.path:
            sys.path.insert(0, str(libs))
        import onnxruntime  # noqa: F401
        return
    with _ONNX_LOCK:
        try:
            import onnxruntime  # noqa: F401
            return
        except Exception:
            pass
        if (libs / "onnxruntime" / "__init__.py").is_file():
            if str(libs) not in sys.path:
                sys.path.insert(0, str(libs))
            return
        request = urllib.request.Request(
            "https://pypi.org/pypi/onnxruntime/json",
            headers={"User-Agent": _UA},
        )
        with urllib.request.urlopen(request, timeout=30) as response:
            payload = json.loads(response.read().decode("utf-8"))
        version = str((payload.get("info") or {}).get("version") or "")
        wheel = ""
        for item in (payload.get("releases") or {}).get(version) or []:
            name = str(item.get("filename") or "")
            machine = "arm64" if ARCH == "arm64" else "x86_64"
            if item.get("packagetype") == "bdist_wheel" and "cp312" in name and "macosx" in name and machine in name:
                wheel = str(item.get("url") or "")
                break
        if not wheel:
            raise OSError("No encontré onnxruntime para este Mac.")
        libs.mkdir(parents=True, exist_ok=True)
        archive = libs / "onnxruntime.whl"
        _download(wheel, archive, say, "Descargando el motor de la voz local…")
        staging = libs / "onnxruntime.tmp"
        shutil.rmtree(staging, ignore_errors=True)
        staging.mkdir()
        _extract_zip(archive, staging)
        if not (staging / "onnxruntime" / "__init__.py").is_file():
            raise OSError("onnxruntime vino incompleto.")
        ready = libs / "onnxruntime"
        if ready.exists():
            shutil.rmtree(ready, ignore_errors=True)
        shutil.move(str(staging / "onnxruntime"), str(ready))
        info = next(staging.glob("onnxruntime-*.dist-info"), None)
        if info is not None:
            dest = libs / info.name
            if dest.exists():
                shutil.rmtree(dest, ignore_errors=True)
            shutil.move(str(info), str(dest))
        shutil.rmtree(staging, ignore_errors=True)
        archive.unlink(missing_ok=True)
        if str(libs) not in sys.path:
            sys.path.insert(0, str(libs))
        import onnxruntime  # noqa: F401


# ---------- permisos de macOS ----------


def _mic_status() -> int | None:
    """0 sin preguntar, 1 restringido, 2 negado, 3 concedido; None si no se puede saber."""
    try:
        from AVFoundation import AVCaptureDevice, AVMediaTypeAudio

        return int(AVCaptureDevice.authorizationStatusForMediaType_(AVMediaTypeAudio))
    except Exception:
        return None


def permissions() -> dict[str, bool | None]:
    accesibilidad: bool | None = None
    pantalla: bool | None = None
    try:
        from ApplicationServices import AXIsProcessTrusted

        accesibilidad = bool(AXIsProcessTrusted())
    except Exception:
        pass
    try:
        from Quartz import CGPreflightScreenCaptureAccess

        pantalla = bool(CGPreflightScreenCaptureAccess())
    except Exception:
        pass
    mic = _mic_status()
    return {"microfono": None if mic is None else mic == 3, "accesibilidad": accesibilidad, "pantalla": pantalla}


def request_permissions(root: Path) -> dict[str, bool | None]:
    """Pide una sola vez cada permiso que falte: macOS muestra su aviso y el usuario solo acepta."""
    from backend.macos import user_dir

    flag = user_dir() / "permisos-pedidos.json"
    try:
        asked = json.loads(flag.read_text(encoding="utf-8"))
        if not isinstance(asked, dict):
            asked = {}
    except (OSError, json.JSONDecodeError):
        asked = {}
    state = permissions()
    if state["microfono"] is False and not asked.get("microfono") and _mic_status() == 0:
        try:
            from AVFoundation import AVCaptureDevice, AVMediaTypeAudio

            AVCaptureDevice.requestAccessForMediaType_completionHandler_(AVMediaTypeAudio, lambda _ok: None)
            asked["microfono"] = True
        except Exception:
            pass
    if state["accesibilidad"] is False and not asked.get("accesibilidad"):
        try:
            from ApplicationServices import AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt

            AXIsProcessTrustedWithOptions({kAXTrustedCheckOptionPrompt: True})
            asked["accesibilidad"] = True
        except Exception:
            pass
    # La grabación de pantalla se pide en la instalación, en su propio paso. Si no la conceden, no se avisa.
    try:
        flag.parent.mkdir(parents=True, exist_ok=True)
        flag.write_text(json.dumps(asked), encoding="utf-8")
    except OSError:
        pass
    return state


# Ancla del panel en Ajustes del Sistema > Privacidad y seguridad, y el nombre que ve la persona.
_PRIVACY_PANES: dict[str, tuple[str, str]] = {
    "microfono": ("Privacy_Microphone", "Micrófono"),
    "accesibilidad": ("Privacy_Accessibility", "Accesibilidad"),
    "pantalla": ("Privacy_ScreenCapture", "Grabación de pantalla"),
}


def _mac_version() -> tuple[int, int]:
    parts: list[int] = []
    for piece in platform.mac_ver()[0].split("."):
        if not piece.isdigit():
            break
        parts.append(int(piece))
    while len(parts) < 2:
        parts.append(0)
    return parts[0], parts[1]


def _without_microphone(root: Path) -> bool:
    """La persona eligió seguir sin micrófono: no hace falta llevarla a ese panel."""
    from backend.macos import user_dir

    path = user_dir() / "identidad.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError):
        return False
    if not isinstance(data, dict):
        return False
    return str(data.get("sinMicrofono") or "").strip().lower() in {"si", "true", "1"}


def microphone_usage_declared() -> bool | None:
    """True si el .app trae NSMicrophoneUsageDescription. None si no es un bundle o no se pudo leer."""
    from backend.macos import app_bundle

    bundle = app_bundle()
    if bundle is None:
        return None
    try:
        import plistlib

        with (bundle / "Contents" / "Info.plist").open("rb") as handle:
            info = plistlib.load(handle)
    except (OSError, TypeError, ValueError):
        return None
    if not isinstance(info, dict):
        return None
    return bool(str(info.get("NSMicrophoneUsageDescription") or "").strip())


def open_privacy_pane(kind: str) -> bool:
    """Abre Ajustes del Sistema en el panel de ese permiso. Devuelve False si no pudo."""
    anchor, _label = _PRIVACY_PANES.get(kind, _PRIVACY_PANES["microfono"])
    if _mac_version() >= (13, 0):
        url = f"x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?{anchor}"
    else:
        url = f"x-apple.systempreferences:com.apple.preference.security?{anchor}"
    try:
        result = subprocess.run(["/usr/bin/open", url], check=False, timeout=10)
    except (OSError, subprocess.TimeoutExpired):
        return False
    return result.returncode == 0


def _permission_target() -> str:
    """Nombre que macOS muestra en la lista de Privacidad.

    Iniciar Dino.command deja el proceso suelto: macOS no lo anota como Dino ni como Terminal,
    sino como python3.12. En Dino.app el nombre sí es Dino.
    """
    from backend.macos import frozen

    if frozen():
        return "Dino"
    return "python3.12"


def guide_missing_permissions(root: Path) -> str | None:
    """Si falta un permiso al arrancar, abre su panel y devuelve el texto para mostrar.

    Cubre Iniciar Dino.command (el arranque normal) y también Dino.app.
    None si no es macOS, o si lo necesario ya está concedido.
    El micrófono se mira antes de que la ventana lo use.
    """
    if platform.system() != "Darwin":
        return None
    who = _permission_target()
    state = permissions()
    lines: list[str] = []
    panes: list[str] = []
    if not _without_microphone(root):
        if microphone_usage_declared() is False:
            lines.append(
                "Esta copia de Dino no declara el micrófono: falta NSMicrophoneUsageDescription en Info.plist. "
                "macOS no va a dejar conceder el permiso hasta que se exporte de nuevo con esa clave."
            )
            panes.append("microfono")
        elif state["microfono"] is False:
            status = _mic_status()
            if status == 2:
                lines.append(f"macOS tiene bloqueado el micrófono para {who}.")
            elif status == 1:
                lines.append(f"macOS tiene restringido el micrófono para {who}.")
            else:
                lines.append(f"{who} todavía no tiene permiso para usar el micrófono.")
            panes.append("microfono")
    if state["accesibilidad"] is False:
        lines.append(f"{who} no tiene permiso de Accesibilidad.")
        panes.append("accesibilidad")
    if not panes:
        return None
    label = _PRIVACY_PANES[panes[0]][1]
    where = f"Ajustes del Sistema > Privacidad y seguridad > {label}"
    if who == "python3.12":
        lines.append(
            "Dino no aparece en la lista. Como se abre con Iniciar Dino.command, "
            "macOS lo muestra como python3.12."
        )
    if open_privacy_pane(panes[0]):
        lines.append(f"Se abrió {where}. Activa {who} en esa lista.")
    else:
        lines.append(f"Ábrelo tú en {where} y activa {who} en esa lista.")
    if len(panes) > 1:
        others = ", ".join(_PRIVACY_PANES[key][1] for key in panes[1:])
        lines.append(f"También faltan: {others}. Están en el mismo apartado de Privacidad y seguridad.")
    return "\n\n".join(lines)
