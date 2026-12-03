"""Voz local en español, inglés e hindi con Paradee (Apache-2.0): un modelo de 8 MB que corre en cualquier CPU.

Cada frase se lee con la voz de su idioma. La pronunciación sale del modelito propio de Paradee, sin eSpeak
ni spaCy. Los archivos están en data/voces/paradee.
"""
from __future__ import annotations

import json
import re
import tempfile
import threading
import wave
from pathlib import Path

import numpy as np

RATE = 24000
MAX_PHONEMES = 510
VOICES = ["af_heart", "bf_isabella", "am_puck", "bm_fable", "hf_alpha", "hm_omega", "ff_siwis", "em_alex"]
# Paradee solo trae una voz en español, de hombre.
PICK = {
    ("es", False): "em_alex",
    ("es", True): "em_alex",
    ("en", False): "af_heart",
    ("en", True): "am_puck",
    ("hi", False): "hf_alpha",
    ("hi", True): "hm_omega",
}
G2P_LANG = {"es": "es", "en": "en-us", "hi": "hi"}

_DEVANAGARI = re.compile(r"[\u0900-\u097F]")
_SPANISH_MARKS = re.compile(r"[ñáéíóúü¿¡]", re.IGNORECASE)
_WORD = re.compile(r"[a-zA-Z']+")
_ES_WORDS = {
    "el", "la", "los", "las", "de", "del", "que", "y", "en", "un", "una", "es", "por", "para", "con", "no",
    "se", "lo", "su", "al", "como", "pero", "sí", "si", "ya", "muy", "más", "tu", "te", "mi", "me", "hola",
    "gracias", "bueno", "claro", "listo", "tienes", "puedo", "quieres", "esta", "este", "eso", "hay", "son",
}
_EN_WORDS = {
    "the", "and", "is", "are", "you", "your", "to", "of", "it", "that", "this", "for", "with", "on", "in",
    "i", "i'm", "a", "an", "be", "have", "has", "do", "don't", "can", "will", "what", "how", "hello", "hi",
    "yes", "okay", "sure", "thanks", "please", "here", "there", "my", "me", "we", "they", "was", "not",
}
_SENTENCES = re.compile(r"(?<=[.!?…])\s+|(?<=[।॥])\s*|\n+")

_ONES = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
         "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"]
_TENS = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"]


def english_number(n: int) -> str:
    if n < 20:
        return _ONES[n]
    if n < 100:
        return _TENS[n // 10] + ("" if n % 10 == 0 else " " + _ONES[n % 10])
    if n < 1000:
        rest = n % 100
        return _ONES[n // 100] + " hundred" + ("" if rest == 0 else " " + english_number(rest))
    for size, name in ((10**9, "billion"), (10**6, "million"), (1000, "thousand")):
        if n >= size:
            rest = n % size
            return english_number(n // size) + " " + name + ("" if rest == 0 else " " + english_number(rest))
    return str(n)


def english_digits(text: str) -> str:
    """El modelito no lee cifras en inglés: se escriben con letras antes."""
    text = re.sub(r"(?<=\d),(?=\d{3}\b)", "", text)
    text = re.sub(r"(\d)\s?%", r"\1 percent", text)
    text = text.replace("&", " and ")

    def decimal(match: re.Match) -> str:
        whole, part = match.group(1), match.group(2)
        return english_number(int(whole)) + " point " + " ".join(_ONES[int(d)] for d in part)

    text = re.sub(r"\b(\d{1,9})\.(\d+)\b", decimal, text)
    text = re.sub(r"\b(\d{1,2}):(\d{2})\b", lambda m: english_number(int(m.group(1))) + (
        "" if m.group(2) == "00" else " " + ("oh " if m.group(2)[0] == "0" else "") + english_number(int(m.group(2)))), text)

    def whole(match: re.Match) -> str:
        digits = match.group(0)
        if len(digits) > 9:
            return " ".join(_ONES[int(d)] for d in digits)
        return english_number(int(digits))

    return re.sub(r"\d+", whole, text)


def sentence_language(text: str, default: str) -> str:
    """El idioma de una frase: hindi si tiene letras devanagari; si no, español o inglés por sus palabras."""
    if _DEVANAGARI.search(text):
        return "hi"
    words = [w.lower() for w in _WORD.findall(text)]
    spanish = sum(1 for w in words if w in _ES_WORDS) + 2 * len(_SPANISH_MARKS.findall(text))
    english = sum(1 for w in words if w in _EN_WORDS)
    if spanish > english:
        return "es"
    if english > spanish:
        return "en"
    return "en" if default == "hi" else default


class LocalVoice:
    """Paradee cargado una vez. `to_wav` da un archivo wav listo para el reproductor del chat."""

    def __init__(self, folder: Path) -> None:
        self.folder = folder
        self._lock = threading.Lock()
        self._session = None
        self._vocab: dict[str, int] = {}
        self._g2p = None
        self._last = ""

    def available(self) -> bool:
        return all((self.folder / name).is_file() for name in ("paradee_int8.onnx", "config.json", "g2p.onnx", "g2p.json.gz"))

    def ready(self) -> bool:
        return self._session is not None

    def open(self) -> None:
        if self._session is not None:
            return
        with self._lock:
            if self._session is not None:
                return
            import onnxruntime as ort

            from backend.paradee_g2p import G2P

            config = json.loads((self.folder / "config.json").read_text(encoding="utf-8"))
            options = ort.SessionOptions()
            options.intra_op_num_threads = 2
            options.inter_op_num_threads = 1
            g2p = G2P(str(self.folder))
            session = ort.InferenceSession(
                str(self.folder / "paradee_int8.onnx"), options, providers=["CPUExecutionProvider"]
            )
            self._vocab = config["vocab"]
            self._g2p = g2p
            self._session = session

    def phonemes(self, text: str, lang: str) -> str:
        if lang == "en":
            text = english_digits(text)
        return self._g2p(text, G2P_LANG[lang])

    def _run(self, phonemes: str, voice: str, speed: float) -> np.ndarray:
        ids = [0] + [self._vocab[c] for c in phonemes if c in self._vocab][:MAX_PHONEMES] + [0]
        feed = {
            "input_ids": np.array([ids], dtype=np.int64),
            "speed": np.array([speed], dtype=np.float32),
            "voice": np.array([VOICES.index(voice)], dtype=np.int64),
        }
        return self._session.run(None, feed)[0][0]

    def audio(self, text: str, default: str = "es", male: bool = False, speed: float = 1.0) -> np.ndarray:
        self.open()
        parts: list[np.ndarray] = []
        gap = np.zeros(int(RATE * 0.12), dtype=np.float32)
        for sentence in (s.strip() for s in _SENTENCES.split(str(text or "").strip())):
            if not sentence or not any(c.isalnum() for c in sentence):
                continue
            lang = sentence_language(sentence, self._last or default)
            if len(_WORD.findall(sentence)) > 3 or lang == "hi":
                self._last = lang
            voice = PICK[(lang, male)]
            phonemes = self.phonemes(sentence, lang)
            while phonemes:
                piece = phonemes
                if len(piece) > MAX_PHONEMES:
                    cut = piece.rfind(" ", 0, MAX_PHONEMES)
                    cut = cut if cut > 0 else MAX_PHONEMES
                    piece = phonemes[:cut]
                phonemes = phonemes[len(piece):].lstrip()
                if parts:
                    parts.append(gap)
                parts.append(self._run(piece, voice, speed))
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
        """Al empezar otra conversación, el idioma vuelve a ser el de la configuración."""
        self._last = ""
