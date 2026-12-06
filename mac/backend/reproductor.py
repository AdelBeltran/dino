"""Un solo reproductor de PCM. Las frases se encolan seguidas, sin abrir un proceso por frase.

Cada 40 ms se mide el volumen. La apertura de la boca usa ese nivel contra el pico de la frase.
"""

from __future__ import annotations

import threading
import time
import wave
from array import array

RATE = 24000
FRAME = int(RATE * 0.04)  # 40 ms

_lock = threading.Lock()
_queue: list[tuple[float, float, list[float]]] = []
_peak = 1.0
_playing_until = 0.0
_stop_gen = 0
_worker: threading.Thread | None = None
_jobs: list[tuple[int, bytes]] = []
_job_ready = threading.Condition()
_player = None
_held: list = []


def _rms(samples: list[float]) -> float:
    if not samples:
        return 0.0
    total = sum(value * value for value in samples)
    return (total / len(samples)) ** 0.5


def _remember(pcm: bytes, start: float) -> float:
    global _peak
    values = array("h")
    values.frombytes(pcm[: len(pcm) // 2 * 2])
    floats = [sample / 32768 for sample in values]
    marks: list[float] = []
    for offset in range(0, len(floats), FRAME):
        piece = floats[offset:offset + FRAME]
        if not piece:
            continue
        level = _rms(piece)
        marks.append(level)
    duration = len(floats) / RATE
    with _lock:
        loud = max(marks) if marks else 0.0
        if start <= time.monotonic() + 0.05:
            _peak = max(loud, 0.02)
        else:
            _peak = max(_peak, loud, 0.02)
        _queue.append((start, start + duration, marks))
        cutoff = time.monotonic() - 1
        _queue[:] = [item for item in _queue if item[1] > cutoff]
    return duration


def levels() -> dict:
    now = time.monotonic()
    with _lock:
        peak = _peak or 0.02
        current = 0.0
        recent: list[float] = []
        for start, end, marks in _queue:
            if not marks or now < start or now > end:
                continue
            index = min(len(marks) - 1, int((now - start) * 25))
            current = marks[index]
            recent = [round(min(1, item / peak), 3) for item in marks[max(0, index - 6):index + 1]]
        talking = now < _playing_until
        nivel = 0.0 if not talking else min(1.0, current / peak)
    return {"hablando": talking, "nivel": round(nivel, 3), "pico": round(peak, 4), "niveles": recent}


def speaking() -> bool:
    return time.monotonic() < _playing_until


def stop() -> None:
    global _stop_gen, _playing_until, _peak
    with _job_ready:
        _stop_gen += 1
        _jobs.clear()
        _job_ready.notify()
    player = _player
    if player is not None:
        try:
            player.stop()
            player.play()
        except Exception:  # noqa: BLE001
            pass
    with _lock:
        _playing_until = 0
        _queue.clear()
        _peak = 1.0
        _held.clear()


def enqueue(pcm: bytes, rate: int = RATE) -> None:
    if rate != RATE and pcm:
        pcm = _resample(pcm, rate)
    if not pcm:
        return
    global _worker
    with _job_ready:
        _jobs.append((_stop_gen, pcm))
        if _worker is None or not _worker.is_alive():
            _worker = threading.Thread(target=_run, daemon=True, name="reproductor")
            _worker.start()
        _job_ready.notify()


def enqueue_wav(path: str) -> None:
    with wave.open(path, "rb") as wav:
        rate = wav.getframerate() or RATE
        channels = wav.getnchannels() or 1
        width = wav.getsampwidth() or 2
        raw = wav.readframes(wav.getnframes())
    if width != 2 or channels != 1:
        raw = _to_mono16(raw, width, channels)
    enqueue(raw, rate)


def _to_mono16(raw: bytes, width: int, channels: int) -> bytes:
    if width == 2:
        samples = array("h")
        samples.frombytes(raw[: len(raw) // 2 * 2])
    else:
        return b""
    if channels > 1:
        samples = array("h", (samples[index] for index in range(0, len(samples), channels)))
    return samples.tobytes()


def _resample(pcm: bytes, rate: int) -> bytes:
    import numpy as np

    samples = np.frombuffer(pcm[: len(pcm) // 2 * 2], dtype=np.int16).astype(np.float32)
    if samples.size < 2:
        return pcm
    count = max(1, int(samples.size * RATE / rate))
    out = np.interp(np.linspace(0, samples.size - 1, count), np.arange(samples.size), samples)
    return np.clip(out, -32768, 32767).astype(np.int16).tobytes()


def _run() -> None:
    global _player
    engine = None
    player = None
    fmt = None
    try:
        engine, player, fmt = _open_engine()
        _player = player
    except Exception as exc:  # noqa: BLE001
        print(f"reproductor: {exc}", flush=True)
    while True:
        with _job_ready:
            while not _jobs:
                _job_ready.wait()
            gen, pcm = _jobs.pop(0)
            current = _stop_gen
        if gen != current:
            continue
        if engine is None or player is None or fmt is None:
            _play_afplay(pcm)
            continue
        try:
            _schedule(player, fmt, pcm)
        except Exception as exc:  # noqa: BLE001
            print(f"reproductor cola: {exc}", flush=True)
            _play_afplay(pcm)


def _open_engine():
    from AVFoundation import AVAudioEngine, AVAudioFormat, AVAudioPlayerNode

    fmt = AVAudioFormat.alloc().initWithCommonFormat_sampleRate_channels_interleaved_(1, float(RATE), 1, False)
    engine = AVAudioEngine.alloc().init()
    player = AVAudioPlayerNode.alloc().init()
    engine.attachNode_(player)
    engine.connect_to_format_(player, engine.mainMixerNode(), fmt)
    ok, error = engine.startAndReturnError_(None)
    if not ok:
        raise RuntimeError(error or "no arrancó el audio")
    player.play()
    return engine, player, fmt


def _schedule(player, fmt, pcm: bytes) -> None:
    global _playing_until
    samples = array("h")
    samples.frombytes(pcm[: len(pcm) // 2 * 2])
    if not samples:
        return
    now = time.monotonic()
    start = max(now, _playing_until)
    duration = _remember(samples.tobytes(), start)
    with _lock:
        _playing_until = start + duration
    buf = _buffer(fmt, samples)

    def release(kept=buf) -> None:
        try:
            _held.remove(kept)
        except ValueError:
            pass

    _held.append(buf)
    player.scheduleBuffer_completionHandler_(buf, release)
    if not player.isPlaying():
        player.play()


def _buffer(fmt, samples: array):
    from AVFoundation import AVAudioPCMBuffer

    count = len(samples)
    buf = AVAudioPCMBuffer.alloc().initWithPCMFormat_frameCapacity_(fmt, count)
    buf.setFrameLength_(count)
    channel = buf.floatChannelData()[0]
    for index, sample in enumerate(samples):
        channel[index] = sample / 32768
    return buf


def _play_afplay(pcm: bytes) -> None:
    import os
    import subprocess
    import tempfile

    global _playing_until
    handle = tempfile.NamedTemporaryFile(prefix="dino-voz-", suffix=".wav", delete=False)
    path = handle.name
    handle.close()
    with wave.open(path, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(RATE)
        wav.writeframes(pcm)
    now = time.monotonic()
    duration = _remember(pcm, now)
    with _lock:
        _playing_until = now + duration
    try:
        subprocess.run(["/usr/bin/afplay", path], check=False)
    finally:
        try:
            os.remove(path)
        except OSError:
            pass
        with _lock:
            _playing_until = min(_playing_until, time.monotonic())
