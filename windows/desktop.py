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
import winreg
from pathlib import Path

BOOT_STEPS = (
    ("bundle", "1. Revisar carpeta del programa"),
    ("webview", "2. Comprobar / instalar WebView2"),
    ("local", "3. Comprobar / instalar motor de modelos locales"),
    ("engine", "4. Arrancar el motor"),
    ("window", "5. Abrir Dino"),
)


def run_boot_ui(status_path: str) -> None:
    """Splash Win32 (sin tkinter: Tcl/Tk rompe WebView2 en el .exe)."""
    import ctypes
    from ctypes import wintypes

    user32 = ctypes.windll.user32
    gdi32 = ctypes.windll.gdi32
    kernel32 = ctypes.windll.kernel32
    user32.DefWindowProcW.restype = ctypes.c_ssize_t
    user32.DefWindowProcW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]

    WNDPROC = ctypes.WINFUNCTYPE(
        ctypes.c_ssize_t, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM
    )

    class WNDCLASSW(ctypes.Structure):
        _fields_ = [
            ("style", wintypes.UINT),
            ("lpfnWndProc", WNDPROC),
            ("cbClsExtra", ctypes.c_int),
            ("cbWndExtra", ctypes.c_int),
            ("hInstance", wintypes.HINSTANCE),
            ("hIcon", wintypes.HICON),
            ("hCursor", wintypes.HANDLE),
            ("hbrBackground", wintypes.HBRUSH),
            ("lpszMenuName", wintypes.LPCWSTR),
            ("lpszClassName", wintypes.LPCWSTR),
        ]

    class RECT(ctypes.Structure):
        _fields_ = [("left", wintypes.LONG), ("top", wintypes.LONG), ("right", wintypes.LONG), ("bottom", wintypes.LONG)]

    CW_USEDEFAULT = 0x80000000
    WS_OVERLAPPED = 0x00000000
    WS_CAPTION = 0x00C00000
    WS_SYSMENU = 0x00080000
    WS_VISIBLE = 0x10000000
    WS_CHILD = 0x40000000
    WS_TABSTOP = 0x00010000
    SS_LEFT = 0x00000000
    BS_PUSHBUTTON = 0x00000000
    WM_DESTROY = 0x0002
    WM_CLOSE = 0x0010
    WM_COMMAND = 0x0111
    WM_TIMER = 0x0113
    WM_CTLCOLORSTATIC = 0x0138
    SW_SHOW = 5
    IDC_ARROW = 32512
    COLOR_WINDOW = 5
    ID_CLOSE = 1001
    TIMER_ID = 1

    ink = 0x000D100B
    copper = 0x00A0D67E
    cream = 0x00EFF6EE
    cream_dim = 0x00C3D0BF
    faint = 0x0085927F
    bad = 0x008C9AE0
    ok = 0x00A8D68F
    deep = 0x006A9E3F

    path = Path(status_path)
    hwnd_main = wintypes.HWND()
    labels: dict[str, wintypes.HWND] = {}
    hwnd_status = wintypes.HWND()
    hwnd_detail = wintypes.HWND()
    hwnd_error = wintypes.HWND()
    hwnd_close = wintypes.HWND()
    brushes = {
        "ink": gdi32.CreateSolidBrush(ink),
        "copper": gdi32.CreateSolidBrush(copper),
        "cream": gdi32.CreateSolidBrush(cream),
        "cream_dim": gdi32.CreateSolidBrush(cream_dim),
        "faint": gdi32.CreateSolidBrush(faint),
        "bad": gdi32.CreateSolidBrush(bad),
        "ok": gdi32.CreateSolidBrush(ok),
    }
    fonts = {
        "title": gdi32.CreateFontW(32, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 0, 0, "Segoe UI"),
        "body": gdi32.CreateFontW(18, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, "Segoe UI"),
        "small": gdi32.CreateFontW(16, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, "Segoe UI"),
    }
    last_raw = ""
    failed = False
    color_for: dict[int, int] = {}

    def set_text(hwnd: wintypes.HWND, text: str) -> None:
        user32.SetWindowTextW(hwnd, text)

    def paint(data: dict) -> None:
        nonlocal failed
        marks = {"pending": "○", "run": "►", "ok": "✓", "fail": "✕"}
        steps = data.get("steps") if isinstance(data.get("steps"), dict) else {}
        for key, label in BOOT_STEPS:
            state = str(steps.get(key) or "pending")
            set_text(labels[key], f"{marks.get(state, '○')}  {label}")
            color_for[int(labels[key])] = {"pending": faint, "run": copper, "ok": ok, "fail": bad}.get(state, faint)
            user32.InvalidateRect(labels[key], None, True)
        set_text(hwnd_status, str(data.get("status") or "Preparando…"))
        set_text(hwnd_detail, str(data.get("detail") or ""))
        err = str(data.get("error") or "")
        set_text(hwnd_error, err)
        if data.get("fail") and not failed:
            failed = True
            user32.ShowWindow(hwnd_close, SW_SHOW)
            user32.SetWindowPos(hwnd_main, -2, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010)
        if data.get("done") and not data.get("fail"):
            user32.DestroyWindow(hwnd_main)

    def tick() -> None:
        nonlocal last_raw
        try:
            raw = path.read_text(encoding="utf-8")
        except OSError:
            return
        if raw == last_raw:
            return
        last_raw = raw
        try:
            data = json.loads(raw)
        except json.JSONDecodeError:
            return
        if isinstance(data, dict):
            paint(data)

    def wnd_proc(hwnd, msg, wparam, lparam):
        if msg == WM_TIMER and wparam == TIMER_ID:
            tick()
            return 0
        if msg == WM_COMMAND and (wparam & 0xFFFF) == ID_CLOSE:
            user32.DestroyWindow(hwnd)
            return 0
        if msg == WM_CTLCOLORSTATIC:
            control = int(lparam)
            hdc = wintypes.HDC(wparam)
            color = color_for.get(control, cream)
            gdi32.SetTextColor(hdc, color)
            gdi32.SetBkColor(hdc, ink)
            return int(brushes["ink"])
        if msg == WM_CLOSE:
            if failed:
                user32.DestroyWindow(hwnd)
            return 0
        if msg == WM_DESTROY:
            user32.KillTimer(hwnd, TIMER_ID)
            user32.PostQuitMessage(0)
            return 0
        return user32.DefWindowProcW(hwnd, msg, wparam, lparam)

    proc = WNDPROC(wnd_proc)
    hinstance = kernel32.GetModuleHandleW(None)
    class_name = "DinoBootSplash"
    wc = WNDCLASSW()
    wc.style = 0
    wc.lpfnWndProc = proc
    wc.cbClsExtra = 0
    wc.cbWndExtra = 0
    wc.hInstance = hinstance
    wc.hIcon = None
    wc.hCursor = user32.LoadCursorW(None, IDC_ARROW)
    wc.hbrBackground = brushes["ink"]
    wc.lpszMenuName = None
    wc.lpszClassName = class_name
    if not user32.RegisterClassW(ctypes.byref(wc)):
        return

    width, height = 520, 420
    work = RECT()
    user32.SystemParametersInfoW(0x0030, 0, ctypes.byref(work), 0)
    x = work.left + ((work.right - work.left) - width) // 2
    y = work.top + ((work.bottom - work.top) - height) // 2
    hwnd_main = user32.CreateWindowExW(
        0,
        class_name,
        "Dino",
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
        x,
        y,
        width,
        height,
        None,
        None,
        hinstance,
        None,
    )
    if not hwnd_main:
        return

    def static(text: str, px: int, py: int, w: int, h: int, font_key: str, color: int) -> wintypes.HWND:
        hwnd = user32.CreateWindowExW(0, "STATIC", text, WS_CHILD | WS_VISIBLE | SS_LEFT, px, py, w, h, hwnd_main, None, hinstance, None)
        user32.SendMessageW(hwnd, 0x0030, fonts[font_key], 1)
        color_for[int(hwnd)] = color
        return hwnd

    static("DINO", 28, 18, 440, 36, "title", copper)
    static("Preparando este PC…", 28, 54, 440, 22, "small", faint)
    y_step = 90
    for key, label in BOOT_STEPS:
        labels[key] = static(f"○  {label}", 28, y_step, 440, 22, "body", faint)
        y_step += 26
    hwnd_status = static("Empezando…", 28, y_step + 10, 440, 24, "body", cream)
    hwnd_detail = static("", 28, y_step + 36, 440, 40, "small", cream_dim)
    hwnd_error = static("", 28, y_step + 78, 440, 40, "small", bad)
    hwnd_close = user32.CreateWindowExW(
        0,
        "BUTTON",
        "Cerrar",
        WS_CHILD | BS_PUSHBUTTON | WS_TABSTOP,
        28,
        y_step + 125,
        100,
        32,
        hwnd_main,
        ID_CLOSE,
        hinstance,
        None,
    )
    user32.SendMessageW(hwnd_close, 0x0030, fonts["body"], 1)
    user32.SetWindowPos(hwnd_main, -1, 0, 0, 0, 0, 0x0001 | 0x0002)
    user32.SetTimer(hwnd_main, TIMER_ID, 120, None)
    tick()

    msg = wintypes.MSG()
    while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) != 0:
        user32.TranslateMessage(ctypes.byref(msg))
        user32.DispatchMessageW(ctypes.byref(msg))

    for brush in brushes.values():
        gdi32.DeleteObject(brush)
    for font in fonts.values():
        gdi32.DeleteObject(font)


