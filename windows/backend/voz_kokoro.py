"""Voz local con Kokoro 82M (Apache-2.0): la versión grande de la familia de Paradee.

El modelo int8 y las voces están en data/voces/kokoro. La pronunciación sale del
mismo convertidor de Paradee, así que no hace falta eSpeak. Si falta o falla,
el servidor sigue con Supertonic y, si esa tampoco está, con la voz de Windows.
"""
from __future__ import annotations

import json
import re
import tempfile
import threading
import wave
from pathlib import Path

import numpy as np

from backend.paradee_g2p import G2P
from backend.voz_local import english_digits, sentence_language

RATE = 24000
SPEED = 1.0
GAP = 0.12
MAX_TOKENS = 500
_SENTENCES = re.compile(r"(?<=[.!?…])\s+|(?<=[।॥])\s*|\n+")
_LANG = {"es": "es", "en": "en-us", "hi": "hi"}
_VOICE = {
    ("es", False): "ef_dora",
    ("es", True): "em_alex",
    ("en", False): "af_heart",
    ("en", True): "am_adam",
    ("hi", False): "hf_alpha",
    ("hi", True): "hm_omega",
}


class KokoroVoice:
    """Lee cada frase con la voz de su idioma. Mujer o hombre según el ajuste."""

    def __init__(self, folder: Path) -> None:
        self.folder = folder
        self._g2p_folder = folder.parent / "paradee"
        self._lock = threading.Lock()
        self._session = None
        self._voices = None
        self._vocab: dict[str, int] = {}
        self._g2p = None
        self._tokens_name = "input_ids"
        self._style_name = "style"
        self._speed_name = "speed"
        self._last = ""

    def available(self) -> bool:
        names = ("kokoro-v1.0.int8.onnx", "voices-v1.0.bin", "vocab.json")
        g2p = ("g2p.onnx", "g2p.json.gz")
        return all((self.folder / name).is_file() and (self.folder / name).stat().st_size > 1000 for name in names) and all(
            (self._g2p_folder / name).is_file() for name in g2p
        )

    def ready(self) -> bool:
        return self._session is not None

    def open(self) -> None:
        if self._session is not None:
            return
        with self._lock:
            if self._session is not None:
                return
            import onnxruntime as ort

            opts = ort.SessionOptions()
            opts.intra_op_num_threads = 4
            opts.inter_op_num_threads = 1
            opts.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
            session = ort.InferenceSession(
                str(self.folder / "kokoro-v1.0.int8.onnx"), opts, providers=["CPUExecutionProvider"]
            )
            names = [item.name for item in session.get_inputs()]
            self._tokens_name = next((name for name in names if "token" in name or name in {"input_ids", "tokens"}), names[0])
            self._style_name = next((name for name in names if "style" in name), "style")
            self._speed_name = next((name for name in names if "speed" in name), "speed")
            self._session = session
            self._voices = np.load(self.folder / "voices-v1.0.bin")
            self._vocab = json.loads((self.folder / "vocab.json").read_text(encoding="utf-8"))
            self._g2p = G2P(str(self._g2p_folder))

    def _voice(self, lang: str, male: bool) -> np.ndarray:
        name = _VOICE[(lang, male)]
        if name not in self._voices:
            prefix = name[:2]
            name = next((key for key in self._voices.files if key.startswith(prefix)), self._voices.files[0])
        return self._voices[name]

    def _style(self, voice: np.ndarray, count: int) -> np.ndarray:
        row = np.asarray(voice[min(count, len(voice)) - 1], dtype=np.float32)
        want = next(item.shape for item in self._session.get_inputs() if item.name == self._style_name)
        while row.ndim < len(want):
            row = row[None]
        return row

    def _speak(self, text: str, lang: str, male: bool) -> np.ndarray:
        if lang == "en":
            text = english_digits(text)
        text = text.replace("।", ".").replace("॥", ".")
        phonemes = self._g2p(text, _LANG[lang])
        tokens = [self._vocab[char] for char in phonemes if char in self._vocab][:MAX_TOKENS]
        if not tokens:
            return np.zeros(0, dtype=np.float32)
        voice = self._voice(lang, male)
        ids = np.array([[0, *tokens, 0]], dtype=np.int64)
        style = self._style(voice, len(tokens))
        speed_input = next(item for item in self._session.get_inputs() if item.name == self._speed_name)
        speed_type = np.float32 if "float" in str(speed_input.type) else np.int64
        speed = np.array([SPEED if speed_type is np.float32 else 1], dtype=speed_type)
        audio = self._session.run(
            None,
            {self._tokens_name: ids, self._style_name: style, self._speed_name: speed},
        )[0]
        return np.asarray(audio, dtype=np.float32).reshape(-1)

    def audio(self, text: str, default: str = "es", male: bool = False) -> np.ndarray:
        self.open()
        parts: list[np.ndarray] = []
        gap = np.zeros(int(RATE * GAP), dtype=np.float32)
        for sentence in (piece.strip() for piece in _SENTENCES.split(str(text or "").strip())):
            if not sentence or not any(char.isalnum() for char in sentence):
                continue
            lang = sentence_language(sentence, self._last or default)
            if len(re.findall(r"[a-zA-Z']+", sentence)) > 3 or lang == "hi":
                self._last = lang
            with self._lock:
                spoken = self._speak(sentence, lang, male)
            if not spoken.size:
                continue
            if parts:
                parts.append(gap)
            parts.append(spoken)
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
