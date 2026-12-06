"""Abre Luma en una ventana de escritorio, sin navegador."""

from __future__ import annotations

import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.request
from pathlib import Path

BOOT_STEPS = (
    ("bundle", "1. Revisar carpeta del programa"),
    ("deps", "2. Instalar lo que falte (voz, oído, permisos)"),
    ("local", "3. Comprobar / instalar motor de modelos locales"),
    ("engine", "4. Arrancar el motor"),
    ("window", "5. Abrir Dino"),
)


BOOT_HTML = """<!doctype html><html><head><meta charset="utf-8"><style>
html,body{margin:0;height:100%;background:#0b100d;color:#f3ead8;font:13px -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif;-webkit-user-select:none;cursor:default}
.box{padding:26px 28px;display:flex;flex-direction:column;height:100%;box-sizing:border-box}
h1{margin:0 0 4px;font-size:20px;font-weight:700;color:#a6e3bb}
#status{font-size:14px;font-weight:600;margin-top:14px}
#detail{opacity:.7;margin-top:4px;min-height:17px}
.bar{height:6px;border-radius:6px;background:rgba(255,255,255,.08);margin-top:12px;overflow:hidden}
.bar i{display:block;height:100%;width:0;background:#5fb884;transition:width .2s}
.bar.busy i{width:35%;animation:slide 1.2s ease-in-out infinite}
@keyframes slide{0%{margin-left:-35%}100%{margin-left:100%}}
ul{list-style:none;padding:0;margin:16px 0 0}
li{padding:3px 0;opacity:.55}
li[data-s=run]{opacity:1;color:#ffd27a}
li[data-s=ok]{opacity:.9;color:#a6e3bb}
li[data-s=fail]{opacity:1;color:#ff8a8a}
#error{display:none;margin-top:12px;color:#ff9a9a;white-space:pre-wrap;max-height:90px;overflow:auto}
button{display:none;margin-top:auto;align-self:flex-end;border:0;border-radius:9px;padding:8px 18px;background:#e5404f;color:#fff;font-weight:600}
</style></head><body><div class="box">
<h1>Dino</h1><div id="status">Empezando…</div><div id="detail"></div>
<div class="bar busy" id="bar"><i></i></div><ul id="steps"></ul><div id="error"></div>
<button id="close" onclick="pywebview.api.cerrar()">Cerrar</button></div>
<script>
const STEPS = __STEPS__;
const mark = {pending:"○", run:"◐", ok:"●", fail:"✕"};
async function tick(){
  try{
    const d = await pywebview.api.leer();
    if(d && d.status!==undefined){
      status.textContent = d.status||""; detail.textContent = d.detail||"";
      const p = d.progress; bar.className = (p===null||p===undefined) ? "bar busy" : "bar";
      bar.firstChild.style.width = (p===null||p===undefined) ? "" : Math.round(p*100)+"%";
      steps.innerHTML = STEPS.map(([k,label]) => { const s=(d.steps||{})[k]||"pending"; return `<li data-s="${s}">${mark[s]||"○"} ${label}</li>`; }).join("");
      if(d.fail){ error.style.display="block"; error.textContent=d.error||""; close.style.display="block"; }
    }
  }catch(e){}
  setTimeout(tick, 250);
}
window.addEventListener("pywebviewready", tick);
</script></body></html>"""


def run_boot_ui(status_path: str) -> None:
    """Ventana de arranque en su propio proceso (WKWebView), para no mezclarla con la ventana principal."""
    import webview

    path = Path(status_path)

    class Api:
        def leer(self) -> dict:
            try:
                return json.loads(path.read_text(encoding="utf-8"))
            except Exception:
                return {}

        def cerrar(self) -> None:
            for window in list(webview.windows):
                window.destroy()

    window = webview.create_window(
        "Dino",
        html=BOOT_HTML.replace("__STEPS__", json.dumps(BOOT_STEPS, ensure_ascii=False)),
        js_api=Api(),
        width=460,
        height=400,
        resizable=False,
        frameless=True,
        easy_drag=True,
        on_top=True,
        background_color="#0b100d",
    )

    def watch() -> None:
        while True:
            time.sleep(0.3)
            try:
                data = json.loads(path.read_text(encoding="utf-8"))
            except FileNotFoundError:
                break
            except Exception:
                continue
            if data.get("done"):
                break
        try:
            window.destroy()
        except Exception:
            pass

    webview.start(watch)


def app_root() -> Path:
    from backend.macos import app_root as _mac_root

    return _mac_root()


ROOT = app_root()
from backend.macos import install_error_log, user_dir, write_error

install_error_log()
HOST = "127.0.0.1"
PORT = 8787
def _bundle_stamp() -> str:
    folder = ROOT / "frontend" / "dist" / "assets"
    if folder.is_dir():
        names = sorted(path.name for path in folder.glob("index-*.js"))
        if names:
            return names[-1]
    return "0"


URL = f"http://{HOST}:{PORT}/?b={_bundle_stamp()}"


def _ensure_stdio() -> None:
    """Una app sin consola puede dejar stdout/stderr en None y uvicorn revienta al formatear logs."""
    if sys.stdout is None:
        sys.stdout = open(os.devnull, "w", encoding="utf-8")
    if sys.stderr is None:
        sys.stderr = open(os.devnull, "w", encoding="utf-8")


# Flags de proceso hijo: no exigir __name__ (PyInstaller a veces no es __main__).
_argv1 = sys.argv[1] if len(sys.argv) >= 2 else ""
if _argv1 == "--boot-ui" and len(sys.argv) >= 3:
    run_boot_ui(sys.argv[2])
    raise SystemExit(0)

if _argv1 == "--server":
    os.chdir(ROOT)
    _ensure_stdio()
    import uvicorn as _uvicorn
    from backend.server import app as _app

    _uvicorn.run(_app, host=HOST, port=PORT, log_level="warning", log_config=None)
    raise SystemExit(0)

def alert(message: str, title: str = "Dino") -> None:
    try:
        script = (
            f"display alert {json.dumps(title, ensure_ascii=False)} "
            f"message {json.dumps(message, ensure_ascii=False)} as critical"
        )
        subprocess.run(["/usr/bin/osascript", "-e", script], timeout=600, check=False)
    except Exception:
        print(message, flush=True)


REQUIRED_MODULES = ("uvicorn", "webview", "fastapi", "google.genai", "numpy", "PIL", "pypdf", "soundcard")


def _missing_requirements() -> list[str]:
    from importlib import metadata

    try:
        lines = (ROOT / "backend" / "requirements.txt").read_text(encoding="utf-8").splitlines()
    except OSError:
        return []
    missing = []
    for line in lines:
        spec = line.split("#", 1)[0].strip()
        if not spec:
            continue
        name = re.split(r"[<>=!~\[; ]", spec, maxsplit=1)[0]
        try:
            metadata.version(name)
        except metadata.PackageNotFoundError:
            missing.append(spec)
    return missing