def app_root() -> Path:
    if getattr(sys, "frozen", False):
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parent


ROOT = app_root()


def _unblock_downloaded_dlls() -> None:
    """Un zip bajado del navegador marca las DLL. .NET no carga Python.Runtime.dll y la ventana no abre."""
    if not getattr(sys, "frozen", False):
        return
    runtime = ROOT / "_internal" / "pythonnet" / "runtime" / "Python.Runtime.dll"
    try:
        with open(str(runtime) + ":Zone.Identifier", "rb"):
            pass
    except OSError:
        return
    for folder, _dirs, names in os.walk(ROOT):
        for name in names:
            if not name.lower().endswith((".dll", ".exe", ".pyd")):
                continue
            try:
                os.remove(os.path.join(folder, name) + ":Zone.Identifier")
            except OSError:
                pass


_unblock_downloaded_dlls()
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
WEBVIEW2_URL = "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
WEBVIEW2_GUID = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

def _ensure_stdio() -> None:
    """runw.exe deja stdout/stderr en None y uvicorn revienta al formatear logs."""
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
    try:
        import uvicorn as _uvicorn
        from backend.server import app as _app

        _uvicorn.run(_app, host=HOST, port=PORT, log_level="warning", log_config=None)
    except BaseException:
        try:
            (ROOT / "dino-server-error.log").write_text(traceback.format_exc(), encoding="utf-8")
        except OSError:
            pass
        raise
    raise SystemExit(0)

