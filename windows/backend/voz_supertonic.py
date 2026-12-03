"""Voz local con Supertonic 3: español, inglés e hindi en el mismo modelo.

Los pesos están en data/voces/supertonic (OpenRAIL-M). La lectura sigue el ejemplo
archivado de Supertone, que es MIT. Si el modelo no está o falla, el servidor
sigue con la voz de Windows.
"""
from __future__ import annotations

import json
import re
import tempfile
import threading
import wave
from pathlib import Path
from unicodedata import normalize

import numpy as np

from backend.voz_local import sentence_language

RATE = 44100
STEPS = 8
SPEED = 1.05
GAP = 0.12
_NEEDED = (
    "duration_predictor.onnx",
    "text_encoder.onnx",
    "vector_estimator.onnx",
    "vocoder.onnx",
    "tts.json",
    "unicode_indexer.json",
)
_SENTENCES = re.compile(r"(?<=[.!?…])\s+|(?<=[।॥])\s*|\n+")
_EMOJI = re.compile(
    "[\U0001f600-\U0001f64f\U0001f300-\U0001f5ff\U0001f680-\U0001f6ff"
    "\U0001f700-\U0001f77f\U0001f780-\U0001f7ff\U0001f800-\U0001f8ff"
    "\U0001f900-\U0001f9ff\U0001fa00-\U0001fa6f\U0001fa70-\U0001faff"
    "\u2600-\u26ff\u2700-\u27bf\U0001f1e6-\U0001f1ff]+",
    flags=re.UNICODE,
)
_ABBREV = (
    r"(?<!Mr\.)(?<!Mrs\.)(?<!Ms\.)(?<!Dr\.)(?<!Prof\.)(?<!Sr\.)(?<!Jr\.)"
    r"(?<!Ph\.D\.)(?<!etc\.)(?<!e\.g\.)(?<!i\.e\.)(?<!vs\.)(?<!Inc\.)"
    r"(?<!Ltd\.)(?<!Co\.)(?<!Corp\.)(?<!St\.)(?<!Ave\.)(?<!Blvd\.)(?<!\b[A-Z]\.)(?<=[.!?])\s+"
)


def _mask(lengths: np.ndarray, max_len: int | None = None) -> np.ndarray:
    max_len = int(max_len or lengths.max())
    ids = np.arange(0, max_len)
    mask = (ids < np.expand_dims(lengths, axis=1)).astype(np.float32)
    return mask.reshape(-1, 1, max_len)


def _chunks(text: str, max_len: int = 280) -> list[str]:
    paragraphs = [p.strip() for p in re.split(r"\n\s*\n+", text.strip()) if p.strip()]
    chunks: list[str] = []
    for paragraph in paragraphs:
        current = ""
        for sentence in re.split(_ABBREV, paragraph):
            if len(current) + len(sentence) + 1 <= max_len:
                current += (" " if current else "") + sentence
            else:
                if current:
                    chunks.append(current.strip())
                current = sentence
        if current:
            chunks.append(current.strip())
    return chunks or [text.strip()]


class SupertonicVoice:
    """Una voz femenina y una masculina. El idioma se elige en cada frase."""

    def __init__(self, folder: Path) -> None:
        self.folder = folder
        self._lock = threading.Lock()
        self._tts = None
        self._styles: dict[bool, object] = {}
        self._last = ""

    def available(self) -> bool:
        onnx = self.folder / "onnx"
        voices = self.folder / "voice_styles"
        return all((onnx / name).is_file() and (onnx / name).stat().st_size > 1000 for name in _NEEDED) and (
            voices / "F1.json"
        ).is_file() and (voices / "M1.json").is_file()

    def ready(self) -> bool:
        return self._tts is not None

    def open(self) -> None:
        if self._tts is not None:
            return
        with self._lock:
            if self._tts is not None:
                return
            import onnxruntime as ort

            onnx = self.folder / "onnx"
            opts = ort.SessionOptions()
            opts.intra_op_num_threads = 4
            opts.inter_op_num_threads = 1
            opts.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
            providers = ["CPUExecutionProvider"]

            def session(name: str):
                return ort.InferenceSession(str(onnx / name), opts, providers=providers)

            cfgs = json.loads((onnx / "tts.json").read_text(encoding="utf-8"))
            indexer = json.loads((onnx / "unicode_indexer.json").read_text(encoding="utf-8"))
            self._tts = _Engine(
                cfgs,
                indexer,
                session("duration_predictor.onnx"),
                session("text_encoder.onnx"),
                session("vector_estimator.onnx"),
                session("vocoder.onnx"),
            )
            self._styles = {
                False: _style(self.folder / "voice_styles" / "F1.json"),
                True: _style(self.folder / "voice_styles" / "M1.json"),
            }

    def audio(self, text: str, default: str = "es", male: bool = False, speed: float = SPEED) -> np.ndarray:
        self.open()
        parts: list[np.ndarray] = []
        gap = np.zeros(int(RATE * GAP), dtype=np.float32)
        for sentence in (s.strip() for s in _SENTENCES.split(str(text or "").strip())):
            if not sentence or not any(c.isalnum() for c in sentence):
                continue
            lang = sentence_language(sentence, self._last or default)
            if len(re.findall(r"[a-zA-Z']+", sentence)) > 3 or lang == "hi":
                self._last = lang
            with self._lock:
                audio = self._tts.speak(sentence, lang, self._styles[bool(male)], STEPS, speed)
            if not audio.size:
                continue
            if parts:
                parts.append(gap)
            parts.append(audio)
        return np.concatenate(parts) if parts else np.zeros(0, dtype=np.float32)

    def pcm(self, text: str, default: str = "es", male: bool = False) -> tuple[int, bytes]:
        audio = self.audio(text, default, male)
        if not audio.size:
            return RATE, b""
        data = (np.clip(audio, -1.0, 1.0) * 32767).astype("<i2").tobytes()
        return RATE, data

    def to_wav(self, text: str, default: str = "es", male: bool = False) -> str:
        _rate, pcm = self.pcm(text, default, male)
        if not pcm:
            raise RuntimeError("Sin texto para leer.")
        handle = tempfile.NamedTemporaryFile(prefix="luna-voz-", suffix=".wav", delete=False)
        path = handle.name
        handle.close()
        with wave.open(path, "wb") as out:
            out.setnchannels(1)
            out.setsampwidth(2)
            out.setframerate(RATE)
            out.writeframes(pcm)
        return path

    def forget(self) -> None:
        self._last = ""