def ensure_libraries(splash: BootSplash | None = None) -> None:
    """Comprueba las librerías de Python y, en la versión de código, instala las que falten."""
    import importlib
    import importlib.util

    if getattr(sys, "frozen", False):
        absent = []
        for name in REQUIRED_MODULES:
            try:
                if importlib.util.find_spec(name) is None:
                    absent.append(name)
            except ImportError:
                absent.append(name)
        if absent:
            print(f"librerías que no vinieron en el paquete: {', '.join(absent)}", flush=True)
        return
    missing = _missing_requirements()
    if not missing:
        return
    venv_python = ROOT / ".venv" / "bin" / "python3"
    if sys.prefix == sys.base_prefix:
        # El Python del sistema/Homebrew no deja instalar librerías (PEP 668): usamos un .venv propio.
        if sys.version_info < (3, 10):
            alert("Dino necesita Python 3.10 o más nuevo. Abre Dino con ./iniciar.sh y él lo instala solo.")
            raise SystemExit(1)
        if not venv_python.is_file():
            _notify_boot("Preparando Dino por primera vez…")
            subprocess.run([sys.executable, "-m", "venv", str(ROOT / ".venv")], check=False, timeout=300)
        if venv_python.is_file() and Path(sys.executable).resolve() != venv_python.resolve():
            os.execv(str(venv_python), [str(venv_python), str(Path(__file__).resolve()), *sys.argv[1:]])
    if splash:
        splash.say("Instalando librerías que faltan…", ", ".join(missing)[:90])
    else:
        _notify_boot("Instalando las librerías que faltan. Puede tardar unos minutos.")
    python = Path(sys.executable)
    try:
        subprocess.run(
            [str(python), "-m", "pip", "install", "--disable-pip-version-check", "-q", "--upgrade", "pip"],
            cwd=str(ROOT),
            capture_output=True,
            timeout=300,
        )
        result = subprocess.run(
            [str(python), "-m", "pip", "install", "--disable-pip-version-check", "-q", *missing],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            timeout=1800,
        )
        if result.returncode != 0:
            print(f"pip no pudo instalar {missing}: {result.stderr[-800:]}", flush=True)
    except (OSError, subprocess.TimeoutExpired) as exc:
        print(f"pip: {exc}", flush=True)
    importlib.invalidate_caches()
    left = _missing_requirements()
    if splash:
        splash.say(
            "Algunas librerías no se instalaron" if left else "Librerías listas",
            "Se intentará de nuevo al abrir." if left else "Todo lo necesario está en este Mac.",
        )
    elif left:
        alert(
            "No pude instalar estas librerías:\n\n- " + "\n- ".join(left)
            + "\n\nRevisa la conexión a internet y vuelve a abrir Dino."
        )
        raise SystemExit(1)


def _notify_boot(message: str) -> None:
    try:
        script = f"display notification {json.dumps(message, ensure_ascii=False)} with title \"Dino\""
        subprocess.run(["/usr/bin/osascript", "-e", script], timeout=10, check=False)
    except Exception:
        print(message, flush=True)


if _argv1 == "--check-libs":
    import importlib

    absent = []
    for _name in REQUIRED_MODULES:
        try:
            importlib.import_module(_name)
        except Exception as _exc:  # noqa: BLE001
            absent.append(f"{_name}: {_exc}")
    if len(sys.argv) >= 3:
        Path(sys.argv[2]).write_text("\n".join(absent), encoding="utf-8")
    raise SystemExit(1 if absent else 0)

USER = user_dir()

if not getattr(sys, "frozen", False):
    ensure_libraries()

import uvicorn
import webview


class BootSplash:
    """Controla la ventana de arranque en otro proceso para no romper pywebview."""

    def __init__(self) -> None:
        self.path: Path | None = None
        self.proc: subprocess.Popen | None = None
        self._alive = False
        self._steps = {key: "pending" for key, _ in BOOT_STEPS}
        self._status = "Empezando…"
        self._detail = ""
        self._progress: float | None = None
        self._error = ""
        self._fail = False

    def _write(self, **extra) -> None:
        if self.path is None:
            return
        payload = {
            "status": self._status,
            "detail": self._detail,
            "progress": self._progress,
            "steps": self._steps,
            "error": self._error,
            "fail": self._fail,
            "done": False,
        }
        payload.update(extra)
        try:
            self.path.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
        except OSError:
            pass

    def open(self) -> None:
        handle, name = tempfile.mkstemp(prefix="dino-boot-", suffix=".json")
        os.close(handle)
        self.path = Path(name)
        self._write()
        if getattr(sys, "frozen", False):
            args = [sys.executable, "--boot-ui", str(self.path)]
        else:
            args = [sys.executable, str(Path(__file__).resolve()), "--boot-ui", str(self.path)]
        try:
            self.proc = subprocess.Popen(args, cwd=str(ROOT))
            self._alive = True
        except Exception:
            self._alive = False
            alert("No pude abrir la ventana de preparación de Dino.")

    def step(self, key: str, state: str = "run") -> None:
        if key not in self._steps:
            return
        if state == "run":
            for other, current in list(self._steps.items()):
                if other != key and current == "run":
                    self._steps[other] = "ok"
        self._steps[key] = state
        self._write()

    def say(self, text: str, detail: str = "") -> None:
        self._status = text
        self._detail = detail
        self._write()

    def progress(self, fraction: float | None = None) -> None:
        self._progress = fraction
        self._write()

    def fail(self, message: str, step_key: str | None = None) -> None:
        if step_key:
            self.step(step_key, "fail")
        self._fail = True
        self._error = message
        self._status = "No se pudo continuar"
        self._detail = "Revisa el error y pulsa Cerrar."
        self._progress = None
        self._write(fail=True)
        if self.proc is not None:
            try:
                self.proc.wait(timeout=600)
            except Exception:
                pass
        self.close()

    def close(self) -> None:
        if not self._alive and self.proc is None:
            return
        self._alive = False
        self._write(done=True)
        if self.proc is not None:
            try:
                self.proc.wait(timeout=2)
            except Exception:
                try:
                    self.proc.terminate()
                except Exception:
                    pass
            self.proc = None
        if self.path is not None:
            try:
                self.path.unlink(missing_ok=True)
            except OSError:
                pass
            self.path = None


def _splash_say(splash: BootSplash | None):
    def say(status: str, detail: str = "", progress: float | None = None) -> None:
        if splash:
            splash.say(status, detail)
            splash.progress(progress)

    return say


def ensure_dependencies(splash: BootSplash | None = None) -> None:
    """Revisa cada pieza que Dino necesita y descarga sola la que falte; nada de esto frena el arranque."""
    from backend import dependencias as deps

    if splash:
        splash.step("deps", "run")
    say = _splash_say(splash)
    pending: list[str] = []
    for label, ready, install in (
        ("el oído para despertar", deps.vosk_ready, deps.ensure_vosk),
    ):
        if ready(ROOT):
            continue
        say(f"Falta {label}", "Descargándolo…", None)
        try:
            install(ROOT, say)
        except Exception as exc:  # noqa: BLE001
            print(f"{label}: {exc}", flush=True)
        if not ready(ROOT):
            pending.append(label)
    if pending:
        say("Faltan piezas por ahora", "Sin internet: " + ", ".join(pending) + ". Se reintenta al abrir.", None)
    else:
        say("Todo instalado", "", None)
    if splash:
        splash.step("deps", "fail" if pending else "ok")


