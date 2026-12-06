"""Temporizador (cuenta regresiva) o cronómetro. Solo uno a la vez; se guarda en user/temporizador.json."""

from __future__ import annotations

import json
import threading
import time
from datetime import datetime
from pathlib import Path

MAX_SECONDS = 24 * 3600

_lock = threading.RLock()
_path: Path | None = None
_on_done = None
_started = False


def setup(user_dir: Path, on_done) -> None:
    global _path, _on_done
    _path = user_dir / "temporizador.json"
    _on_done = on_done


def _read() -> dict:
    if _path is None or not _path.exists():
        return {}
    try:
        data = json.loads(_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}
    return data if isinstance(data, dict) else {}


def _write(data: dict) -> None:
    if _path is None:
        return
    _path.parent.mkdir(parents=True, exist_ok=True)
    tmp = _path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
    tmp.replace(_path)


def _elapsed(data: dict, now: float | None = None) -> float:
    now = time.time() if now is None else now
    total = float(data.get("acumulado") or 0)
    if data.get("activo") and not data.get("pausado") and data.get("inicio"):
        total += max(0.0, now - float(data["inicio"]))
    return total


def view(data: dict | None = None) -> dict | None:
    data = _read() if data is None else data
    if not data.get("activo"):
        return None
    now = time.time()
    elapsed = _elapsed(data, now)
    out = {
        "tipo": data.get("tipo"),
        "titulo": data.get("titulo") or "",
        "nota": data.get("nota") or "",
        "pausado": bool(data.get("pausado")),
        "transcurrido": round(elapsed, 1),
        "creado": data.get("creado"),
        "ahora": now,
    }
    if data.get("tipo") == "temporizador":
        duration = float(data.get("duracion") or 0)
        out["duracion"] = duration
        out["restante"] = round(max(0.0, duration - elapsed), 1)
        if not data.get("pausado"):
            out["termina"] = now + out["restante"]
    return out


def current() -> dict | None:
    with _lock:
        return view()


def fmt(seconds: float) -> str:
    seconds = int(round(seconds))
    hours, rest = divmod(seconds, 3600)
    minutes, secs = divmod(rest, 60)
    if hours:
        return f"{hours} h {minutes:02d} min {secs:02d} s"
    if minutes:
        return f"{minutes} min {secs:02d} s"
    return f"{secs} s"


def start(tipo: str, segundos: float = 0, titulo: str = "", nota: str = "") -> dict:
    tipo = "cronometro" if str(tipo).lower().startswith("cron") else "temporizador"
    with _lock:
        if _read().get("activo"):
            kind = "un temporizador" if _read().get("tipo") == "temporizador" else "un cronómetro"
            raise ValueError(f"Ya hay {kind} activo. Detenlo antes de crear otro.")
        seconds = int(float(segundos or 0))
        if tipo == "temporizador" and not 1 <= seconds <= MAX_SECONDS:
            raise ValueError("El temporizador necesita una duración entre 1 segundo y 24 horas.")
        data = {
            "activo": True,
            "tipo": tipo,
            "titulo": str(titulo or "").strip()[:120],
            "nota": str(nota or "").strip()[:2000],
            "duracion": seconds if tipo == "temporizador" else 0,
            "inicio": time.time(),
            "acumulado": 0,
            "pausado": False,
            "creado": datetime.now().isoformat(timespec="seconds"),
        }
        _write(data)
        return view(data) or {}


def pause() -> dict:
    with _lock:
        data = _read()
        if not data.get("activo"):
            raise ValueError("No hay nada activo.")
        if not data.get("pausado"):
            data["acumulado"] = _elapsed(data)
            data["pausado"] = True
            data["inicio"] = 0
            _write(data)
        return view(data) or {}


def resume() -> dict:
    with _lock:
        data = _read()
        if not data.get("activo"):
            raise ValueError("No hay nada activo.")
        if data.get("pausado"):
            data["pausado"] = False
            data["inicio"] = time.time()
            _write(data)
        return view(data) or {}


def stop() -> dict | None:
    with _lock:
        data = _read()
        if not data.get("activo"):
            return None
        last = view(data)
        _write({"activo": False, "ultimo": {**(last or {}), "detenido": datetime.now().isoformat(timespec="seconds")}})
        return last


def tick() -> dict | None:
    with _lock:
        data = _read()
        if not data.get("activo") or data.get("tipo") != "temporizador" or data.get("pausado"):
            return None
        if _elapsed(data) < float(data.get("duracion") or 0):
            return None
        done = view(data) or {}
        _write({"activo": False, "ultimo": {**done, "terminado": datetime.now().isoformat(timespec="seconds")}})
        return done


def _loop() -> None:
    while True:
        try:
            done = tick()
            if done and _on_done:
                _on_done(done)
        except Exception as exc:  # noqa: BLE001
            print(f"temporizador: {exc}", flush=True)
        time.sleep(0.5)


def start_clock() -> None:
    global _started
    if _started:
        return
    _started = True
    threading.Thread(target=_loop, daemon=True, name="temporizador").start()


def describe(item: dict | None) -> str:
    if not item:
        return "No hay temporizador ni cronómetro activo."
    name = f" «{item['titulo']}»" if item.get("titulo") else ""
    state = " (en pausa)" if item.get("pausado") else ""
    if item.get("tipo") == "temporizador":
        return f"Temporizador{name}{state}: faltan {fmt(item.get('restante') or 0)} de {fmt(item.get('duracion') or 0)}."
    return f"Cronómetro{name}{state}: lleva {fmt(item.get('transcurrido') or 0)}."


def tool(args: dict) -> dict:
    action = str(args.get("accion") or "estado").strip().lower()
    try:
        if action == "estado":
            return {"ok": True, "texto": describe(current())}
        if action == "iniciar":
            seconds = float(args.get("segundos") or 0) + float(args.get("minutos") or 0) * 60 + float(args.get("horas") or 0) * 3600
            item = start(str(args.get("tipo") or "temporizador"), seconds, str(args.get("titulo") or ""), str(args.get("nota") or ""))
            return {"ok": True, "texto": "Listo. " + describe(item)}
        if action == "pausar":
            return {"ok": True, "texto": "En pausa. " + describe(pause())}
        if action == "reanudar":
            return {"ok": True, "texto": "Sigue corriendo. " + describe(resume())}
        if action == "detener":
            last = stop()
            if not last:
                return {"ok": True, "texto": "No había nada activo."}
            if last.get("tipo") == "cronometro":
                return {"ok": True, "texto": f"Detuve el cronómetro en {fmt(last.get('transcurrido') or 0)}."}
            return {"ok": True, "texto": f"Detuve el temporizador; faltaban {fmt(last.get('restante') or 0)}."}
    except ValueError as exc:
        return {"ok": False, "texto": str(exc)}
    return {"ok": False, "texto": "Acción desconocida. Usa estado, iniciar, pausar, reanudar o detener."}