REQUIRED_MODULES = ("uvicorn", "webview", "fastapi", "google.genai", "numpy", "onnxruntime", "PIL", "pypdf", "soundcard")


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
    if splash:
        splash.say("Instalando librerías que faltan…", ", ".join(missing)[:90])
    python = Path(sys.executable)
    console = python.with_name("python.exe")
    if console.exists():
        python = console
    try:
        result = subprocess.run(
            [str(python), "-m", "pip", "install", "--disable-pip-version-check", "-q", *missing],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            timeout=900,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
        if result.returncode != 0:
            print(f"pip no pudo instalar {missing}: {result.stderr[-800:]}", flush=True)
    except (OSError, subprocess.TimeoutExpired) as exc:
        print(f"pip: {exc}", flush=True)
    importlib.invalidate_caches()
    if splash:
        left = _missing_requirements()
        splash.say(
            "Algunas librerías no se instalaron" if left else "Librerías listas",
            "Se intentará de nuevo al abrir." if left else "Todo lo necesario está en este PC.",
        )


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

if not getattr(sys, "frozen", False):
    ensure_libraries()

import uvicorn
import webview


def alert(message: str, title: str = "Dino") -> None:
    try:
        import ctypes

        ctypes.windll.user32.MessageBoxW(0, message, title, 0x10)
    except Exception:
        print(message, flush=True)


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


def has_webview2() -> bool:
    keys = (
        (winreg.HKEY_LOCAL_MACHINE, rf"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_GUID}"),
        (winreg.HKEY_LOCAL_MACHINE, rf"SOFTWARE\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_GUID}"),
        (winreg.HKEY_CURRENT_USER, rf"SOFTWARE\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_GUID}"),
    )
    for hive, path in keys:
        try:
            with winreg.OpenKey(hive, path) as key:
                value, _ = winreg.QueryValueEx(key, "pv")
            if value and str(value) != "0.0.0.0":
                return True
        except OSError:
            continue
    return False


def ensure_webview2(splash: BootSplash | None = None) -> None:
    if splash:
        splash.step("webview", "run")
    if has_webview2():
        if splash:
            splash.say("WebView2 listo", "Ya está instalado en este PC.")
            splash.step("webview", "ok")
        return
    if splash:
        splash.say("Falta WebView2", "Descargando el instalador de Microsoft…")
        splash.progress(0)
    installer = Path(tempfile.gettempdir()) / "dino-webview2.exe"
    try:
        last_paint = 0.0

        def hook(block: int, block_size: int, total: int) -> None:
            nonlocal last_paint
            if not splash or total <= 0:
                return
            now = time.monotonic()
            if now - last_paint < 0.08 and block * block_size < total:
                return
            last_paint = now
            done = min(1.0, (block * block_size) / total)
            mb = total / (1024 * 1024)
            splash.say(
                "Descargando WebView2…",
                f"{int(done * 100)}% · {mb:.1f} MB",
            )
            splash.progress(done)

        urllib.request.urlretrieve(WEBVIEW2_URL, installer, reporthook=hook)
        if splash:
            splash.say("Instalando WebView2…", "Esto puede tardar un minuto. No cierres esta ventana.")
            splash.progress(None)
        subprocess.run([str(installer), "/silent", "/install"], check=False)
    except Exception as exc:
        raise RuntimeError(
            "No pude instalar WebView2 automáticamente.\n"
            "Instálalo desde Microsoft y vuelve a abrir Dino.\n\n"
            f"{exc}"
        ) from exc
    finally:
        try:
            installer.unlink(missing_ok=True)
        except OSError:
            pass
    if not has_webview2():
        raise RuntimeError(
            "WebView2 no quedó instalado.\n"
            "Instálalo desde Microsoft y vuelve a abrir Dino."
        )
    if splash:
        splash.say("WebView2 instalado", "Continúo abriendo Dino…")
        splash.step("webview", "ok")


def ensure_bundle(splash: BootSplash | None = None) -> None:
    if splash:
        splash.step("bundle", "run")
        splash.say("Revisando la carpeta de Dino…", "Interfaz, datos y librerías.")
    if not (ROOT / "frontend" / "dist" / "index.html").exists():
        raise RuntimeError(
            "Falta la interfaz (frontend\\dist).\n"
            "Pasa la carpeta completa de Dino, no solo el .exe."
            if getattr(sys, "frozen", False)
            else "Falta la interfaz. Abre Iniciar Windows.bat para construirla."
        )
    if not getattr(sys, "frozen", False):
        if splash:
            splash.step("bundle", "ok")
        return
    missing: list[str] = []
    if not (ROOT / "data" / "vosk" / "vosk-model-small-es-0.42" / "am").is_dir():
        missing.append("data\\vosk (oído para despertar)")
    if not (ROOT / "_internal").exists():
        missing.append("_internal (librerías del programa)")
    if missing:
        raise RuntimeError(
            "Esta copia de Dino está incompleta. Falta:\n\n- "
            + "\n- ".join(missing)
            + "\n\nPasa la carpeta completa del programa, no solo el .exe."
        )
    if splash:
        splash.say("Archivos listos", "La carpeta del programa está completa.")
        splash.step("bundle", "ok")


def ensure_local_engine(splash: BootSplash | None = None) -> None:
    """El motor llama.cpp va en user/motor; los modelos de IA los descarga el usuario en Ajustes."""
    if splash:
        splash.step("local", "run")
        splash.say("Comprobando el motor de modelos locales…", "llama.cpp, para usar modelos en este PC.")
    try:
        import backend.motor_local as motor

        motor.configure(ROOT / "user")
        if not motor.runtime_installed():
            if splash:
                splash.say("Falta un componente de Windows", "Instalándolo para poder usar modelos en este PC.")
                splash.progress(0)

            def on_runtime(percent: int) -> None:
                if splash:
                    splash.say("Instalando un componente de Windows…", f"{percent}%")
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
                elif cmd == "isla":
                    go_to_island()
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
    """En el .exe el motor va en otro proceso: vosk/onnx + WebView2 juntos se cierran solos."""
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
    path = ROOT / "user" / "identidad.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        mascot = data.get("mascota")
        if mascot == "nova":
            mascot = "atlas"
        state["mascot"] = mascot if mascot in ("luna", "dino", "panter", "atlas") else "dino"
        name = str(data.get("nombre", "")).strip()
        if not name or name == "Sara IA":
            name = {"luna": "Luna", "dino": "Dino", "panter": "Panter", "atlas": "Atlas"}.get(state["mascot"], "Dino")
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
    try:
        # edgechromium registra los DLL de WebView2; Microsoft.* va después.
        from webview.platforms.edgechromium import EdgeChrome
        from Microsoft.Web.WebView2.Core import (
            CoreWebView2PermissionKind,
            CoreWebView2PermissionState,
        )
    except Exception:
        return

    original = EdgeChrome.on_webview_ready
    origins = (f"http://{HOST}:{PORT}", "http://localhost:8787")

    def remember(sender) -> None:
        profile = sender.CoreWebView2.Profile
        for origin in origins:
            for kind in (CoreWebView2PermissionKind.Microphone, CoreWebView2PermissionKind.Camera):
                profile.SetPermissionStateAsync(
                    kind,
                    origin,
                    CoreWebView2PermissionState.Allow,
                )

    def on_webview_ready(self, sender, args):
        try:
            if args.IsSuccess:
                remember(sender)

                def on_permission(_sender, event):
                    kind = str(event.PermissionKind)
                    if "Microphone" not in kind and "Camera" not in kind:
                        return
                    _set_prop(event, "State", CoreWebView2PermissionState.Allow)
                    _set_prop(event, "SavesInProfile", True)
                    _set_prop(event, "Handled", True)

                sender.CoreWebView2.PermissionRequested += on_permission
        except Exception:
            traceback.print_exc()
        original(self, sender, args)

    EdgeChrome.on_webview_ready = on_webview_ready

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


def _same_words(left: str, right: str) -> bool:
    a = "".join(ch for ch in left.casefold() if ch.isalnum())
    b = "".join(ch for ch in right.casefold() if ch.isalnum())
    if not a or not b:
        return False
    return a in b or b in a


def _once(text: str) -> str:
    parts = [part.strip() for part in re.split(r"(?<=[.!?])\s+", " ".join(text.split())) if part.strip()]
    kept: list[str] = []
    for part in parts:
        if any(_same_words(part, prev) for prev in kept):
            continue
        kept.append(part)
    return " ".join(kept)


def _alert_line(item: dict, title: str, english: bool) -> str:
    """Un solo resumen. Si la tarea ya se ejecutó, se dice eso y no se repite el título ni la nota."""
    result = _once(str(item.get("resultado") or ""))
    if result:
        return result[:320]
    action = str(item.get("accion") or "")
    if action in {"ia", "cmd"}:
        if english:
            return f"It's time for {title}. I'm on it, I'll tell you when it's done."
        return f"Es hora de {title}. Ya me pongo con ello y te aviso cuando termine."
    if action == "programa":
        return f"Reminder: {title}. Opening it now." if english else f"Te recuerdo: {title}. Ya lo estoy abriendo."
    note = " ".join(str(item.get("nota") or "").split())
    line = f"{'Reminder: ' if english else 'Te recuerdo: '}{title}."
    if note and not _same_words(note, title):
        line += " " + note[:180]
    return _once(line)


def announce_tasks(avisos: list) -> None:
    if not identity_flag("alertaTareas"):
        return
    english = _lang() == "en"
    items = [item for item in avisos if isinstance(item, dict)][:5]
    if not items:
        return
    titles = [str(item.get("titulo") or "").strip() or ("Reminder" if english else "Recordatorio") for item in items]
    lines = [_alert_line(item, title, english) for item, title in zip(items, titles)]
    phrase = " ".join(line for line in lines if line)
    status = lines[0][:60] if lines else titles[0]
    if items[0].get("frase"):
        phrase = _once(str(items[0]["frase"]))
        status = str(items[0].get("estado") or status)
    if len(items) > 1:
        status = status[:54] + f" +{len(items) - 1}"
    if show_security_alert("tarea", status[:60], phrase):
        return
    for item, title, line in zip(items, titles, lines):
        _notify(("Reminder: " if english else "Recordatorio: ") + title, (line or title)[:250])


def island_context_animations_enabled() -> bool:
    try:
        data = json.loads((ROOT / "user" / "identidad.json").read_text(encoding="utf-8"))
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
    if sys.platform != "win32":
        return set(), set()

    import ctypes
    from ctypes import wintypes

    user32 = ctypes.windll.user32
    kernel32 = ctypes.windll.kernel32
    process_query = 0x1000
    browsers = {
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "opera_gx.exe",
        "vivaldi.exe",
        "arc.exe",
    }
    browser_windows: set[int] = set()
    copy_windows: set[int] = set()

    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.QueryFullProcessImageNameW.argtypes = [
        wintypes.HANDLE,
        wintypes.DWORD,
        wintypes.LPWSTR,
        ctypes.POINTER(wintypes.DWORD),
    ]
    kernel32.QueryFullProcessImageNameW.restype = wintypes.BOOL

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _lparam):
        if not user32.IsWindowVisible(hwnd) or user32.GetWindowTextLengthW(hwnd) <= 0:
            return True

        class_name = ctypes.create_unicode_buffer(128)
        user32.GetClassNameW(hwnd, class_name, len(class_name))
        if class_name.value == "OperationStatusWindow":
            copy_windows.add(int(hwnd))
            return True

        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        process = kernel32.OpenProcess(process_query, False, pid.value)
        if not process:
            return True
        try:
            length = wintypes.DWORD(1024)
            path = ctypes.create_unicode_buffer(length.value)
            if kernel32.QueryFullProcessImageNameW(process, 0, path, ctypes.byref(length)):
                if Path(path.value).name.lower() in browsers:
                    browser_windows.add(int(hwnd))
        finally:
            kernel32.CloseHandle(process)
        return True

    user32.EnumWindows(each, 0)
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
    import ctypes

    user32 = ctypes.windll.user32
    hwnd = user32.FindWindowW(None, title)
    if not hwnd:
        return
    style = user32.GetWindowLongW(hwnd, -20)
    style = (style | 0x00000080 | 0x08000000) & ~0x00040000
    user32.ShowWindow(hwnd, 0)
    user32.SetWindowLongW(hwnd, -20, style)
    user32.ShowWindow(hwnd, 4)