def ensure_bundle(splash: BootSplash | None = None) -> None:
    if splash:
        splash.step("bundle", "run")
        splash.say("Revisando la carpeta de Dino…", "Interfaz, datos y librerías.")
    if not (ROOT / "frontend" / "dist" / "index.html").exists():
        if getattr(sys, "frozen", False):
            raise RuntimeError(
                "Falta la interfaz (frontend/dist).\n"
                "Vuelve a descargar Dino.app: el paquete está incompleto."
            )
        from backend.dependencias import ensure_frontend

        try:
            ensure_frontend(ROOT, _splash_say(splash))
        except Exception as exc:
            raise RuntimeError(f"No pude construir la interfaz.\n\n{exc}") from exc
    if splash:
        splash.say("Archivos listos", "El paquete de Dino está completo.")
        splash.step("bundle", "ok")


def _ensure_espeak(splash: BootSplash | None) -> None:
    """Si falta el idioma con el que la voz pronuncia, lo descarga en user/voz."""
    try:
        from backend.espeak_data import ensure_espeak_data, espeak_ready

        user = USER
        if espeak_ready(user):
            return
        if splash:
            splash.say("Falta el idioma de la voz", "Descargándolo para poder hablar en este PC.")
            splash.progress(0)

        def on_progress(percent: int) -> None:
            if splash:
                splash.say("Descargando el idioma de la voz…", f"{percent}%")
                splash.progress(percent / 100)

        ensure_espeak_data(user, on_progress)
        if splash:
            splash.progress(None)
            splash.say("Idioma de la voz listo", "Ya puede hablar en este PC.")
    except Exception as exc:
        print(f"idioma de la voz: {exc}", flush=True)
        if splash:
            splash.progress(None)
            splash.say("Sin el idioma de la voz por ahora", "Se intentará de nuevo al hablar.")


def ensure_local_engine(splash: BootSplash | None = None) -> None:
    """El motor llama.cpp va en user/motor; los modelos de IA los descarga el usuario en Ajustes."""
    if splash:
        splash.step("local", "run")
        splash.say("Comprobando el motor de modelos locales…", "llama.cpp, para usar modelos en este PC.")
    try:
        import backend.motor_local as motor

        motor.configure(USER)
        _ensure_espeak(splash)
        if not motor.runtime_installed():
            if splash:
                splash.say("Falta un componente del sistema", "Instalándolo para poder usar modelos en este Mac.")
                splash.progress(0)

            def on_runtime(percent: int) -> None:
                if splash:
                    splash.say("Instalando un componente del sistema…", f"{percent}%")
                    splash.progress(percent / 100)

            motor.install_runtime(on_runtime)
            if splash:
                splash.progress(None)
        if motor.engine_installed():
            if splash:
                splash.say("Motor local listo", "Ya está instalado en este PC.")
                splash.step("local", "ok")
            return
        if splash:
            splash.say("Falta el motor local", "Descargando llama.cpp…")
            splash.progress(0)
        size_mb = motor.ENGINE_BYTES / (1024 * 1024)

        def on_progress(percent: int) -> None:
            if splash:
                splash.say("Descargando el motor local…", f"{percent}% · {size_mb:.0f} MB")
                splash.progress(percent / 100)

        motor.ensure_engine(on_progress)
        if splash:
            splash.progress(None)
            splash.say("Motor local instalado", "Continúo abriendo Dino…")
            splash.step("local", "ok")
    except Exception as exc:
        print(f"motor local: {exc}", flush=True)
        if splash:
            splash.progress(None)
            splash.say("Sin motor local por ahora", "Se instalará cuando elijas un modelo local.")
            splash.step("local", "fail")


def port_busy() -> bool:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.settimeout(0.4)
        return sock.connect_ex((HOST, PORT)) == 0


def serve() -> None:
    os.chdir(ROOT)
    _ensure_stdio()
    if getattr(sys, "frozen", False):
        from backend.server import app

        uvicorn.run(app, host=HOST, port=PORT, log_level="warning", log_config=None)
        return
    uvicorn.run("backend.server:app", host=HOST, port=PORT, log_level="warning")


IPC_PATH = ROOT / "data" / "desktop-ipc.json"


def request_desktop(command: str) -> None:
    try:
        IPC_PATH.parent.mkdir(parents=True, exist_ok=True)
        IPC_PATH.write_text(json.dumps({"cmd": command, "t": time.time()}), encoding="utf-8")
    except OSError:
        pass


def watch_desktop_ipc() -> None:
    while True:
        try:
            if IPC_PATH.is_file():
                raw = IPC_PATH.read_text(encoding="utf-8")
                try:
                    IPC_PATH.unlink(missing_ok=True)
                except OSError:
                    pass
                data = json.loads(raw) if raw else {}
                cmd = str((data or {}).get("cmd") or "")
                if cmd == "mostrar":
                    bring_back()
                elif cmd == "fondo":
                    hands_aside()
                elif cmd == "tareas":
                    open_island_tasks()
                elif cmd == "notas-cerrar":
                    close_island_notes()
                elif cmd == "notas":
                    open_island_notes(str((data or {}).get("resalta") or ""), str((data or {}).get("orden") or ""))
                elif cmd == "tarea-aviso":
                    announce_tasks(list((data or {}).get("avisos") or []))
                elif cmd == "reunion-inicio":
                    threading.Thread(target=hang_up_for_meeting, daemon=True).start()
        except Exception:
            traceback.print_exc()
        time.sleep(0.2)


def start_engine() -> None:
    """En la app empaquetada el motor va en otro proceso: vosk/onnx junto a la ventana pueden cerrarse solos."""
    if getattr(sys, "frozen", False):
        state["engine"] = subprocess.Popen([sys.executable, "--server"], cwd=str(ROOT))
        return
    threading.Thread(target=serve, daemon=True).start()
    state["engine"] = None


def stop_engine() -> None:
    proc = state.get("engine")
    state["engine"] = None
    if proc is None:
        return
    try:
        proc.terminate()
        proc.wait(timeout=3)
    except Exception:
        try:
            proc.kill()
        except Exception:
            pass


def wait_ready(splash: BootSplash | None = None) -> None:
    health = f"http://{HOST}:{PORT}/api/health"
    for index in range(80):
        if splash and index % 4 == 0:
            splash.step("engine", "run")
            splash.say("Arrancando el motor…", "Esperando a que el servidor esté listo.")
        try:
            with urllib.request.urlopen(health, timeout=0.5) as response:
                if response.status == 200:
                    if splash:
                        splash.step("engine", "ok")
                    return
        except Exception:
            time.sleep(0.25)
    raise RuntimeError("El servidor de Dino no respondió a tiempo.")


def window_title() -> str:
    path = USER / "identidad.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        mascot = data.get("mascota")
        if mascot == "nova":
            mascot = "atlas"
        name = str(data.get("nombre", "")).strip()
        names = {"luna": "Luna", "dino": "Dino", "panter": "Panter", "atlas": "Atlas"}
        if mascot not in names or name.lower() == "sara ia":
            mascot = "dino"
            if name.lower() == "sara ia":
                name = ""
        state["mascot"] = mascot
        if not name:
            name = names.get(state["mascot"], "Dino")
        return name
    except (OSError, json.JSONDecodeError, TypeError):
        state["mascot"] = "dino"
        return "Dino"


def _set_prop(target, name: str, value) -> None:
    try:
        setattr(target, name, value)
    except Exception:
        getattr(target, f"set_{name}")(value)


