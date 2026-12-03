"""Notas de la persona en user/notas.json: título, contenido, carpeta, fecha y hora."""

from __future__ import annotations

import html
import json
import re
import shutil
import threading
import unicodedata
import uuid
from datetime import datetime
from html.parser import HTMLParser
from pathlib import Path

MAX_CONTENT = 400_000

_lock = threading.RLock()
_path: Path | None = None


def setup(user_dir: Path) -> None:
    global _path
    _path = user_dir / "notas.json"


def _read() -> list[dict]:
    if _path is None or not _path.exists():
        return []
    try:
        data = json.loads(_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError:
        try:
            shutil.copy2(_path, _path.with_name(f"notas.danado-{datetime.now():%Y%m%d-%H%M%S}.json"))
        except OSError:
            pass
        raise RuntimeError("El archivo de notas está dañado; guardé una copia y no lo toqué.") from None
    except OSError:
        return []
    items = data.get("notas") if isinstance(data, dict) else None
    items = [item for item in items or [] if isinstance(item, dict) and item.get("id")]
    for item in items:
        content = str(item.get("contenido") or "")
        if content.strip() and not _HTML_HINT.search(content):
            item["contenido"] = to_html(content)
    return items


def _write(items: list[dict]) -> None:
    if _path is None:
        return
    _path.parent.mkdir(parents=True, exist_ok=True)
    if _path.exists():
        try:
            shutil.copy2(_path, _path.with_name("notas.respaldo.json"))
        except OSError:
            pass
    tmp = _path.with_suffix(".tmp")
    tmp.write_text(json.dumps({"notas": items}, ensure_ascii=False, indent=2), encoding="utf-8")
    tmp.replace(_path)


ALLOWED = {
    "p", "br", "h2", "h3", "h4", "ul", "ol", "li", "strong", "b", "em", "i", "u", "s", "code", "pre",
    "blockquote", "hr", "a", "span", "mark", "table", "thead", "tbody", "tr", "th", "td", "details", "summary", "div",
}
VOID = {"br", "hr"}
CLASSES = {"hora", "meta", "tramo"}
_HTML_HINT = re.compile(r"<(p|h[1-6]|ul|ol|li|div|br|strong|b|em|table|blockquote|details|span)\b", re.I)


class _Sanitizer(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.out: list[str] = []
        self.open: list[str] = []
        self.skip = 0

    def handle_starttag(self, tag, attrs):
        tag = {"h1": "h2", "h5": "h4", "h6": "h4"}.get(tag, tag)
        if tag in {"script", "style", "iframe", "object"}:
            self.skip += 1
            return
        if self.skip or tag not in ALLOWED:
            return
        extra = ""
        values = dict(attrs)
        if tag == "a" and re.match(r"^(https?:|mailto:)", str(values.get("href") or ""), re.I):
            extra = f' href="{html.escape(values["href"], quote=True)}" target="_blank" rel="noreferrer"'
        if values.get("class") in CLASSES:
            extra += f' class="{values["class"]}"'
        self.out.append(f"<{tag}{extra}>")
        if tag not in VOID:
            self.open.append(tag)

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in VOID and self.open and self.open[-1] == tag:
            self.handle_endtag(tag)

    def handle_endtag(self, tag):
        tag = {"h1": "h2", "h5": "h4", "h6": "h4"}.get(tag, tag)
        if tag in {"script", "style", "iframe", "object"}:
            self.skip = max(0, self.skip - 1)
            return
        if self.skip or tag not in self.open:
            return
        while self.open:
            last = self.open.pop()
            self.out.append(f"</{last}>")
            if last == tag:
                break

    def handle_data(self, data):
        if not self.skip:
            self.out.append(html.escape(data, quote=False))

    def result(self) -> str:
        return "".join(self.out) + "".join(f"</{tag}>" for tag in reversed(self.open))


def sanitize(markup: str) -> str:
    parser = _Sanitizer()
    parser.feed(markup)
    parser.close()
    return parser.result()


def _inline(text: str) -> str:
    text = html.escape(text, quote=False)
    text = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", text)
    text = re.sub(r"(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])", r"<em>\1</em>", text)
    return re.sub(r"`([^`]+)`", r"<code>\1</code>", text)


def to_html(text: str) -> str:
    """Contenido de una nota siempre en HTML limpio; acepta HTML, markdown sencillo o texto plano."""
    text = str(text or "").replace("\r\n", "\n")
    if not text.strip():
        return ""
    if _HTML_HINT.search(text):
        return sanitize(text)
    out: list[str] = []
    paragraph: list[str] = []
    listing = ""

    def flush() -> None:
        nonlocal listing
        if paragraph:
            out.append("<p>" + "<br>".join(_inline(line) for line in paragraph) + "</p>")
            paragraph.clear()
        if listing:
            out.append(f"</{listing}>")
            listing = ""

    for raw in text.split("\n"):
        line = raw.strip()
        heading = re.match(r"^(#{1,4})\s+(.*)$", line)
        bullet = re.match(r"^[-*•]\s+(.*)$", line)
        number = re.match(r"^\d+[.)]\s+(.*)$", line)
        if not line:
            flush()
        elif heading:
            flush()
            level = min(4, max(2, len(heading.group(1)) + 1))
            out.append(f"<h{level}>{_inline(heading.group(2))}</h{level}>")
        elif bullet or number:
            kind = "ul" if bullet else "ol"
            if paragraph:
                out.append("<p>" + "<br>".join(_inline(item) for item in paragraph) + "</p>")
                paragraph.clear()
            if listing != kind:
                if listing:
                    out.append(f"</{listing}>")
                out.append(f"<{kind}>")
                listing = kind
            out.append(f"<li>{_inline((bullet or number).group(1))}</li>")
        elif line in {"---", "***"}:
            flush()
            out.append("<hr>")
        else:
            if listing:
                out.append(f"</{listing}>")
                listing = ""
            paragraph.append(line)
    flush()
    return "".join(out)


class _Plain(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.out: list[str] = []
        self.lists: list[list] = []

    def handle_starttag(self, tag, attrs):
        if tag in {"p", "div", "h2", "h3", "h4", "ul", "ol", "table", "blockquote", "details", "pre", "tr"}:
            self.out.append("\n")
        if tag in {"h2", "h3", "h4"}:
            self.out.append("#" * (int(tag[1]) - 1) + " ")
        elif tag in {"ul", "ol"}:
            self.lists.append([tag, 0])
        elif tag == "li":
            depth = "  " * max(0, len(self.lists) - 1)
            if self.lists and self.lists[-1][0] == "ol":
                self.lists[-1][1] += 1
                self.out.append(f"\n{depth}{self.lists[-1][1]}. ")
            else:
                self.out.append(f"\n{depth}- ")
        elif tag == "br":
            self.out.append("\n")
        elif tag == "hr":
            self.out.append("\n---\n")
        elif tag in {"strong", "b"}:
            self.out.append("**")
        elif tag in {"td", "th"}:
            self.out.append(" | ")

    def handle_endtag(self, tag):
        if tag in {"ul", "ol"} and self.lists:
            self.lists.pop()
            self.out.append("\n")
        elif tag in {"strong", "b"}:
            self.out.append("**")
        elif tag in {"p", "div", "h2", "h3", "h4", "blockquote", "summary", "pre"}:
            self.out.append("\n")

    def handle_data(self, data):
        self.out.append(data)


def plain(content: str) -> str:
    """Texto legible (estilo markdown) de una nota en HTML, para buscar y para que la IA la lea."""
    content = str(content or "")
    if not _HTML_HINT.search(content):
        return content
    parser = _Plain()
    parser.feed(content)
    parser.close()
    text = "".join(parser.out).replace("****", "")
    text = re.sub(r"[ \t]+\n", "\n", text)
    return re.sub(r"\n{3,}", "\n\n", text).strip()


def fold(text: str) -> str:
    text = unicodedata.normalize("NFKD", str(text or "").lower())
    return "".join(ch for ch in text if not unicodedata.combining(ch))


def _name_key(item: dict):
    parts = re.split(r"(\d+)", fold(item.get("titulo") or ""))
    return [int(part) if part.isdigit() else part for part in parts]


def _now() -> str:
    return datetime.now().isoformat(timespec="minutes")


def _clean_moment(value: object, fallback: str) -> str:
    text = str(value or "").strip().replace(" ", "T")
    if not text:
        return fallback
    try:
        return datetime.fromisoformat(text).isoformat(timespec="minutes")
    except ValueError:
        raise ValueError("La fecha debe ser AAAA-MM-DD HH:MM.") from None


def _clean(base: dict, data: dict) -> dict:
    note = dict(base)
    if "titulo" in data:
        note["titulo"] = str(data.get("titulo") or "").strip()[:160]
    if "contenido" in data:
        note["contenido"] = to_html(str(data.get("contenido") or "")[:MAX_CONTENT])
    if "carpeta" in data:
        note["carpeta"] = re.sub(r"\s+", " ", str(data.get("carpeta") or "")).strip()[:60]
    if "fecha" in data:
        note["fecha"] = _clean_moment(data.get("fecha"), note.get("fecha") or _now())
    if "fijada" in data:
        note["fijada"] = bool(data.get("fijada"))
    if not note.get("titulo"):
        first = next((line.strip("#*- ").strip() for line in plain(note.get("contenido") or "").splitlines() if line.strip()), "")
        note["titulo"] = first[:80] or "Nota sin título"
    return note


def list_notes(carpeta: str | None = None, orden: str = "nombre") -> list[dict]:
    with _lock:
        items = _read()
    if carpeta is not None:
        wanted = fold(carpeta)
        items = [item for item in items if fold(item.get("carpeta") or "") == wanted]
    if orden == "fecha":
        return sorted(items, key=lambda item: str(item.get("fecha") or ""), reverse=True)
    return sorted(items, key=_name_key)


def get(note_id: str) -> dict | None:
    with _lock:
        return next((item for item in _read() if item.get("id") == note_id), None)


def create(data: dict) -> dict:
    with _lock:
        now = _now()
        note = _clean({"id": uuid.uuid4().hex[:12], "creada": now, "actualizada": now, "fecha": now, "carpeta": "", "contenido": "", "fijada": False}, data)
        items = _read()
        items.append(note)
        _write(items)
        return note


def update(note_id: str, data: dict) -> dict:
    with _lock:
        items = _read()
        for index, item in enumerate(items):
            if item.get("id") == note_id:
                note = _clean(item, data)
                if data.get("agregar"):
                    note["contenido"] = (str(note.get("contenido") or "") + to_html(str(data["agregar"]).strip()))[:MAX_CONTENT]
                note["actualizada"] = _now()
                items[index] = note
                _write(items)
                return note
    raise KeyError(note_id)


def delete(note_id: str) -> bool:
    with _lock:
        items = _read()
        kept = [item for item in items if item.get("id") != note_id]
        if len(kept) == len(items):
            return False
        _write(kept)
        return True


def folders() -> list[dict]:
    counts: dict[str, int] = {}
    for item in list_notes():
        name = item.get("carpeta") or ""
        counts[name] = counts.get(name, 0) + 1
    return [{"carpeta": name, "total": total} for name, total in sorted(counts.items(), key=lambda pair: fold(pair[0]))]


def find(text: str) -> dict | None:
    needle = str(text or "").strip().strip("[]").strip()
    if not needle:
        return None
    items = _read()
    for item in items:
        if item.get("id") == needle:
            return item
    folded = fold(needle)
    exact = [item for item in items if fold(item.get("titulo") or "").strip() == folded]
    if len(exact) == 1:
        return exact[0]
    matches = [item for item in items if folded in fold(item.get("titulo") or "")]
    return matches[0] if len(matches) == 1 else None


def _snippet(content: str, words: list[str], size: int = 240) -> str:
    content = plain(content)
    folded = fold(content)
    spot = min((folded.find(word) for word in words if folded.find(word) >= 0), default=0)
    start = max(0, spot - size // 3)
    piece = content[start:start + size].replace("\n", " ")
    return ("…" if start else "") + piece.strip() + ("…" if start + size < len(content) else "")


def search(query: str, limit: int = 8) -> list[dict]:
    words = [word for word in re.findall(r"\w+", fold(query)) if len(word) > 1]
    if not words:
        return []
    phrase = fold(query).strip()
    scored = []
    for item in _read():
        title = fold(item.get("titulo") or "")
        body = fold(plain(item.get("contenido") or ""))
        folder = fold(item.get("carpeta") or "")
        score = 0.0
        for word in words:
            score += title.count(word) * 6 + folder.count(word) * 3 + min(body.count(word), 12)
        if phrase and len(words) > 1 and phrase in body:
            score += 10
        if phrase and phrase in title:
            score += 15
        hit_words = sum(1 for word in words if word in title or word in body or word in folder)
        if not hit_words:
            continue
        score *= hit_words / len(words)
        scored.append((score, item))
    scored.sort(key=lambda pair: pair[0], reverse=True)
    return [dict(item, extracto=_snippet(str(item.get("contenido") or ""), words)) for _score, item in scored[:limit]]


def _line(item: dict) -> str:
    folder = f" · carpeta {item['carpeta']}" if item.get("carpeta") else ""
    size = len(plain(item.get("contenido") or ""))
    return f"[{item['id']}] {item.get('titulo')} ({str(item.get('fecha') or '').replace('T', ' ')}{folder}, {size} caracteres)"


def tool(args: dict) -> dict:
    action = str(args.get("accion") or "listar").strip().lower()
    try:
        if action == "cerrar":
            return {"ok": True, "texto": "Cerré el panel de notas de la isla."}
        if action == "mostrar":
            items = list_notes(None, "fecha" if args.get("orden") == "fecha" else "nombre")
            if not items:
                return {"ok": True, "texto": "No hay notas todavía; la isla muestra la lista vacía."}
            return {"ok": True, "texto": f"Abrí en la isla sus {len(items)} notas, con scroll, para ordenarlas, leerlas o borrarlas ahí. Díselo en una frase."}
        if action == "listar":
            folder = args.get("carpeta")
            items = list_notes(str(folder) if folder not in (None, "") else None, "fecha" if args.get("orden") == "fecha" else "nombre")
            if not items:
                return {"ok": True, "texto": "No hay notas" + (" en esa carpeta." if folder else " todavía.")}
            shown = items[:120]
            more = f"\n… y {len(items) - len(shown)} más." if len(items) > len(shown) else ""
            return {"ok": True, "texto": f"{len(items)} notas:\n" + "\n".join(_line(item) for item in shown) + more}
        if action == "carpetas":
            found = folders()
            if not found:
                return {"ok": True, "texto": "No hay notas todavía."}
            return {"ok": True, "texto": "\n".join(f"{row['carpeta'] or '(sin carpeta)'}: {row['total']}" for row in found)}
        if action == "buscar":
            query = str(args.get("consulta") or args.get("buscar") or "").strip()
            hits = search(query)
            if not hits:
                return {"ok": True, "texto": f"No encontré notas sobre «{query}». Prueba con otras palabras o llama listar."}
            return {
                "ok": True,
                "texto": "\n\n".join(f"{_line(item)}\n{item['extracto']}" for item in hits) + "\n\nSi necesitas el texto completo, llama leer con el id.",
                "id": hits[0]["id"],
            }
        if action == "crear":
            data = {key: args[key] for key in ("titulo", "contenido", "carpeta", "fecha") if args.get(key) not in (None, "")}
            note = create(data)
            return {"ok": True, "texto": f"Creé la nota {_line(note)}.", "id": note["id"]}
        if action == "ordenar":
            changes = args.get("cambios") if isinstance(args.get("cambios"), list) else []
            done, missing = [], []
            for change in changes[:300]:
                if not isinstance(change, dict):
                    continue
                target = find(str(change.get("id") or ""))
                if target is None:
                    missing.append(str(change.get("id")))
                    continue
                patch = {key: change[key] for key in ("carpeta", "titulo") if key in change}
                if patch:
                    update(target["id"], patch)
                    done.append(target["id"])
            text = f"Organicé {len(done)} notas."
            if missing:
                text += f" No encontré: {', '.join(missing[:10])}."
            return {"ok": True, "texto": text}
        target = find(str(args.get("id") or "")) or find(str(args.get("buscar") or ""))
        if target is None:
            return {"ok": False, "texto": "No encontré una sola nota con eso. Llama buscar o listar y usa el id."}
        if action == "leer":
            content = plain(target.get("contenido") or "")
            start = max(0, int(args.get("desde") or 0))
            piece = content[start:start + 20000]
            more = f"\n[Siguen {len(content) - start - len(piece)} caracteres; llama leer con desde={start + len(piece)}.]" if start + len(piece) < len(content) else ""
            return {"ok": True, "texto": f"{_line(target)}\n\n{piece}{more}", "id": target["id"]}
        if action == "editar":
            data = {key: args[key] for key in ("titulo", "contenido", "carpeta", "fecha", "agregar") if args.get(key) not in (None,)}
            if not data:
                return {"ok": False, "texto": "No dijiste qué cambiar."}
            note = update(target["id"], data)
            return {"ok": True, "texto": f"Actualicé {_line(note)}.", "id": note["id"]}
        if action == "borrar":
            delete(target["id"])
            return {"ok": True, "texto": f"Borré la nota {target.get('titulo')}."}
    except ValueError as exc:
        return {"ok": False, "texto": str(exc)}
    except KeyError:
        return {"ok": False, "texto": "Esa nota ya no existe."}
    return {"ok": False, "texto": "Acción desconocida. Usa mostrar, cerrar, listar, carpetas, buscar, leer, crear, editar, ordenar o borrar."}