class _Style:
    def __init__(self, ttl: np.ndarray, dp: np.ndarray) -> None:
        self.ttl = ttl
        self.dp = dp


def _style(path: Path) -> _Style:
    voice = json.loads(path.read_text(encoding="utf-8"))
    ttl_dims = voice["style_ttl"]["dims"]
    dp_dims = voice["style_dp"]["dims"]
    ttl = np.array(voice["style_ttl"]["data"], dtype=np.float32).reshape(ttl_dims[1], ttl_dims[2])
    dp = np.array(voice["style_dp"]["data"], dtype=np.float32).reshape(dp_dims[1], dp_dims[2])
    return _Style(ttl[None], dp[None])


class _Engine:
    def __init__(self, cfgs: dict, indexer: list, dp, text_enc, vector_est, vocoder) -> None:
        self.cfgs = cfgs
        self.indexer = indexer
        self.dp = dp
        self.text_enc = text_enc
        self.vector_est = vector_est
        self.vocoder = vocoder
        self.sample_rate = int(cfgs["ae"]["sample_rate"])
        self.base_chunk = int(cfgs["ae"]["base_chunk_size"])
        self.compress = int(cfgs["ttl"]["chunk_compress_factor"])
        self.ldim = int(cfgs["ttl"]["latent_dim"])

    def _prepare(self, text: str, lang: str) -> str:
        text = normalize("NFKD", text)
        text = _EMOJI.sub("", text)
        for old, new in (
            ("–", "-"), ("‑", "-"), ("—", "-"), ("_", " "),
            ("\u201c", '"'), ("\u201d", '"'), ("\u2018", "'"), ("\u2019", "'"),
            ("´", "'"), ("`", "'"), ("[", " "), ("]", " "), ("|", " "), ("/", " "), ("#", " "),
            ("→", " "), ("←", " "), ("@", " at "),
        ):
            text = text.replace(old, new)
        text = re.sub(r"[♥☆♡©\\]", "", text)
        text = re.sub(r"\s+", " ", text).strip()
        if text and not re.search(r"[.!?;:,'\"')\]}…。」』】〉》›»]$", text):
            text += "."
        return f"<{lang}>{text}</{lang}>"

    def _ids(self, texts: list[str]) -> tuple[np.ndarray, np.ndarray]:
        lengths = np.array([len(text) for text in texts], dtype=np.int64)
        ids = np.zeros((len(texts), int(lengths.max())), dtype=np.int64)
        space = self.indexer[ord(" ")]
        for i, text in enumerate(texts):
            for j, char in enumerate(text):
                code = ord(char)
                ids[i, j] = self.indexer[code] if code < len(self.indexer) else space
        return ids, _mask(lengths)

    def speak(self, text: str, lang: str, style: _Style, steps: int, speed: float) -> np.ndarray:
        pieces = [self._prepare(part, lang) for part in _chunks(text)]
        audio: list[np.ndarray] = []
        gap = np.zeros(int(self.sample_rate * GAP), dtype=np.float32)
        for piece in pieces:
            wav = self._infer(piece, style, steps, speed)
            if audio:
                audio.append(gap)
            audio.append(wav)
        return np.concatenate(audio) if audio else np.zeros(0, dtype=np.float32)

    def _infer(self, text: str, style: _Style, steps: int, speed: float) -> np.ndarray:
        text_ids, text_mask = self._ids([text])
        duration = self.dp.run(None, {"text_ids": text_ids, "style_dp": style.dp, "text_mask": text_mask})[0]
        duration = duration / speed
        text_emb = self.text_enc.run(None, {"text_ids": text_ids, "style_ttl": style.ttl, "text_mask": text_mask})[0]
        wav_len = float(duration.max()) * self.sample_rate
        chunk = self.base_chunk * self.compress
        latent_len = int((wav_len + chunk - 1) / chunk)
        latent_dim = self.ldim * self.compress
        noisy = np.random.randn(1, latent_dim, latent_len).astype(np.float32)
        latent_mask = _mask(((duration * self.sample_rate).astype(np.int64) + chunk - 1) // chunk)
        noisy *= latent_mask
        total = np.array([steps], dtype=np.float32)
        for step in range(steps):
            noisy = self.vector_est.run(
                None,
                {
                    "noisy_latent": noisy,
                    "text_emb": text_emb,
                    "style_ttl": style.ttl,
                    "text_mask": text_mask,
                    "latent_mask": latent_mask,
                    "current_step": np.array([step], dtype=np.float32),
                    "total_step": total,
                },
            )[0]
        wav = self.vocoder.run(None, {"latent": noisy})[0]
        samples = int(self.sample_rate * float(duration[0]))
        return np.asarray(wav[0, :samples], dtype=np.float32)