def shape_island(x: float, y: float, w: float, h: float, scale: float) -> None:
    import ctypes

    user32 = ctypes.windll.user32
    hwnd = user32.FindWindowW(None, ISLAND_TITLE)
    if not hwnd or w <= 0 or h <= 0:
        return
    scale = scale if scale > 0 else 1.0
    left, top = round(x * scale), round(y * scale)
    right, bottom = round((x + w) * scale), round((y + h) * scale)
    state["pill"] = (left, top, right - left, bottom - top)
    radius = bottom - top if h <= 80 else round(52 * scale)
    region = ctypes.windll.gdi32.CreateRoundRectRgn(left, top, right + 1, bottom + 1, radius, radius)
    if region and not user32.SetWindowRgn(hwnd, region, True):
        ctypes.windll.gdi32.DeleteObject(region)


ISLAND_SPOT = ROOT / "user" / "isla.json"
drag: dict = {}


def _island_hwnd() -> int:
    import ctypes

    return ctypes.windll.user32.FindWindowW(None, ISLAND_TITLE)


def _cursor() -> tuple[int, int]:
    import ctypes
    from ctypes import wintypes

    point = wintypes.POINT()
    ctypes.windll.user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


def _window_spot(hwnd: int) -> tuple[int, int]:
    import ctypes
    from ctypes import wintypes

    rect = wintypes.RECT()
    ctypes.windll.user32.GetWindowRect(hwnd, ctypes.byref(rect))
    return rect.left, rect.top


