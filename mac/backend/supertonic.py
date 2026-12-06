"""Voz local Supertonic 3. Vive en user/modelos/voz y corre en CPU con ONNX."""

from __future__ import annotations

import json
import re
import threading
import wave
from pathlib import Path
from unicodedata import normalize

import numpy as np

from backend.descargas import pull_file
from backend.macos import user_dir

VOICE_BASE = (
    "https://huggingface.co/supertone-oss-archive/supertonic-3/resolve/"
    "aafc6e32416a594460b32413efc49d7fe4ce6d46"
)
VOICE_FILES: list[dict[str, object]] = [
    {"archivo": "onnx/duration_predictor.onnx", "bytes": 3_700_147},
    {"archivo": "onnx/text_encoder.onnx", "bytes": 36_416_150},
    {"archivo": "onnx/vector_estimator.onnx", "bytes": 256_534_781},
    {"archivo": "onnx/vocoder.onnx", "bytes": 101_424_195},
    {"archivo": "onnx/tts.json", "bytes": 8_253},
    {"archivo": "onnx/unicode_indexer.json", "bytes": 277_676},
    {"archivo": "voice_styles/F1.json", "bytes": 292_046},
    {"archivo": "voice_styles/M1.json", "bytes": 291_748},
]
VOICE_BYTES = 398_944_996
VOICE_MARGIN = 64
VOICE_STEPS = 8
VOICE_SPEED = 1.05
VOICE_PAUSE = 0.12
VOICE_NAME = "Supertonic 3"
DISK_RESERVE = 300_000_000
LANGS = ("es", "en", "hi")

_LOCK = threading.Lock()
_STATE: dict[str, object] = {"estado": "idle", "recibidos": 0, "orden": ""}
_ENGINE_LOCK = threading.Lock()
_ENGINE: dict[str, object] = {}


def voice_dir() -> Path:
    return user_dir() / "modelos" / "voz"


def voice_path(item: dict[str, object]) -> Path:
    return voice_dir() / str(item["archivo"])


def voice_part(item: dict[str, object]) -> Path:
    path = voice_path(item)
    return Path(str(path) + ".part")


def _file_ok(item: dict[str, object]) -> bool:
    path = voice_path(item)
    try:
        return path.is_file() and path.stat().st_size >= int(item["bytes"]) - VOICE_MARGIN
    except OSError:
        return False


def installed() -> bool:
    return all(_file_ok(item) for item in VOICE_FILES)


def _on_disk() -> int:
    total = 0
    for item in VOICE_FILES:
        for candidate in (voice_path(item), voice_part(item)):
            try:
                if candidate.is_file():
                    total += candidate.stat().st_size
            except OSError:
                pass
    return min(total, VOICE_BYTES)


def _snapshot() -> dict[str, object]:
    with _LOCK:
        return dict(_STATE)


def _set(**updates: object) -> None:
    with _LOCK:
        _STATE.update(updates)


def cancelled() -> bool:
    return _snapshot().get("orden") == "cancelar"


def downloading() -> bool:
    return _snapshot().get("estado") == "descargando"


def status() -> dict[str, object]:
    state = _snapshot()
    ready = installed()
    estado = str(state.get("estado") or "idle")
    if ready and estado != "descargando":
        estado = "listo"
    elif not ready and estado == "listo":
        estado = "idle"
    got = VOICE_BYTES if estado == "listo" else max(int(state.get("recibidos") or 0), _on_disk())
    percent = 100 if estado == "listo" else int(got * 100 / VOICE_BYTES) if VOICE_BYTES else 0
    if percent > 100:
        percent = 100
    data: dict[str, object] = {
        "estado": estado,
        "instalado": ready and estado != "descargando",
        "bytes": VOICE_BYTES,
        "recibidos": got,
        "porcentaje": percent,
        "orden": str(state.get("orden") or ""),
    }
    if data["instalado"]:
        data["nombre"] = VOICE_NAME
    return data


