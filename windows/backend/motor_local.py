"""Motor llama.cpp (llama-server) que carga el modelo local en memoria y lo sirve como API compatible con OpenAI."""

from __future__ import annotations

import base64
import ctypes
import json
import os
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

ENGINE_TAG = "b12366"
ENGINE_URL = f"https://github.com/ggml-org/llama.cpp/releases/download/{ENGINE_TAG}/llama-{ENGINE_TAG}-bin-win-vulkan-x64.zip"
ENGINE_BYTES = 38_113_369
RUNTIME_URL = "https://aka.ms/vs/17/release/vc_redist.x64.exe"
RUNTIME_DLLS = ("vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll")
CONTEXT = 16384
EAR_CONTEXT = 4096

_job = None
_engine_root: Path | None = None
_engine_lock = threading.Lock()


def configure(user_dir: Path) -> None:
    global _engine_root
    _engine_root = user_dir / "motor"


def _engine_dir() -> Path:
    if _engine_root is None:
        raise RuntimeError("motor sin configurar")
    return _engine_root / ENGINE_TAG


def _exe() -> Path:
    return _engine_dir() / "llama-server.exe"


def engine_installed() -> bool:
    folder = _engine_dir()
    return (folder / "llama-server.exe").is_file() and any(folder.glob("*.dll"))


def runtime_installed() -> bool:
    system = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32"
    return all((system / name).is_file() for name in RUNTIME_DLLS)


def install_runtime(on_progress=None, stopped=None) -> bool:
    """Instala el runtime de Windows que llama-server necesita en un PC nuevo."""
    if runtime_installed():
        return True
    dest = Path(tempfile.gettempdir()) / "dino-vc_redist.x64.exe"
    request = urllib.request.Request(RUNTIME_URL, headers={"User-Agent": "Dino-Updater/1.0"})
    with urllib.request.urlopen(request, timeout=60) as response:
        total = int(response.headers.get("Content-Length") or 0) or 25_000_000
        got = 0
        with dest.open("wb") as handle:
            while True:
                if stopped and stopped():
                    break
                chunk = response.read(256 * 1024)
                if not chunk:
                    break
                handle.write(chunk)
                got += len(chunk)
                if on_progress and total:
                    on_progress(min(99, int(got * 100 / total)))
    if stopped and stopped():
        dest.unlink(missing_ok=True)
        return False
    flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
    subprocess.run(
        [str(dest), "/install", "/quiet", "/norestart"],
        creationflags=flags,
        timeout=300,
        check=False,
    )
    dest.unlink(missing_ok=True)
    return runtime_installed()


def install_engine(on_progress=None, stopped=None) -> bool:
    """Descarga y deja llama-server en user/motor. Devuelve False si se canceló."""
    target = _engine_dir()
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.parent / f"{ENGINE_TAG}.zip.part"
    unpack = target.parent / f"{ENGINE_TAG}.tmp"
    request = urllib.request.Request(ENGINE_URL, headers={"User-Agent": "Dino-Updater/1.0"})
    with urllib.request.urlopen(request, timeout=60) as response:
        total = int(response.headers.get("Content-Length") or 0) or ENGINE_BYTES
        got = 0
        with part.open("wb") as handle:
            while True:
                if stopped and stopped():
                    break
                chunk = response.read(256 * 1024)
                if not chunk:
                    break
                handle.write(chunk)
                got += len(chunk)
                if on_progress:
                    on_progress(min(99, int(got * 100 / total)))
    if stopped and stopped():
        part.unlink(missing_ok=True)
        return False
    shutil.rmtree(unpack, ignore_errors=True)
    with zipfile.ZipFile(part) as archive:
        archive.extractall(unpack)
    part.unlink(missing_ok=True)
    found = next(unpack.rglob("llama-server.exe"), None)
    if found is None:
        shutil.rmtree(unpack, ignore_errors=True)
        raise RuntimeError("motor-invalido")
    shutil.rmtree(target, ignore_errors=True)
    found.parent.replace(target)
    shutil.rmtree(unpack, ignore_errors=True)
    return True


def ensure_engine(on_progress=None) -> bool:
    """Instala el motor si falta. Devuelve True si hubo que descargarlo."""
    with _engine_lock:
        if engine_installed():
            return False
        install_engine(on_progress)
        return True