def _place(hwnd: int, x: int, y: int) -> None:
    import ctypes

    ctypes.windll.user32.SetWindowPos(hwnd, 0, int(x), int(y), 0, 0, 0x0001 | 0x0004 | 0x0010)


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
    import ctypes
    from ctypes import wintypes

    try:
        data = json.loads(ISLAND_SPOT.read_text(encoding="utf-8"))
        x, y = int(data["x"]), int(data["y"])
    except (OSError, ValueError, KeyError, TypeError):
        return None
    probe = wintypes.POINT(x + 40, y + 20)
    if not ctypes.windll.user32.MonitorFromPoint(probe, 0):
        return None
    return x, y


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
                background_color="#0b0907",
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
    import ctypes

    pill = state.get("pill")
    if not pill or not state["away"] or drag.get("hwnd"):
        return None
    hwnd = _island_hwnd()
    if not hwnd or not ctypes.windll.user32.IsWindowVisible(hwnd):
        return None
    wx, wy = _window_spot(hwnd)
    left, top, width, height = pill
    if state.get("alerta"):
        color = "recordatorio" if state.get("alerta_tipo") == "tarea" else "alerta"
    else:
        color = state.get("mascot") or "luna"
    return wx + left, wy + top, width, height, color


def local_setup_needed() -> bool:
    user = ROOT / "user"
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
    user = ROOT / "user"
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
    queries = (
        "(Get-CimInstance Win32_BaseBoard).SerialNumber",
        "(Get-CimInstance Win32_ComputerSystemProduct).UUID",
        "(Get-CimInstance Win32_BIOS).SerialNumber",
    )
    for query in queries:
        try:
            completed = subprocess.run(
                ["powershell", "-NoProfile", "-Command", query],
                capture_output=True,
                text=True,
                timeout=8,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired):
            continue
        token = _clean_local_pc_token((completed.stdout or "").strip().splitlines()[0] if completed.stdout else "")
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
        data = json.loads((ROOT / "user" / "identidad.json").read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError):
        return False
    return str(data.get("isla") or "si").strip().lower() not in {"no", "false", "0"}