def remove_files() -> None:
    for item in VOICE_FILES:
        for candidate in (voice_path(item), voice_part(item)):
            try:
                candidate.unlink(missing_ok=True)
            except OSError:
                pass
    with _ENGINE_LOCK:
        _ENGINE.clear()


def _pull() -> None:
    folder = voice_dir()
    folder.mkdir(parents=True, exist_ok=True)
    done_before = 0
    try:
        for item in VOICE_FILES:
            dest = voice_path(item)
            expected = int(item["bytes"])
            if _file_ok(item):
                done_before += expected
                _set(recibidos=done_before)
                continue
            dest.parent.mkdir(parents=True, exist_ok=True)
            part = voice_part(item)
            pull_file(
                f"{VOICE_BASE}/{item['archivo']}",
                part,
                expected,
                done_before,
                cancelled,
                lambda total: _set(recibidos=total),
                margin=VOICE_MARGIN,
            )
            if cancelled():
                remove_files()
                _set(estado="idle", recibidos=0, orden="")
                return
            if part.stat().st_size < expected - VOICE_MARGIN:
                raise RuntimeError("incompleto")
            part.replace(dest)
            done_before += expected
            _set(recibidos=done_before)
        _set(estado="listo" if installed() else "error", recibidos=VOICE_BYTES, orden="")
    except Exception:
        if cancelled():
            remove_files()
            _set(estado="idle", recibidos=0, orden="")
            return
        _set(estado="error", orden="")


def start_download() -> None:
    _set(estado="descargando", recibidos=_on_disk(), orden="")
    threading.Thread(target=_pull, daemon=True).start()


def _lang(lang: str) -> str:
    chosen = str(lang or "").strip().lower()
    return chosen if chosen in LANGS else "es"


def _style_name(genero: str) -> str:
    return "M1" if str(genero or "").strip().lower() == "hombre" else "F1"


class _Unicode:
    def __init__(self, indexer: list) -> None:
        self.indexer = indexer

    def _preprocess(self, text: str, lang: str) -> str:
        text = normalize("NFKD", text)
        emoji = re.compile(
            "[\U0001f600-\U0001f64f\U0001f300-\U0001f5ff\U0001f680-\U0001f6ff"
            "\U0001f700-\U0001f77f\U0001f780-\U0001f7ff\U0001f800-\U0001f8ff"
            "\U0001f900-\U0001f9ff\U0001fa00-\U0001fa6f\U0001fa70-\U0001faff"
            "\u2600-\u26ff\u2700-\u27bf\U0001f1e6-\U0001f1ff]+",
            flags=re.UNICODE,
        )
        text = emoji.sub("", text)
        for old, new in {
            "–": "-", "‑": "-", "—": "-", "_": " ",
            "\u201c": '"', "\u201d": '"', "\u2018": "'", "\u2019": "'",
            "´": "'", "`": "'", "[": " ", "]": " ", "|": " ", "/": " ",
            "#": " ", "→": " ", "←": " ",
        }.items():
            text = text.replace(old, new)
        text = re.sub(r"[♥☆♡©\\]", "", text)
        for old, new in {"@": " at ", "e.g.,": "for example, ", "i.e.,": "that is, "}.items():
            text = text.replace(old, new)
        text = re.sub(r"\s+([,.;:!?])", r"\1", text)
        text = re.sub(r"\s+'", "'", text)
        text = re.sub(r"\s+", " ", text).strip()
        if text and not re.search(r"[.!?;:,'\"')\]}…。」』】〉》›»]$", text):
            text += "."
        return f"<{lang}>{text}</{lang}>"

    def __call__(self, text: str, lang: str) -> tuple[np.ndarray, np.ndarray]:
        clean = self._preprocess(text, lang)
        values = np.array([ord(char) for char in clean], dtype=np.uint16)
        text_ids = np.array([[self.indexer[int(val)] for val in values]], dtype=np.int64)
        lengths = np.array([text_ids.shape[1]], dtype=np.int64)
        ids = np.arange(lengths[0])
        mask = (ids < lengths[:, None]).astype(np.float32).reshape(1, 1, -1)
        return text_ids, mask