def allow_microphone() -> None:
    """Deja que la interfaz local use micrófono y cámara sin preguntar cada vez (WKWebView, macOS 12+).

    macOS igual pide su propio permiso la primera vez (Info.plist lleva la explicación).
    """
    try:
        import objc
        from webview.platforms.cocoa import BrowserView
    except Exception:
        return
    delegate = BrowserView.BrowserDelegate
    name = "webView_requestMediaCapturePermissionForOrigin_initiatedByFrame_type_decisionHandler_"
    if hasattr(delegate, name):
        return
    allowed = ("127.0.0.1", "localhost")

    def grant(self, webview_, origin, frame, kind, handler):
        try:
            host = str(origin.host() or "")
        except Exception:
            host = ""
        handler(1 if host in allowed else 0)  # WKPermissionDecisionGrant / Deny

    try:
        objc.classAddMethods(
            delegate,
            [
                objc.selector(
                    grant,
                    selector=b"webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:",
                    signature=b"v@:@@@q@?",
                )
            ],
        )
    except Exception:
        traceback.print_exc()


def install_dock_reopen() -> None:
    """Clic en el icono del Dock con la ventana escondida: vuelve a mostrar Dino."""
    try:
        import objc
        from webview.platforms.cocoa import BrowserView
    except Exception:
        return
    delegate = BrowserView.AppDelegate
    if hasattr(delegate, "applicationShouldHandleReopen_hasVisibleWindows_"):
        return

    def reopen(self, app, visible):
        threading.Thread(target=bring_back, daemon=True).start()
        return True

    try:
        objc.classAddMethods(
            delegate,
            [objc.selector(reopen, selector=b"applicationShouldHandleReopen:hasVisibleWindows:", signature=b"Z@:@Z")],
        )
    except Exception:
        traceback.print_exc()

ISLAND_W = 440
ISLAND_H = 72
ISLAND_TASKS_H = 440
ISLAND_TITLE = "Luna isla"

state: dict = {"main": None, "island": None, "tray": None, "quitting": False, "away": False, "last": {}, "tampered": False}
island_lock = threading.Lock()
level_lock = threading.Lock()


class MainApi:
    def estado(self, data: dict) -> None:
        state["last"] = data if isinstance(data, dict) else {}
        mascot = state["last"].get("mascota")
        name = state["last"].get("name")
        if mascot == "nova":
            mascot = "atlas"
        if isinstance(name, str) and name.strip().lower() == "sara ia":
            mascot = "dino"
            name = "Dino"
        if mascot in ("luna", "dino", "panter", "atlas") and isinstance(name, str) and name:
            set_mascot(mascot, name)
        push_island()

    def nivel(self, who: str, bars: list) -> None:
        island = state["island"]
        if island is None or not state["away"] or not level_lock.acquire(blocking=False):
            return
        try:
            speaker = json.dumps(who if who in ("yo", "ia") else "")
            values = json.dumps([round(min(1.0, max(0.0, float(value))), 2) for value in bars[:12]])
            island.evaluate_js(f"window.__lunaNivel && window.__lunaNivel({speaker}, {values})")
        except Exception:
            pass
        finally:
            level_lock.release()

    def calmar(self, colgar: bool = False) -> None:
        calm_security_alert(bool(colgar))

    def estado_pantalla(self) -> dict:
        """Si macOS ya dejó a Dino ver la pantalla. No muestra ningún aviso."""
        from backend.manos import permisos

        _accesibilidad, pantalla = permisos(pedir=False)
        return {"concedido": bool(pantalla)}

    def pedir_pantalla(self) -> dict:
        """Pide grabación de pantalla en el hilo de la ventana.

        Si se pide desde otro hilo, macOS abre Ajustes y no agrega a Dino a la lista.
        """
        import threading

        from backend.dependencias import open_privacy_pane
        from backend.manos import permisos

        box: dict[str, bool] = {}
        done = threading.Event()

        def ask() -> None:
            try:
                _accesibilidad, pantalla = permisos(pedir=True)
                box["ok"] = bool(pantalla)
            except Exception:
                box["ok"] = False
            finally:
                done.set()

        try:
            from Foundation import NSThread
            from PyObjCTools import AppHelper

            if NSThread.isMainThread():
                ask()
            else:
                AppHelper.callAfter(ask)
                done.wait(120)
        except Exception:
            ask()
        if not box.get("ok"):
            open_privacy_pane("pantalla")
            _accesibilidad, pantalla = permisos(pedir=False)
            box["ok"] = bool(pantalla)
        return {"concedido": bool(box.get("ok"))}

    def elegir_archivos(self) -> list[str]:
        main = state["main"]
        if main is None:
            return []
        try:
            chosen = main.create_file_dialog(webview.FileDialog.OPEN, allow_multiple=True)
        except Exception:
            traceback.print_exc()
            return []
        if not chosen:
            return []
        return [str(path) for path in chosen]

class IslandApi:
    def abrir(self) -> None:
        bring_back()

    def ultimo(self) -> dict:
        return state["last"]

    def forma(self, x: float, y: float, w: float, h: float, scale: float) -> None:
        shape_island(float(x), float(y), float(w), float(h), float(scale))

    def agarrar(self) -> None:
        start_drag()

    def arrastrar(self) -> None:
        drag_island()

    def soltar(self) -> None:
        drag_island()
        save_island_spot()

    def cancelar(self) -> None:
        if state.get("alerta") or state.get("alerta_tipo"):
            state["alerta"] = ""
            state["alerta_tipo"] = ""
            push_island()
        main = state["main"]
        if main is None:
            return
        try:
            main.evaluate_js("window.__lunaCancelar && window.__lunaCancelar()")
        except Exception:
            traceback.print_exc()

    def silenciar(self, apagado: bool) -> None:
        main = state["main"]
        if main is None:
            return
        flag = "true" if apagado else "false"
        state["last"]["mudo"] = bool(apagado)
        push_island()
        try:
            main.evaluate_js(f"window.__lunaMudo && window.__lunaMudo({flag})")
        except Exception:
            traceback.print_exc()

    def llamar(self) -> None:
        main = state["main"]
        if main is None:
            return
        try:
            main.evaluate_js("window.__lunaLlamar && window.__lunaLlamar()")
        except Exception:
            traceback.print_exc()

    def panel(self, alto: float) -> None:
        island = state["island"]
        if island is None:
            return
        height = max(ISLAND_H, min(ISLAND_TASKS_H, int(alto or ISLAND_H)))
        try:
            island.resize(ISLAND_W, height)
        except Exception:
            traceback.print_exc()

    def archivo(self, rutas: list) -> bool:
        main = state["main"]
        clean = [str(item) for item in (rutas or []) if isinstance(item, str) and item.strip()][:10]
        if main is None or not clean:
            return False
        try:
            main.evaluate_js(f"window.__lunaArchivo && window.__lunaArchivo({json.dumps(clean, ensure_ascii=False)})")
        except Exception:
            traceback.print_exc()
            return False
        return True

    def alterado(self) -> None:
        state["tampered"] = True
        state["away"] = False
        island = state["island"]
        if island is not None:
            try:
                island.hide()
            except Exception:
                traceback.print_exc()
        main = state["main"]
        if main is not None:
            try:
                main.show()
                main.restore()
            except Exception:
                traceback.print_exc()