def hands_aside() -> bool:
    if not island_enabled() or state["away"]:
        return False
    go_background()
    return True


def go_to_island() -> None:
    """La persona pidió la isla: se activa y la ventana grande se oculta."""
    state["away"] = True
    main = state["main"]
    if main is not None:
        try:
            main.hide()
        except Exception:
            pass
        try:
            main.evaluate_js("window.dispatchEvent(new CustomEvent('dino-isla-on'))")
        except Exception:
            pass
    show_island()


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
    path = folder / f"{mascot}.ico"
    mascot_art(mascot).save(
        path,
        format="ICO",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (256, 256)],
    )
    return path


def claim_taskbar_identity() -> None:
    import ctypes
    from ctypes import wintypes

    shell32 = ctypes.windll.shell32
    shell32.SetCurrentProcessExplicitAppUserModelID.argtypes = [wintypes.LPCWSTR]
    shell32.SetCurrentProcessExplicitAppUserModelID.restype = ctypes.HRESULT
    shell32.SetCurrentProcessExplicitAppUserModelID("Luna.Asistente")


def apply_window_icon(mascot: str, title: str = "") -> None:
    import ctypes
    from ctypes import wintypes

    path = str(taskbar_icon_path(mascot))
    user32 = ctypes.windll.user32
    user32.LoadImageW.argtypes = [wintypes.HINSTANCE, wintypes.LPCWSTR, wintypes.UINT, ctypes.c_int, ctypes.c_int, wintypes.UINT]
    user32.LoadImageW.restype = wintypes.HANDLE
    user32.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    user32.DestroyIcon.argtypes = [wintypes.HANDLE]
    hwnd = user32.FindWindowW(None, title) if title else 0
    if not hwnd:
        hwnd = user32.FindWindowW(None, state.get("name") or "")
    if not hwnd:
        return
    big = user32.LoadImageW(None, path, 1, 32, 32, 0x00000010)
    small = user32.LoadImageW(None, path, 1, 16, 16, 0x00000010)
    if big:
        user32.SendMessageW(hwnd, 0x0080, 1, big)
    if small:
        user32.SendMessageW(hwnd, 0x0080, 0, small)
    previous = state.get("taskbar_icons") or ()
    state["taskbar_icons"] = (big, small)
    for handle in previous:
        if handle and handle not in (big, small):
            user32.DestroyIcon(handle)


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
        try:
            tray.icon = tray_image(mascot)
            tray.title = name
            tray.update_menu()
        except Exception:
            traceback.print_exc()