def _kill_job():
    global _job
    if os.name != "nt" or _job is not None:
        return _job
    kernel32 = ctypes.windll.kernel32

    class _Basic(ctypes.Structure):
        _fields_ = [
            ("PerProcessUserTimeLimit", ctypes.c_int64),
            ("PerJobUserTimeLimit", ctypes.c_int64),
            ("LimitFlags", ctypes.c_uint32),
            ("MinimumWorkingSetSize", ctypes.c_size_t),
            ("MaximumWorkingSetSize", ctypes.c_size_t),
            ("ActiveProcessLimit", ctypes.c_uint32),
            ("Affinity", ctypes.c_size_t),
            ("PriorityClass", ctypes.c_uint32),
            ("SchedulingClass", ctypes.c_uint32),
        ]

    class _Io(ctypes.Structure):
        _fields_ = [(name, ctypes.c_uint64) for name in (
            "ReadOperationCount", "WriteOperationCount", "OtherOperationCount",
            "ReadTransferCount", "WriteTransferCount", "OtherTransferCount",
        )]

    class _Extended(ctypes.Structure):
        _fields_ = [
            ("BasicLimitInformation", _Basic),
            ("IoInfo", _Io),
            ("ProcessMemoryLimit", ctypes.c_size_t),
            ("JobMemoryLimit", ctypes.c_size_t),
            ("PeakProcessMemoryUsed", ctypes.c_size_t),
            ("PeakJobMemoryUsed", ctypes.c_size_t),
        ]

    kernel32.CreateJobObjectW.restype = ctypes.c_void_p
    handle = kernel32.CreateJobObjectW(None, None)
    if not handle:
        return None
    info = _Extended()
    info.BasicLimitInformation.LimitFlags = 0x2000
    kernel32.SetInformationJobObject.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]
    if not kernel32.SetInformationJobObject(handle, 9, ctypes.byref(info), ctypes.sizeof(info)):
        return None
    _job = handle
    return _job


def _bind_to_job(proc: subprocess.Popen) -> None:
    job = _kill_job()
    if not job:
        return
    kernel32 = ctypes.windll.kernel32
    kernel32.OpenProcess.restype = ctypes.c_void_p
    handle = kernel32.OpenProcess(0x1F0FFF, False, proc.pid)
    if not handle:
        return
    kernel32.AssignProcessToJobObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    kernel32.AssignProcessToJobObject(ctypes.c_void_p(job), ctypes.c_void_p(handle))
    kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    kernel32.CloseHandle(ctypes.c_void_p(handle))


def _free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def _health(port: int) -> bool:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=2) as response:
            return response.status == 200
    except (urllib.error.URLError, OSError, ValueError):
        return False


def _log_tail(path: Path) -> str:
    try:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return ""
    useful = [line for line in lines if "error" in line.lower() or "failed" in line.lower()]
    return (useful[-1] if useful else (lines[-1] if lines else ""))[:240]


def _terminate(proc: subprocess.Popen | None) -> None:
    if proc is None or proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