def push_island() -> None:
    island = state["island"]
    if island is None or not state["away"]:
        return
    payload_data = dict(state["last"]) if isinstance(state["last"], dict) else {}
    if state.get("alerta"):
        payload_data["pose"] = "alert"
        payload_data["status"] = state["alerta"]
        payload_data["alerta"] = True
        payload_data["alertaTipo"] = state.get("alerta_tipo") or ""
    payload = json.dumps(payload_data, ensure_ascii=False)
    try:
        island.evaluate_js(f"window.__lunaIsla && window.__lunaIsla({payload})")
    except Exception:
        pass


def open_island_tasks(resalta: str = "") -> None:
    island = state["island"]
    signal = {"t": int(time.time() * 1000), "resalta": resalta}
    state["last"]["tareas"] = signal
    if island is None or not state["away"]:
        return
    try:
        island.evaluate_js(f"window.__lunaTareas && window.__lunaTareas({json.dumps(signal)})")
    except Exception:
        traceback.print_exc()


def open_island_notes(resalta: str = "", orden: str = "") -> None:
    island = state["island"]
    signal = {"t": int(time.time() * 1000), "resalta": resalta, "orden": orden}
    if island is None or not state["away"]:
        return
    try:
        island.evaluate_js(f"window.__lunaNotas && window.__lunaNotas({json.dumps(signal)})")
    except Exception:
        traceback.print_exc()


def close_island_notes() -> None:
    island = state["island"]
    if island is None:
        return
    try:
        island.evaluate_js("window.__lunaNotasCerrar && window.__lunaNotasCerrar()")
    except Exception:
        traceback.print_exc()


def announce_tasks(avisos: list) -> None:
    if not identity_flag("alertaTareas"):
        return
    english = _lang() == "en"
    items = [item for item in avisos if isinstance(item, dict)][:5]
    if not items:
        return
    titles = [str(item.get("titulo") or "").strip() or ("Reminder" if english else "Recordatorio") for item in items]
    spoken = []
    for item, title in zip(items, titles):
        note = str(item.get("nota") or "").strip()
        did = " I already ran its action." if english and item.get("resultado") else (" Ya ejecuté su acción." if item.get("resultado") else "")
        spoken.append(f"{title}{'. ' + note if note else ''}.{did}")
    phrase = ("Reminder: " if english else "Te recuerdo: ") + " ".join(spoken)
    status = ("Reminder: " if english else "Recordatorio: ") + titles[0]
    if items[0].get("frase"):
        phrase = str(items[0]["frase"])
        status = str(items[0].get("estado") or status)
    if len(items) > 1:
        status += f" +{len(items) - 1}"
    if show_security_alert("tarea", status[:60], phrase):
        return
    for item, title in zip(items, titles):
        body = str(item.get("nota") or "").strip() or ("It's time." if english else "Es la hora.")
        result = str(item.get("resultado") or "").strip()
        if result:
            body = f"{body}\n{result[:160]}"
        _notify(("Reminder: " if english else "Recordatorio: ") + title, body[:250])


def island_context_animations_enabled() -> bool:
    try:
        data = json.loads((USER / "identidad.json").read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError):
        return True
    return str(data.get("animacionesIsla") or "si").strip().lower() not in {"no", "false", "0"}


def emit_island_activity(kind: str) -> None:
    island = state["island"]
    if (
        kind not in {"copy"}
        or island is None
        or not state["away"]
        or state["last"].get("llamada")
        or not island_context_animations_enabled()
    ):
        return
    activity = json.dumps(kind)
    nonce = time.time_ns()
    try:
        island.evaluate_js(
            f"window.__lunaActividad && window.__lunaActividad({activity}, {nonce})"
        )
    except Exception:
        pass


def desktop_activity_windows() -> tuple[set[int], set[int]]:
    try:
        import Quartz
    except ImportError:
        return set(), set()
    browsers = {
        "google chrome",
        "safari",
        "firefox",
        "microsoft edge",
        "brave browser",
        "opera",
        "opera gx",
        "vivaldi",
        "arc",
        "chromium",
    }
    browser_windows: set[int] = set()
    copy_windows: set[int] = set()
    options = Quartz.kCGWindowListOptionOnScreenOnly | Quartz.kCGWindowListExcludeDesktopElements
    for info in Quartz.CGWindowListCopyWindowInfo(options, Quartz.kCGNullWindowID) or []:
        if int(info.get("kCGWindowLayer", 1)) != 0:
            continue
        number = int(info.get("kCGWindowNumber", 0))
        owner = str(info.get("kCGWindowOwnerName") or "").lower()
        name = str(info.get("kCGWindowName") or "").lower()
        if owner == "finder" and ("copy" in name or "copia" in name or "copiando" in name):
            copy_windows.add(number)
        elif owner in browsers:
            browser_windows.add(number)
    return browser_windows, copy_windows


def watch_desktop_activity() -> None:
    try:
        previous_browsers, previous_copies = desktop_activity_windows()
        last_emit = {"browser": 0.0, "copy": 0.0}
        while not state["quitting"]:
            time.sleep(1.25)
            browsers, copies = desktop_activity_windows()
            now = time.monotonic()
            if browsers - previous_browsers and now - last_emit["browser"] > 12:
                emit_island_activity("browser")
                last_emit["browser"] = now
            if copies - previous_copies and now - last_emit["copy"] > 12:
                emit_island_activity("copy")
                last_emit["copy"] = now
            previous_browsers, previous_copies = browsers, copies
    except Exception:
        traceback.print_exc()


def hide_from_taskbar(title: str) -> None:
    """En macOS la isla no sale en el Dock; aquí se deja visible en todos los escritorios y sobre pantalla completa."""
    island = state.get("island")
    if island is None:
        return

    def apply() -> None:
        try:
            import AppKit

            window = getattr(island, "native", None)
            if window is None:
                return
            window.setCollectionBehavior_(
                AppKit.NSWindowCollectionBehaviorCanJoinAllSpaces
                | AppKit.NSWindowCollectionBehaviorStationary
                | AppKit.NSWindowCollectionBehaviorFullScreenAuxiliary
                | AppKit.NSWindowCollectionBehaviorIgnoresCycle
            )
            window.setHidesOnDeactivate_(False)
            window.setLevel_(AppKit.NSStatusWindowLevel)
        except Exception:
            traceback.print_exc()

    _on_main(apply)


def _on_main(func) -> None:
    try:
        from PyObjCTools import AppHelper

        AppHelper.callAfter(func)
    except Exception:
        traceback.print_exc()


def shape_island(x: float, y: float, w: float, h: float, scale: float) -> None:
    """En macOS la ventana es transparente: solo se recuerda dónde está la píldora."""
    if w <= 0 or h <= 0:
        return
    state["pill"] = (round(x), round(y), round(w), round(h))


ISLAND_SPOT = USER / "isla.json"
drag: dict = {}


def _island_hwnd():
    """La ventana de la isla (pywebview), o None."""
    return state.get("island")


def _cursor() -> tuple[int, int]:
    """Posición del puntero con origen arriba a la izquierda, igual que window.move."""
    try:
        import Quartz

        point = Quartz.CGEventGetLocation(Quartz.CGEventCreate(None))
        return int(point.x), int(point.y)
    except Exception:
        return 0, 0


def _window_spot(hwnd) -> tuple[int, int]:
    try:
        return int(hwnd.x), int(hwnd.y)
    except Exception:
        return 0, 0


def _place(hwnd, x: int, y: int) -> None:
    try:
        hwnd.move(int(x), int(y))
    except Exception:
        traceback.print_exc()