def start_tray(title: str) -> None:
    try:
        import pystray
    except ImportError:
        return

    menu = pystray.Menu(
        pystray.MenuItem(lambda _item: f"Abrir {state.get('name') or title}", lambda: bring_back(), default=True),
        pystray.MenuItem("Salir", lambda: threading.Thread(target=quit_all, daemon=True).start()),
    )
    tray = pystray.Icon("luna", tray_image(state.get("mascot") or "luna"), title, menu)
    state["tray"] = tray
    threading.Thread(target=tray.run, daemon=True).start()


def identity_flag(key: str) -> bool:
    try:
        data = json.loads((ROOT / "user" / "identidad.json").read_text(encoding="utf-8"))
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
    import ctypes

    user32 = ctypes.windll.user32
    title = state.get("name") or ""
    hwnd = user32.FindWindowW(None, title) if title else 0
    return bool(hwnd and user32.GetForegroundWindow() == hwnd)


def _notify(title: str, message: str) -> None:
    tray = state.get("tray")
    if tray is None:
        return
    try:
        tray.notify(message, title)
    except Exception:
        traceback.print_exc()


def main() -> None:
    os.chdir(ROOT)
    try:
        from backend.arranque import repair_startup

        repair_startup()
    except Exception:
        traceback.print_exc()
    splash = BootSplash()
    if getattr(sys, "frozen", False) and os.environ.get("DINO_NO_SPLASH") != "1":
        splash.open()
    fail_step = "bundle"
    try:
        fail_step = "bundle"
        ensure_bundle(splash)
        if getattr(sys, "frozen", False):
            ensure_libraries(splash if splash._alive else None)
        fail_step = "webview"
        ensure_webview2(splash)
        fail_step = "local"
        ensure_local_engine(splash if splash._alive else None)
        if splash._alive:
            splash.step("engine", "run")
            splash.say("Preparando la ventana…", "Micrófono y escritorio.")
        claim_taskbar_identity()
        allow_microphone()
        os.environ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
            "--disable-features=ElasticOverscroll,CalculateNativeWinOcclusion "
            "--disable-background-timer-throttling --disable-renderer-backgrounding "
            "--disable-backgrounding-occluded-windows"
        )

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
            (ROOT / "dino-error.log").write_text(traceback.format_exc(), encoding="utf-8")
        except OSError:
            pass
        if splash._alive:
            splash.fail(message, fail_step)
        else:
            alert(f"No pude abrir Dino.\n\n{message}")
        raise SystemExit(1) from exc

    title = window_title()
    state["name"] = title
    icon_path = str(taskbar_icon_path(state.get("mascot") or "luna"))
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
    try:
        from glow import Glow

        state["glow"] = Glow(glow_spot)
    except Exception:
        traceback.print_exc()

    def open_quietly() -> None:
        if start_away:
            go_background()

    try:
        webview.start(
            open_quietly,
            private_mode=False,
            storage_path=str(ROOT / "data" / "webview"),
            icon=icon_path,
        )
    except Exception:
        try:
            (ROOT / "dino-error.log").write_text(traceback.format_exc(), encoding="utf-8")
        except OSError:
            pass
        raise
    stop_engine()
    os._exit(0)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        try:
            (ROOT / "dino-error.log").write_text(traceback.format_exc(), encoding="utf-8")
        except OSError:
            pass
        raise
