"""Toma nota de una reunión: escucha el audio del PC (y el micrófono), transcribe por tramos y anota lo importante."""

from __future__ import annotations

import io
import threading
import time
import wave
from datetime import datetime
from html import escape

RATE = 16000
CHUNK_SECONDS = 30
MAX_SECONDS = 4 * 3600
SILENCE_RMS = 0.0035

_lock = threading.RLock()
_session: dict | None = None
_notas = None
_process = None
_summarize = None


def setup(notas_module, process_chunk, summarize) -> None:
    """process_chunk(wav, puntos_previos) -> {"texto", "puntos"}; summarize(titulo, transcripcion, puntos) -> markdown."""
    global _notas, _process, _summarize
    _notas = notas_module
    _process = process_chunk
    _summarize = summarize


def state() -> dict | None:
    with _lock:
        if not _session:
            return None
        return {
            "activa": True,
            "fase": _session["fase"],
            "titulo": _session["titulo"],
            "nota": _session["nota_id"],
            "inicio": _session["inicio"],
            "transcurrido": round(time.time() - _session["inicio"], 1),
            "nivel": round(_session["nivel"], 3),
            "puntos": len(_session["puntos"]),
            "ultimo": _session["puntos"][-1]["texto"] if _session["puntos"] else "",
            "lista": [dict(item) for item in _session["puntos"][-60:]],
            "tramos": len(_session["tramos"]),
            "error": _session.get("error") or "",
            "microfono": _session["mic"],
        }


def _wav(samples) -> bytes:
    import numpy as np

    pcm = (np.clip(samples, -1.0, 1.0) * 32767).astype("<i2").tobytes()
    out = io.BytesIO()
    with wave.open(out, "wb") as handle:
        handle.setnchannels(1)
        handle.setsampwidth(2)
        handle.setframerate(RATE)
        handle.writeframes(pcm)
    return out.getvalue()


def _render(session: dict, resumen: str = "") -> str:
    started = datetime.fromtimestamp(session["inicio"])
    meta = f"Reunión del {started.strftime('%Y-%m-%d')} · inicio {started.strftime('%H:%M')}"
    if session.get("fin"):
        meta += f" · fin {datetime.fromtimestamp(session['fin']).strftime('%H:%M')}"
    parts = [f'<p class="meta">{escape(meta)}</p>']
    if resumen:
        parts.append(_notas.to_html(resumen.strip()))
    parts.append("<h2>Puntos importantes" + (" (durante la reunión)" if resumen else "") + "</h2>")
    if session["puntos"]:
        parts.append("<ul>" + "".join(
            f'<li><span class="hora">{escape(item["hora"])}</span> {escape(item["texto"])}</li>' for item in session["puntos"]
        ) + "</ul>")
    else:
        parts.append("<p><em>Todavía nada importante.</em></p>")
    body = "".join(
        f'<p class="tramo"><span class="hora">{escape(item["hora"])}</span> {escape(item["texto"])}</p>' for item in session["tramos"]
    ) or "<p><em>Todavía no hay audio con voz.</em></p>"
    parts.append(f"<details><summary>Transcripción completa</summary>{body}</details>")
    return "".join(parts)


def _save(session: dict, resumen: str = "") -> None:
    try:
        _notas.update(session["nota_id"], {"contenido": _render(session, resumen)})
    except KeyError:
        session["error"] = "La nota de la reunión se borró."