def start_drag() -> None:
    hwnd = _island_hwnd()
    if not hwnd:
        drag.clear()
        return
    drag.update(hwnd=hwnd, cursor=_cursor(), window=_window_spot(hwnd))


def drag_island() -> None:
    if not drag.get("hwnd"):
        return
    cx, cy = _cursor()
    sx, sy = drag["cursor"]
    wx, wy = drag["window"]
    _place(drag["hwnd"], wx + cx - sx, wy + cy - sy)


def save_island_spot() -> None:
    hwnd = drag.get("hwnd")
    drag.clear()
    if not hwnd:
        return
    x, y = _window_spot(hwnd)
    try:
        ISLAND_SPOT.parent.mkdir(parents=True, exist_ok=True)
        ISLAND_SPOT.write_text(json.dumps({"x": x, "y": y}), encoding="utf-8")
    except OSError:
        traceback.print_exc()


def saved_island_spot() -> tuple[int, int] | None:
    try:
        data = json.loads(ISLAND_SPOT.read_text(encoding="utf-8"))
        x, y = int(data["x"]), int(data["y"])
    except (OSError, ValueError, KeyError, TypeError):
        return None
    try:
        screens = list(webview.screens)
    except Exception:
        screens = []
    for screen in screens:
        left = int(getattr(screen, "x", 0) or 0)
        top = int(getattr(screen, "y", 0) or 0)
        if left <= x + 40 < left + int(screen.width) and top <= y + 20 < top + int(screen.height):
            return x, y
    return None if screens else (x, y)


def restore_island_spot() -> None:
    spot = saved_island_spot()
    hwnd = _island_hwnd()
    if spot and hwnd:
        _place(hwnd, *spot)


def island_position() -> tuple[int, int]:
    try:
        screen = webview.screens[0]
        return max(0, (screen.width - ISLAND_W) // 2), 6
    except Exception:
        return 600, 6


def show_island() -> None:
    with island_lock:
        island = state["island"]
        if island is None:
            x, y = island_position()
            island = webview.create_window(
                ISLAND_TITLE,
                URL + "&isla=1",
                js_api=IslandApi(),
                width=ISLAND_W,
                height=ISLAND_H,
                x=x,
                y=y,
                resizable=False,
                frameless=True,
                easy_drag=False,
                shadow=False,
                on_top=True,
                focus=False,
                transparent=True,
                background_color="#000000",
            )
            state["island"] = island
            island.events.closing += lambda: state["quitting"]
            island.events.loaded += push_island

            def settle() -> None:
                for _ in range(40):
                    if island.events.shown.is_set():
                        break
                    time.sleep(0.1)
                time.sleep(0.2)
                restore_island_spot()
                hide_from_taskbar(ISLAND_TITLE)
                if not state["away"]:
                    island.hide()

            threading.Thread(target=settle, daemon=True).start()
            return
        island.show()
        hide_from_taskbar(ISLAND_TITLE)
    push_island()


def glow_spot() -> tuple[int, int, int, int, str] | None:
    pill = state.get("pill")
    island = _island_hwnd()
    if not pill or not state["away"] or drag.get("hwnd") or island is None:
        return None
    wx, wy = _window_spot(island)
    left, top, width, height = pill
    if state.get("alerta"):
        color = "recordatorio" if state.get("alerta_tipo") == "tarea" else "alerta"
    else:
        color = state.get("mascot") or "luna"
    return wx + left, wy + top, width, height, color


def local_setup_needed() -> bool:
    user = USER
    identity = user / "identidad.json"
    keys = user / "claves.json"
    try:
        stored = json.loads(identity.read_text(encoding="utf-8")) if identity.is_file() else {}
    except (OSError, json.JSONDecodeError, TypeError):
        stored = {}
    if str(stored.get("configurado") or "").strip().lower() in {"si", "true", "1"}:
        return False
    if not user.exists() or not identity.is_file() or not keys.is_file():
        return True
    if str(stored.get("terminos") or "").strip().lower() not in {"si", "true", "1"}:
        return True
    mic = str(stored.get("microfono") or "").strip()
    no_mic = str(stored.get("sinMicrofono") or "").strip().lower() in {"si", "true", "1"}
    if not no_mic and not mic:
        return True
    try:
        raw = json.loads(keys.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError):
        return True
    if not isinstance(raw, dict):
        return True
    if not (str(raw.get("gemini") or "").strip() or str(raw.get("openai") or "").strip()):
        return True
    return False


def _clean_local_pc_token(value: str) -> str:
    text = " ".join((value or "").strip().split())
    bad = {
        "",
        "none",
        "null",
        "n/a",
        "na",
        "0",
        "default string",
        "defaultstring",
        "to be filled by o.e.m.",
        "to be filled by oem",
        "system serial number",
        "system manufacturer",
        "o.e.m.",
        "oem",
    }
    if text.lower() in bad:
        return ""
    return text[:128]


def local_saved_pc_id() -> str:
    user = USER
    for path in (user / "pc.json", user / "identidad.json"):
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError, TypeError, AttributeError):
            continue
        if not isinstance(data, dict):
            continue
        token = _clean_local_pc_token(str(data.get("pcId") or data.get("registroPcId") or ""))
        if token:
            return token
    return ""