def _chunk(text: str, max_len: int = 300) -> list[str]:
    paragraphs = [part.strip() for part in re.split(r"\n\s*\n+", text.strip()) if part.strip()]
    chunks: list[str] = []
    pattern = (
        r"(?<!Mr\.)(?<!Mrs\.)(?<!Ms\.)(?<!Dr\.)(?<!Prof\.)(?<!Sr\.)(?<!Jr\.)"
        r"(?<!Ph\.D\.)(?<!etc\.)(?<!e\.g\.)(?<!i\.e\.)(?<!vs\.)(?<!Inc\.)(?<!Ltd\.)"
        r"(?<!Co\.)(?<!Corp\.)(?<!St\.)(?<!Ave\.)(?<!Blvd\.)(?<!\b[A-Z]\.)(?<=[.!?])\s+"
    )
    for paragraph in paragraphs:
        current = ""
        for sentence in re.split(pattern, paragraph):
            if len(current) + len(sentence) + 1 <= max_len:
                current += (" " if current else "") + sentence
            else:
                if current:
                    chunks.append(current.strip())
                current = sentence
        if current:
            chunks.append(current.strip())
    return chunks or [text.strip()]


def _length_mask(lengths: np.ndarray) -> np.ndarray:
    max_len = int(lengths.max())
    ids = np.arange(max_len)
    return (ids < lengths[:, None]).astype(np.float32).reshape(-1, 1, max_len)


def load() -> dict[str, object]:
    if not installed():
        raise RuntimeError("Falta Supertonic 3 en user/modelos/voz.")
    with _ENGINE_LOCK:
        cached = _ENGINE.get("model")
        if isinstance(cached, dict):
            return cached
        from backend.dependencias import ensure_onnxruntime
        from backend.macos import user_dir

        ensure_onnxruntime(user_dir())
        import onnxruntime as ort

        onnx_dir = voice_dir() / "onnx"
        opts = ort.SessionOptions()
        opts.intra_op_num_threads = 4
        providers = ["CPUExecutionProvider"]
        sessions = {
            name: ort.InferenceSession(str(onnx_dir / f"{name}.onnx"), sess_options=opts, providers=providers)
            for name in ("duration_predictor", "text_encoder", "vector_estimator", "vocoder")
        }
        cfgs = json.loads((onnx_dir / "tts.json").read_text(encoding="utf-8"))
        indexer = json.loads((onnx_dir / "unicode_indexer.json").read_text(encoding="utf-8"))
        model = {"sessions": sessions, "cfgs": cfgs, "text": _Unicode(indexer), "styles": {}}
        _ENGINE["model"] = model
        print("voz local: Supertonic 3 en CPU", flush=True)
        return model


def _style(model: dict[str, object], genero: str) -> tuple[np.ndarray, np.ndarray]:
    styles = model["styles"]
    assert isinstance(styles, dict)
    name = _style_name(genero)
    cached = styles.get(name)
    if isinstance(cached, tuple):
        return cached
    raw = json.loads((voice_dir() / "voice_styles" / f"{name}.json").read_text(encoding="utf-8"))
    ttl_dims = raw["style_ttl"]["dims"]
    dp_dims = raw["style_dp"]["dims"]
    ttl = np.array(raw["style_ttl"]["data"], dtype=np.float32).reshape(1, ttl_dims[1], ttl_dims[2])
    dp = np.array(raw["style_dp"]["data"], dtype=np.float32).reshape(1, dp_dims[1], dp_dims[2])
    styles[name] = (ttl, dp)
    return ttl, dp