def _capture(source: str, session: dict) -> None:
    import warnings

    import numpy as np
    import soundcard as sc

    warnings.filterwarnings("ignore", category=Warning, module="soundcard")
    try:
        if source == "pc":
            # macOS no deja grabar lo que suena en el Mac sin un dispositivo virtual
            # (BlackHole, Loopback, Soundflower). Se usa el primero que esté instalado.
            device = None
            for mic in sc.all_microphones(include_loopback=True):
                label = str(mic.name).lower()
                if any(key in label for key in ("blackhole", "loopback", "soundflower", "aggregate")):
                    device = mic
                    break
            if device is None:
                raise RuntimeError(
                    "Para oír el audio del Mac instala BlackHole (gratis) y envía el sonido a ese dispositivo"
                )
        else:
            device = sc.default_microphone()
        with device.recorder(samplerate=RATE, channels=1, blocksize=1024) as recorder:
            while not session["stop"].is_set():
                block = recorder.record(numframes=RATE // 4)
                mono = np.asarray(block, dtype="float32").reshape(-1)
                with session["buffer_lock"]:
                    session["buffers"][source].append(mono)
                level = float(np.sqrt(np.mean(mono * mono))) if mono.size else 0.0
                session["niveles"][source] = level
                session["nivel"] = min(1.0, max(session["niveles"].values()) * 8)
    except Exception as exc:  # noqa: BLE001
        session["error"] = f"No pude escuchar {'el audio del PC' if source == 'pc' else 'el micrófono'}: {exc}"


def _take(session: dict):
    import numpy as np

    with session["buffer_lock"]:
        parts = {name: np.concatenate(chunks) if chunks else np.zeros(0, dtype="float32") for name, chunks in session["buffers"].items()}
        for name in session["buffers"]:
            session["buffers"][name] = []
    size = max((len(part) for part in parts.values()), default=0)
    if not size:
        return None
    mixed = np.zeros(size, dtype="float32")
    for part in parts.values():
        mixed[: len(part)] += part
    return mixed


def _handle(session: dict, samples) -> None:
    import numpy as np

    if samples is None or len(samples) < RATE:
        return
    rms = float(np.sqrt(np.mean(samples * samples)))
    if rms < SILENCE_RMS:
        return
    peak = float(np.max(np.abs(samples))) or 1.0
    if peak < 0.5:
        samples = samples * min(4.0, 0.7 / peak)
    stamp = datetime.now().strftime("%H:%M")
    try:
        result = _process(_wav(samples), [item["texto"] for item in session["puntos"][-15:]]) or {}
    except Exception as exc:  # noqa: BLE001
        session["error"] = f"No pude transcribir un tramo: {exc}"
        session["tramos"].append({"hora": stamp, "texto": "(no pude transcribir este tramo)"})
        _save(session)
        return
    text = str(result.get("texto") or "").strip()
    if text:
        session["tramos"].append({"hora": stamp, "texto": text})
        session["error"] = ""
    for point in result.get("puntos") or []:
        point = str(point or "").strip(" -•\n")
        if point:
            session["puntos"].append({"hora": stamp, "texto": point})
    _save(session)


def _worker(session: dict) -> None:
    next_cut = time.time() + CHUNK_SECONDS
    while not session["stop"].is_set():
        time.sleep(0.25)
        if time.time() - session["inicio"] > MAX_SECONDS:
            session["stop"].set()
            break
        if time.time() >= next_cut:
            next_cut = time.time() + CHUNK_SECONDS
            _handle(session, _take(session))
    for thread in session["capturas"]:
        thread.join(timeout=2)
    session["fase"] = "resumiendo"
    _handle(session, _take(session))
    session["fin"] = time.time()
    resumen = ""
    if session["tramos"]:
        try:
            transcript = "\n".join(f"[{item['hora']}] {item['texto']}" for item in session["tramos"])
            resumen = _summarize(session["titulo"], transcript, [item["texto"] for item in session["puntos"]]) or ""
        except Exception as exc:  # noqa: BLE001
            resumen = f"## Resumen\n(No pude hacer el resumen final: {exc})"
    _save(session, resumen)
    global _session
    with _lock:
        if _session is session:
            _session = None


def start(titulo: str = "", mic: bool = True) -> dict:
    global _session
    if _notas is None or _process is None:
        raise RuntimeError("La toma de notas no está lista.")
    try:
        import soundcard  # noqa: F401
    except ImportError as exc:
        raise RuntimeError("Falta la librería soundcard para escuchar el audio del PC.") from exc
    with _lock:
        if _session:
            raise ValueError("Ya estoy tomando nota de una reunión. Detenla antes de empezar otra.")
        now = datetime.now()
        title = str(titulo or "").strip()[:120] or f"Reunión {now.strftime('%Y-%m-%d %H:%M')}"
        note = _notas.create({"titulo": title, "carpeta": "Reuniones", "contenido": ""})
        session = {
            "titulo": title,
            "nota_id": note["id"],
            "inicio": time.time(),
            "fase": "escuchando",
            "nivel": 0.0,
            "niveles": {"pc": 0.0, "mic": 0.0},
            "buffers": {"pc": [], "mic": []} if mic else {"pc": []},
            "buffer_lock": threading.Lock(),
            "puntos": [],
            "tramos": [],
            "stop": threading.Event(),
            "mic": bool(mic),
            "capturas": [],
        }
        _save(session)
        for source in session["buffers"]:
            thread = threading.Thread(target=_capture, args=(source, session), daemon=True, name=f"reunion-{source}")
            session["capturas"].append(thread)
            thread.start()
        threading.Thread(target=_worker, args=(session,), daemon=True, name="reunion").start()
        _session = session
        return state() or {}


def stop() -> dict | None:
    with _lock:
        session = _session
        if not session:
            return None
        session["stop"].set()
        session["fase"] = "resumiendo"
        return {"titulo": session["titulo"], "nota": session["nota_id"]}


def tool(args: dict) -> dict:
    action = str(args.get("accion") or "estado").strip().lower()
    try:
        if action == "iniciar":
            item = start(str(args.get("titulo") or ""), args.get("microfono") is not False)
            return {
                "ok": True,
                "texto": f"Empecé a tomar nota de «{item['titulo']}» escuchando el audio del PC"
                + (" y el micrófono" if item.get("microfono") else "")
                + ". Voy anotando lo importante en la carpeta Reuniones de Notas. Mientras tanto no respondo a mi nombre "
                "ni hablo, para no interrumpir. Para terminar, la persona toca el botón rojo de la isla o Terminar en Ajustes, Notas. "
                "Díselo en una frase y cuelga la llamada.",
                "nota": item["nota"],
            }
        if action == "detener":
            last = stop()
            if not last:
                return {"ok": True, "texto": "No estaba tomando nota de ninguna reunión."}
            return {"ok": True, "texto": f"Dejé de escuchar. Estoy terminando el resumen de «{last['titulo']}» en Notas; queda listo en unos segundos.", "nota": last["nota"]}
        current = state()
        if not current:
            return {"ok": True, "texto": "No estoy tomando nota de ninguna reunión."}
        minutes = int(current["transcurrido"] // 60)
        return {"ok": True, "texto": f"Tomando nota de «{current['titulo']}» hace {minutes} min; llevo {current['puntos']} puntos importantes. Último: {current['ultimo'] or '(nada aún)'}"}
    except (ValueError, RuntimeError) as exc:
        return {"ok": False, "texto": str(exc)}