def local_detect_pc_id() -> str:
    """Número de serie o UUID del Mac (IOPlatformExpertDevice)."""
    try:
        completed = subprocess.run(
            ["/usr/sbin/ioreg", "-rd1", "-c", "IOPlatformExpertDevice"],
            capture_output=True,
            text=True,
            timeout=8,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return ""
    for key in ("IOPlatformSerialNumber", "IOPlatformUUID"):
        match = re.search(rf'"{key}"\s*=\s*"([^"]+)"', completed.stdout or "")
        token = _clean_local_pc_token(match.group(1) if match else "")
        if token:
            return token
    return ""


def local_pc_mismatch() -> bool:
    saved = local_saved_pc_id()
    if not saved:
        return False
    current = local_detect_pc_id()
    if not current:
        return False
    return saved.casefold() != current.casefold()


def island_enabled() -> bool:
    if local_setup_needed() or local_pc_mismatch():
        return False
    try:
        data = json.loads((USER / "identidad.json").read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError):
        return False
    return str(data.get("isla") or "si").strip().lower() not in {"no", "false", "0"}


def hands_aside() -> bool:
    if not island_enabled() or state["away"]:
        return False
    go_background()
    return True


def go_background() -> None:
    main = state["main"]
    state["away"] = True
    if main is not None:
        main.hide()
    if island_enabled():
        show_island()
        return
    island = state["island"]
    if island is not None:
        try:
            island.hide()
        except Exception:
            pass


def bring_back() -> None:
    calm_security_alert(True)
    state["away"] = False
    island = state["island"]
    if island is not None:
        island.hide()
    main = state["main"]
    if main is not None:
        main.show()
        main.restore()
        try:
            # Si borraron user/ o falta el setup, la ventana vieja sigue con chats
            # en memoria. Hay que recargar para mostrar la configuración inicial.
            if local_setup_needed():
                main.evaluate_js("window.location.replace(window.location.pathname)")
        except Exception:
            traceback.print_exc()


def quit_all() -> None:
    state["quitting"] = True
    tray = state["tray"]
    if tray is not None:
        tray.stop()
    stop_engine()
    for window in list(webview.windows):
        try:
            window.destroy()
        except Exception:
            pass
    time.sleep(1.5)
    os._exit(0)


def mascot_art(mascot: str = "luna"):
    if mascot == "dino":
        return dino_icon()
    if mascot == "panter":
        return panter_icon()
    if mascot == "atlas":
        return atlas_icon()
    return luna_icon()


def tray_image(mascot: str = "luna"):
    from PIL import Image

    return mascot_art(mascot).resize((64, 64), Image.Resampling.LANCZOS)


def taskbar_icon_path(mascot: str = "luna"):
    folder = ROOT / "data" / "icons"
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / f"{mascot}.png"
    mascot_art(mascot).save(path, format="PNG")
    return path


def claim_taskbar_identity() -> None:
    """En macOS la identidad la da el bundle (Info.plist); no hace falta nada aquí."""
    return


def apply_window_icon(mascot: str, title: str = "") -> None:
    """Pone la mascota como icono del Dock."""
    path = str(taskbar_icon_path(mascot))

    def apply() -> None:
        try:
            import AppKit

            image = AppKit.NSImage.alloc().initWithContentsOfFile_(path)
            if image is not None:
                AppKit.NSApplication.sharedApplication().setApplicationIconImage_(image)
        except Exception:
            traceback.print_exc()

    _on_main(apply)


def luna_icon():
    from PIL import Image, ImageDraw

    size = 256
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(canvas)

    def dot(x, y, r, color, outline=None, width=0):
        draw.ellipse((x - r, y - r, x + r, y + r), fill=color, outline=outline, width=width)

    dot(128, 140, 108, (170, 180, 212, 255), (140, 152, 196, 255), 6)
    dot(120, 130, 92, (238, 241, 250, 255))
    for x, y, r in ((184, 82, 16), (60, 196, 13), (176, 206, 10), (70, 96, 9)):
        dot(x, y, r, (194, 202, 227, 255))
    for x in (90, 166):
        draw.ellipse((x - 18, 112, x + 18, 156), fill=(20, 27, 68, 255))
        dot(x + 7, 124, 7, (255, 255, 255, 255))
    for x in (60, 196):
        draw.ellipse((x - 16, 160, x + 16, 174), fill=(255, 154, 174, 160))
    draw.chord((106, 150, 150, 196), 0, 180, fill=(74, 47, 87, 255))
    dot(150, 22, 20, (255, 226, 154, 255))
    dot(162, 14, 17, (0, 0, 0, 0))
    return canvas


def dino_icon():
    from PIL import Image, ImageDraw

    size = 256
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(canvas)

    def dot(x, y, r, color):
        draw.ellipse((x - r, y - r, x + r, y + r), fill=color)

    draw.polygon([(78, 78), (52, 28), (108, 70)], fill=(246, 165, 74, 255))
    draw.polygon([(96, 72), (128, 4), (160, 72)], fill=(255, 210, 122, 255))
    draw.polygon([(148, 70), (204, 28), (178, 78)], fill=(246, 165, 74, 255))
    for x, y, r in ((170, 62, 22), (204, 94, 20), (220, 136, 17)):
        dot(x, y, r, (246, 165, 74, 255))
    dot(128, 142, 96, (95, 184, 132, 255))
    dot(116, 126, 74, (166, 227, 187, 255))
    draw.ellipse((84, 186, 172, 234), fill=(255, 241, 207, 255))
    for x in (94, 162):
        draw.ellipse((x - 14, 114, x + 14, 150), fill=(43, 29, 20, 255))
        dot(x + 5, 124, 6, (255, 255, 255, 255))
    for x in (66, 190):
        draw.ellipse((x - 15, 156, x + 15, 168), fill=(255, 148, 136, 150))
    draw.arc((108, 148, 148, 176), 20, 160, fill=(122, 52, 36, 255), width=7)
    return canvas


def panter_icon():
    from PIL import Image, ImageDraw

    size = 256
    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(canvas)
    rim = (120, 104, 136, 255)
    fur = (43, 38, 49, 255)

    def dot(x, y, r, color, outline=None, width=0):
        draw.ellipse((x - r, y - r, x + r, y + r), fill=color, outline=outline, width=width)

    for x in (56, 200):
        dot(x, 58, 42, fur, rim, 6)
        dot(x + (8 if x < 128 else -8), 64, 24, (242, 160, 174, 255))
    draw.ellipse((14, 44, 242, 236), fill=fur, outline=rim, width=6)
    for x in (88, 168):
        dot(x, 132, 30, (246, 234, 216, 255))
        dot(x, 134, 25, (200, 132, 28, 255))
        dot(x, 134, 14, (28, 15, 6, 255))
        dot(x + 8, 124, 7, (255, 255, 255, 255))
    draw.polygon([(116, 170), (140, 170), (128, 184)], fill=(240, 138, 156, 255))
    draw.arc((104, 178, 128, 200), 20, 160, fill=(231, 185, 196, 255), width=5)
    draw.arc((128, 178, 152, 200), 20, 160, fill=(231, 185, 196, 255), width=5)
    return canvas


def atlas_icon():
    from PIL import Image, ImageDraw, ImageFilter

    size = 256
    glow = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    ImageDraw.Draw(glow).ellipse((40, 40, 216, 216), fill=(92, 182, 194, 150))
    canvas = glow.filter(ImageFilter.GaussianBlur(18))
    draw = ImageDraw.Draw(canvas)
    draw.arc((14, 30, 242, 226), 200, 330, fill=(255, 138, 42, 255), width=12)
    draw.arc((14, 30, 242, 226), 20, 120, fill=(255, 138, 42, 255), width=10)
    draw.ellipse((62, 62, 194, 194), fill=(10, 34, 40, 255), outline=(200, 246, 255, 255), width=8)
    draw.ellipse((84, 80, 168, 150), fill=(140, 196, 202, 200))
    draw.ellipse((100, 88, 136, 116), fill=(230, 251, 255, 255))
    return canvas


def set_mascot(mascot: str, name: str) -> None:
    if mascot == state.get("mascot") and name == state.get("name"):
        return
    previous = state.get("name") or ""
    state["mascot"] = mascot
    state["name"] = name
    apply_window_icon(mascot, previous)
    main_window = state["main"]
    if main_window is not None:
        try:
            main_window.set_title(name)
        except Exception:
            pass
    tray = state["tray"]
    if tray is not None:

        def update() -> None:
            try:
                tray.icon = tray_image(mascot)
                tray.title = name
                tray.update_menu()
            except Exception:
                traceback.print_exc()

        _on_main(update)


def start_tray(title: str) -> None:
    """Icono en la barra de menús. En macOS pystray comparte el bucle de la app (run_detached)."""
    try:
        import pystray
    except ImportError:
        return

    menu = pystray.Menu(
        pystray.MenuItem(lambda _item: f"Abrir {state.get('name') or title}", lambda: bring_back(), default=True),
        pystray.MenuItem("Salir", lambda: threading.Thread(target=quit_all, daemon=True).start()),
    )
    try:
        tray = pystray.Icon("luna", tray_image(state.get("mascot") or "luna"), title, menu)
        tray.run_detached()
    except Exception:
        traceback.print_exc()
        return
    state["tray"] = tray


def identity_flag(key: str) -> bool:
    try:
        data = json.loads((USER / "identidad.json").read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError):
        return True
    return str(data.get(key) or "si").strip().lower() not in {"no", "false", "0"}


def _lang() -> str:
    last = state.get("last") if isinstance(state.get("last"), dict) else {}
    return "en" if last.get("idioma") == "en" else "es"


ALERT_LIGHT_SECONDS = 15


def calm_security_alert(hangup: bool = False) -> None:
    if not state.get("alerta") and not state.get("alerta_tipo"):
        return
    state["alerta"] = ""
    state["alerta_tipo"] = ""
    state["alerta_hasta"] = 0
    push_island()
    if not hangup:
        return
    main = state["main"]
    if main is None:
        return
    try:
        main.evaluate_js("window.__lunaCancelar && window.__lunaCancelar()")
    except Exception:
        traceback.print_exc()


def expire_security_alert() -> None:
    until = float(state.get("alerta_hasta") or 0)
    if state.get("alerta") and until and time.monotonic() >= until:
        calm_security_alert(False)


def watch_alert_light() -> None:
    while not state["quitting"]:
        time.sleep(0.4)
        try:
            expire_security_alert()
        except Exception:
            traceback.print_exc()


def show_security_alert(kind: str, status: str, phrase: str) -> bool:
    if _assistant_busy():
        return False
    if state["away"] and island_enabled():
        state["alerta"] = status
        state["alerta_tipo"] = kind
        state["alerta_hasta"] = time.monotonic() + ALERT_LIGHT_SECONDS
        push_island()
        main = state["main"]
        if main is None:
            return False
        try:
            urllib.request.urlopen(
                urllib.request.Request(
                    f"http://{HOST}:{PORT}/api/aviso-isla",
                    data=json.dumps({"texto": phrase}).encode("utf-8"),
                    headers={"Content-Type": "application/json"},
                    method="POST",
                ),
                timeout=2,
            )
            main.evaluate_js("window.__lunaAvisar && window.__lunaAvisar()")
        except Exception:
            traceback.print_exc()
            return False
        return True
    _notify(status, phrase)
    return True


def clear_security_alert(kind: str) -> None:
    if state.get("alerta_tipo") != kind:
        return
    state["alerta"] = ""
    state["alerta_tipo"] = ""
    push_island()


def silence_security_alert(kind: str) -> None:
    if state.get("alerta_tipo") != kind:
        return
    state["alerta"] = ""
    state["alerta_tipo"] = ""
    push_island()
    main = state["main"]
    if main is None:
        return
    try:
        main.evaluate_js("window.__lunaCancelar && window.__lunaCancelar()")
    except Exception:
        traceback.print_exc()


def meeting_active() -> bool:
    try:
        with urllib.request.urlopen(f"http://{HOST}:{PORT}/api/reunion", timeout=1.5) as response:
            return bool(json.loads(response.read().decode("utf-8")).get("reunion"))
    except Exception:
        return False


def hang_up_for_meeting() -> None:
    # Deja que el asistente termine de confirmar antes de colgar.
    time.sleep(3)
    for _ in range(16):
        time.sleep(0.5)
        last = state.get("last") if isinstance(state.get("last"), dict) else {}
        if not last.get("llamada"):
            return
        if str(last.get("pose") or "") not in {"talking", "thinking", "working"}:
            break
    main = state["main"]
    if main is None or not meeting_active():
        return
    try:
        main.evaluate_js("window.__lunaCancelar && window.__lunaCancelar()")
    except Exception:
        traceback.print_exc()


def _assistant_busy() -> bool:
    if meeting_active():
        return True
    last = state.get("last") if isinstance(state.get("last"), dict) else {}
    if last.get("llamada"):
        return True
    if str(last.get("pose") or "") in {"thinking", "talking", "transcribing", "writing", "working"}:
        return True
    if state["away"]:
        return False
    try:
        import AppKit

        return bool(AppKit.NSApplication.sharedApplication().isActive())
    except Exception:
        return False


def _notify(title: str, message: str) -> None:
    script = (
        f"display notification {json.dumps(message, ensure_ascii=False)} "
        f"with title {json.dumps(title, ensure_ascii=False)}"
    )
    try:
        subprocess.run(["/usr/bin/osascript", "-e", script], timeout=10, check=False)
    except Exception:
        traceback.print_exc()


def main() -> None:
    os.chdir(ROOT)
    from backend.arranque import repair_startup

    repair_startup()
    splash = BootSplash()
    if os.environ.get("DINO_NO_SPLASH") != "1":
        splash.open()
    fail_step = "bundle"
    try:
        fail_step = "bundle"
        ensure_bundle(splash)
        if getattr(sys, "frozen", False):
            ensure_libraries(splash if splash._alive else None)
        fail_step = "deps"
        ensure_dependencies(splash if splash._alive else None)
        fail_step = "local"
        ensure_local_engine(splash if splash._alive else None)
        if splash._alive:
            splash.step("engine", "run")
            splash.say("Preparando la ventana…", "Micrófono y escritorio.")
        allow_microphone()
        install_dock_reopen()

        if port_busy():
            splash.close()
            try:
                urllib.request.urlopen(
                    urllib.request.Request(f"http://{HOST}:{PORT}/api/mostrar", data=b"", method="POST"),
                    timeout=2,
                )
            except Exception:
                pass
            os._exit(0)

        if splash._alive:
            splash.say("Iniciando Dino…", "Levantando el servidor local.")
        threading.Thread(target=watch_desktop_ipc, daemon=True).start()
        start_engine()
        fail_step = "engine"
        wait_ready(splash)
        if splash._alive:
            splash.step("window", "run")
            splash.say("Listo", "Abriendo la ventana…")
            splash.step("window", "ok")
            time.sleep(0.25)
        splash.close()
    except SystemExit:
        splash.close()
        raise
    except Exception as exc:
        message = str(exc) or "Error desconocido al abrir Dino."
        try:
            write_error(traceback.format_exc(), "dino")
        except OSError:
            pass
        if splash._alive:
            splash.fail(message, fail_step)
        else:
            alert(f"No pude abrir Dino.\n\n{message}")
        raise SystemExit(1) from exc

    title = window_title()
    state["name"] = title
    start_away = "--inicio" in sys.argv and island_enabled()
    main_window = webview.create_window(
        title,
        URL,
        js_api=MainApi(),
        width=1180,
        height=800,
        min_size=(560, 620),
        hidden=start_away,
        focus=not start_away,
        background_color={"dino": "#0b100d", "panter": "#0d0b12", "atlas": "#071418"}.get(state.get("mascot"), "#0a0d1a"),
        text_select=True,
    )
    state["main"] = main_window

    def on_closing() -> bool:
        if state["quitting"]:
            return True
        threading.Thread(target=go_background, daemon=True).start()
        return False

    main_window.events.closing += on_closing
    main_window.events.shown += lambda: apply_window_icon(state.get("mascot") or "luna", title)
    start_tray(title)
    threading.Thread(target=watch_desktop_activity, daemon=True).start()
    threading.Thread(target=watch_alert_light, daemon=True).start()

    def open_quietly() -> None:
        if start_away:
            go_background()

    try:
        webview.start(
            open_quietly,
            gui="cocoa",
            private_mode=False,
            storage_path=str(ROOT / "data" / "webview"),
        )
    except Exception:
        raise
    stop_engine()
    os._exit(0)


if __name__ == "__main__":
    main()