class Server:
    """Un llama-server propio: el cerebro del chat o el oído de las llamadas."""

    def __init__(self, log_name: str, context: int, flags: list[str]) -> None:
        self._log_name = log_name
        self._context = context
        self._flags = flags
        self._lock = threading.Lock()
        self._state: dict[str, object] = {"estado": "apagado", "detalle": "", "porcentaje": 0, "modelo": ""}
        self._proc: subprocess.Popen | None = None
        self._port = 0
        self._generation = 0

    def _set(self, **updates: object) -> None:
        with self._lock:
            self._state.update(updates)

    def status(self) -> dict[str, object]:
        with self._lock:
            data = dict(self._state)
            alive = self._proc is not None and self._proc.poll() is None
        if data.get("estado") == "listo" and not alive:
            data["estado"] = "error"
            data["detalle"] = "se-cerro"
        return data

    def ready(self) -> bool:
        return self.status().get("estado") == "listo"

    def base_url(self) -> str:
        return f"http://127.0.0.1:{self._port}/v1"

    def _download_engine(self, generation: int) -> bool:
        self._set(estado="descargando-motor", detalle="", porcentaje=0)
        return install_engine(
            lambda percent: self._set(porcentaje=percent),
            lambda: generation != self._generation,
        )

    def _spawn(self, model_path: Path, extra: list[str], gpu: bool) -> tuple[subprocess.Popen, int, Path]:
        port = _free_port()
        log = _engine_dir().parent / self._log_name
        args = [
            str(_exe()),
            "-m", str(model_path),
            *extra,
            "--host", "127.0.0.1",
            "--port", str(port),
            "-c", str(self._context),
            "-np", "1",
            "--no-webui",
            *self._flags,
        ]
        if not gpu:
            args += ["-ngl", "0", "--device", "none"]
            if "--mmproj" in extra:
                args.append("--no-mmproj-offload")
        flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
        handle = log.open("w", encoding="utf-8", errors="replace")
        proc = subprocess.Popen(
            args,
            cwd=str(_engine_dir()),
            stdout=handle,
            stderr=subprocess.STDOUT,
            stdin=subprocess.DEVNULL,
            creationflags=flags,
        )
        handle.close()
        _bind_to_job(proc)
        return proc, port, log

    def _wait_ready(self, proc: subprocess.Popen, port: int, generation: int, seconds: float = 180) -> str:
        deadline = time.monotonic() + seconds
        while generation == self._generation and time.monotonic() < deadline:
            if proc.poll() is not None:
                return "dead"
            if _health(port):
                return "ready"
            time.sleep(0.5)
        if generation == self._generation and proc.poll() is None:
            _terminate(proc)
            return "timeout"
        return "stopped"

    def _ensure_runtime(self, generation: int) -> bool:
        if runtime_installed():
            return True
        self._set(estado="instalando", detalle="runtime", porcentaje=0)
        try:
            return install_runtime(
                lambda percent: self._set(porcentaje=percent),
                lambda: generation != self._generation,
            )
        except Exception as exc:  # noqa: BLE001
            if generation == self._generation:
                self._set(estado="error", detalle=str(exc)[:240] or "runtime", porcentaje=0)
            return False

    def _run(self, model_path: Path, extra: list[str], model_id: str, generation: int) -> None:
        try:
            with _engine_lock:
                if not engine_installed():
                    if not self._download_engine(generation):
                        if generation == self._generation and not engine_installed():
                            self._set(estado="error", detalle="motor", porcentaje=0)
                        return
            if generation != self._generation:
                return
            if not self._ensure_runtime(generation):
                if generation == self._generation and self.status().get("estado") != "error":
                    self._set(estado="error", detalle="runtime", porcentaje=0)
                return
            if generation != self._generation:
                return
            self._set(estado="cargando", detalle="", porcentaje=0, modelo=model_id)
            last_error = ""
            died = False
            for gpu in (True, False):
                proc, port, log = self._spawn(model_path, extra, gpu)
                with self._lock:
                    self._proc, self._port = proc, port
                outcome = self._wait_ready(proc, port, generation)
                if outcome == "ready":
                    self._set(estado="listo", detalle="", porcentaje=100, modelo=model_id)
                    return
                if generation != self._generation or outcome == "stopped":
                    _terminate(proc)
                    return
                died = outcome == "dead"
                last_error = _log_tail(log)
                _terminate(proc)
            self._set(estado="error", detalle=last_error or ("no-cargo" if died else "tiempo"), porcentaje=0)
        except Exception as exc:  # noqa: BLE001
            if generation == self._generation:
                self._set(estado="error", detalle=str(exc)[:240] or "no-cargo", porcentaje=0)

    def start(self, model_path: Path, model_id: str, extra: list[str] | None = None) -> None:
        current = self.status()
        if current.get("modelo") == model_id and current.get("estado") in {"cargando", "listo", "descargando-motor", "instalando"}:
            return
        self.stop()
        with self._lock:
            self._generation += 1
            generation = self._generation
            self._state.update(estado="cargando", detalle="", porcentaje=0, modelo=model_id)
        threading.Thread(
            target=self._run, args=(model_path, list(extra or []), model_id, generation), daemon=True
        ).start()

    def stop(self) -> None:
        with self._lock:
            self._generation += 1
            proc = self._proc
            self._proc = None
            self._state.update(estado="apagado", detalle="", porcentaje=0, modelo="")
        _terminate(proc)

    def post(self, path: str, payload: dict, timeout: int):
        request = urllib.request.Request(
            f"{self.base_url()}{path}",
            data=json.dumps(payload).encode("utf-8"),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        return urllib.request.urlopen(request, timeout=timeout)


cerebro = Server("motor.log", CONTEXT, ["--jinja", "--reasoning", "off"])
oido = Server("oido.log", EAR_CONTEXT, [])


def status() -> dict[str, object]:
    return cerebro.status()


def ready() -> bool:
    return cerebro.ready()


def base_url() -> str:
    return cerebro.base_url()


def start(model_path: Path, model_id: str) -> None:
    cerebro.start(model_path, model_id)


def stop() -> None:
    cerebro.stop()


def complete(payload: dict, timeout: int = 180):
    return cerebro.post("/chat/completions", payload, timeout)


def start_ear(model_path: Path, mmproj_path: Path) -> None:
    oido.start(model_path, "oido", ["--mmproj", str(mmproj_path)])


def stop_ear() -> None:
    oido.stop()


def transcribe(wav: bytes, timeout: int = 60) -> str:
    """Pasa un WAV a texto con el oído. Devuelve solo lo que se dijo."""
    payload = {
        "messages": [{
            "role": "user",
            "content": [{"type": "input_audio", "input_audio": {"data": base64.b64encode(wav).decode("ascii"), "format": "wav"}}],
        }],
        "temperature": 0,
        "max_tokens": 400,
    }
    with oido.post("/chat/completions", payload, timeout) as response:
        data = json.loads(response.read().decode("utf-8", errors="replace"))
    text = str(((data.get("choices") or [{}])[0].get("message") or {}).get("content") or "")
    if "<asr_text>" in text:
        text = text.split("<asr_text>", 1)[1]
    return text.replace("</asr_text>", "").strip()