def synthesize(text: str, genero: str = "mujer", lang: str = "es") -> tuple[np.ndarray, int]:
    clean = re.sub(r"\s+", " ", str(text or "")).strip()
    if not clean:
        return np.zeros(0, dtype=np.float32), 44100
    model = load()
    sessions = model["sessions"]
    assert isinstance(sessions, dict)
    cfgs = model["cfgs"]
    assert isinstance(cfgs, dict)
    processor = model["text"]
    assert isinstance(processor, _Unicode)
    language = _lang(lang)
    style_ttl, style_dp = _style(model, genero)
    sample_rate = int(cfgs["ae"]["sample_rate"])
    base_chunk = int(cfgs["ae"]["base_chunk_size"])
    compress = int(cfgs["ttl"]["chunk_compress_factor"])
    latent_dim = int(cfgs["ttl"]["latent_dim"]) * compress
    pieces: list[np.ndarray] = []
    with _ENGINE_LOCK:
        for piece in _chunk(clean):
            text_ids, text_mask = processor(piece, language)
            duration = np.asarray(
                sessions["duration_predictor"].run(
                    None, {"text_ids": text_ids, "style_dp": style_dp, "text_mask": text_mask}
                )[0],
                dtype=np.float32,
            ).reshape(-1) / VOICE_SPEED
            text_emb = sessions["text_encoder"].run(
                None, {"text_ids": text_ids, "style_ttl": style_ttl, "text_mask": text_mask}
            )[0]
            seconds = float(duration[0])
            wav_len = int(seconds * sample_rate)
            latent_len = int((wav_len + base_chunk * compress - 1) / (base_chunk * compress))
            latent = np.random.randn(1, latent_dim, latent_len).astype(np.float32)
            latent_lengths = (np.array([wav_len], dtype=np.int64) + base_chunk * compress - 1) // (base_chunk * compress)
            latent_mask = _length_mask(latent_lengths)
            latent *= latent_mask
            total = np.array([VOICE_STEPS], dtype=np.float32)
            for step in range(VOICE_STEPS):
                latent = sessions["vector_estimator"].run(
                    None,
                    {
                        "noisy_latent": latent,
                        "text_emb": text_emb,
                        "style_ttl": style_ttl,
                        "text_mask": text_mask,
                        "latent_mask": latent_mask,
                        "current_step": np.array([step], dtype=np.float32),
                        "total_step": total,
                    },
                )[0]
            wav = np.asarray(sessions["vocoder"].run(None, {"latent": latent})[0], dtype=np.float32).reshape(-1)
            keep = max(0, int(sample_rate * seconds))
            pieces.append(wav[:keep])
            pieces.append(np.zeros(int(VOICE_PAUSE * sample_rate), dtype=np.float32))
    if pieces:
        pieces.pop()
    audio = np.concatenate(pieces) if pieces else np.zeros(0, dtype=np.float32)
    return audio, sample_rate


def write_wav(audio: np.ndarray, rate: int) -> str:
    import tempfile

    handle = tempfile.NamedTemporaryFile(prefix="dino-voz-", suffix=".wav", delete=False)
    path = handle.name
    handle.close()
    pcm = np.clip(np.asarray(audio, dtype=np.float32), -1.0, 1.0)
    raw = (pcm * 32767.0).astype(np.int16).tobytes()
    with wave.open(path, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(rate)
        wav.writeframes(raw)
    return path


def pcm16(audio: np.ndarray, rate: int, out_rate: int) -> bytes:
    pcm = np.clip(np.asarray(audio, dtype=np.float32), -1.0, 1.0)
    if rate != out_rate and pcm.size > 1:
        count = int(pcm.size * out_rate / rate)
        pcm = np.interp(np.linspace(0, pcm.size - 1, count), np.arange(pcm.size), pcm).astype(np.float32)
    return (pcm * 32767.0).astype(np.int16).tobytes()


assert sum(int(item["bytes"]) for item in VOICE_FILES) == VOICE_BYTES
