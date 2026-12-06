"""Análisis de cualquier archivo.

Lo que se puede leer aquí mismo (texto, código, Word, Excel, PowerPoint, PDF
con texto, OpenDocument, zip) se saca sin internet. Imágenes, audio, video y
PDF escaneados necesitan un modelo que vea: eso lo hace la función que
registre el servidor con set_vision, y solo si el proveedor lo permite.
Cada archivo se analiza una vez; el resultado queda en memoria.
"""

from __future__ import annotations

import csv
import io
import json
import re
import threading
import zipfile
from pathlib import Path
from typing import Callable
from xml.etree import ElementTree

PART_CHARS = 60_000
TABLE_ROWS = 400
VISION_BYTES = 45 * 1024 * 1024

TEXT_EXT = {
    ".txt", ".md", ".markdown", ".log", ".ini", ".cfg", ".conf", ".toml", ".yaml", ".yml", ".env",
    ".py", ".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs", ".java", ".kt", ".c", ".h", ".cpp", ".hpp",
    ".cs", ".go", ".rs", ".rb", ".php", ".swift", ".dart", ".lua", ".r", ".sql", ".sh", ".bat", ".cmd",
    ".ps1", ".psm1", ".vb", ".vbs", ".css", ".scss", ".less", ".vue", ".svelte", ".srt", ".vtt", ".tex",
    ".gradle", ".properties", ".reg", ".gitignore", ".dockerfile", ".m3u",
}
MARKUP_EXT = {".html", ".htm", ".xml", ".svg", ".xhtml"}
TABLE_EXT = {".csv", ".tsv"}
IMAGE_MIME = {
    ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".webp": "image/webp",
    ".gif": "image/gif", ".bmp": "image/bmp", ".heic": "image/heic", ".heif": "image/heif",
    ".tif": "image/tiff", ".tiff": "image/tiff", ".ico": "image/x-icon",
}
AUDIO_MIME = {
    ".mp3": "audio/mpeg", ".wav": "audio/wav", ".ogg": "audio/ogg", ".oga": "audio/ogg", ".opus": "audio/ogg",
    ".m4a": "audio/mp4", ".aac": "audio/aac", ".flac": "audio/flac", ".wma": "audio/x-ms-wma",
}
VIDEO_MIME = {
    ".mp4": "video/mp4", ".mov": "video/quicktime", ".avi": "video/x-msvideo", ".mkv": "video/x-matroska",
    ".webm": "video/webm", ".wmv": "video/x-ms-wmv", ".mpeg": "video/mpeg", ".mpg": "video/mpeg", ".3gp": "video/3gpp",
}

VisionFn = Callable[[Path, str, str], str]
_vision: VisionFn | None = None
_vision_allowed: Callable[[], bool] = lambda: False
_cache: dict[tuple[str, int, int], dict] = {}
_vision_cache: dict[tuple[str, int, int, str], str] = {}
_busy: dict[tuple[str, int, int], threading.Event] = {}
_lock = threading.Lock()


def set_vision(fn: VisionFn, allowed: Callable[[], bool]) -> None:
    global _vision, _vision_allowed
    _vision = fn
    _vision_allowed = allowed


def _key(path: Path) -> tuple[str, int, int]:
    stat = path.stat()
    return (str(path.resolve()), stat.st_mtime_ns, stat.st_size)


def _size(n: int) -> str:
    value = float(n)
    for unit in ("bytes", "KB", "MB", "GB"):
        if value < 1024 or unit == "GB":
            return f"{int(value)} {unit}" if unit == "bytes" else f"{value:.1f} {unit}"
        value /= 1024
    return f"{n} bytes"


def _decode(data: bytes) -> str:
    for codec in ("utf-8-sig", "utf-16") if data[:2] in {b"\xff\xfe", b"\xfe\xff"} else ("utf-8-sig",):
        try:
            return data.decode(codec)
        except UnicodeDecodeError:
            continue
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return data.decode("cp1252", "replace")


def _looks_text(data: bytes) -> bool:
    head = data[:8192]
    if head[:2] in {b"\xff\xfe", b"\xfe\xff"}:
        return True
    if b"\x00" in head:
        return False
    if not head:
        return True
    weird = sum(1 for byte in head if byte < 9 or 13 < byte < 32)
    return weird / len(head) < 0.02


def _xml_text(raw: bytes, para_tags: tuple[str, ...], cell_tag: str = "", row_tag: str = "") -> str:
    xml = raw.decode("utf-8", "replace")
    if cell_tag:
        xml = xml.replace(f"</{cell_tag}>", f"</{cell_tag}>\t")
    if row_tag:
        xml = xml.replace(f"</{row_tag}>", f"</{row_tag}>\n")
    for tag in para_tags:
        xml = xml.replace(f"</{tag}>", f"</{tag}>\n")
    xml = re.sub(r"<w:tab\s*/>|<a:tab\s*/>|<text:tab\s*/>", "\t", xml)
    xml = re.sub(r"<w:br\s*/>|<a:br\s*/>|<text:line-break\s*/>", "\n", xml)
    text = re.sub(r"<[^>]+>", "", xml)
    for source, target in (("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", '"'), ("&apos;", "'"), ("&#xA;", "\n")):
        text = text.replace(source, target)
    lines = [re.sub(r"[ \t]+$", "", line) for line in text.split("\n")]
    return re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).strip()


def _docx(path: Path) -> dict:
    with zipfile.ZipFile(path) as packed:
        names = packed.namelist()
        body = _xml_text(packed.read("word/document.xml"), ("w:p",), "w:tc", "w:tr")
        extras = []
        for name in sorted(names):
            if re.match(r"word/(header|footer)\d*\.xml$", name):
                part = _xml_text(packed.read(name), ("w:p",))
                if part:
                    extras.append(part)
        images = sum(1 for name in names if name.startswith("word/media/"))
    words = len(body.split())
    details = f"Documento de Word, {words} palabras"
    if images:
        details += f", {images} imágenes dentro"
    text = body + ("\n\n--- encabezados y pies ---\n" + "\n".join(extras) if extras else "")
    return {"tipo": "word", "detalles": details, "texto": text}


def _col_index(ref: str) -> int:
    letters = re.match(r"[A-Z]+", ref or "")
    if not letters:
        return 0
    value = 0
    for char in letters.group(0):
        value = value * 26 + (ord(char) - 64)
    return value - 1


def _xlsx(path: Path) -> dict:
    ns = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
    rel_ns = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id"
    with zipfile.ZipFile(path) as packed:
        names = set(packed.namelist())
        shared: list[str] = []
        if "xl/sharedStrings.xml" in names:
            root = ElementTree.fromstring(packed.read("xl/sharedStrings.xml"))
            for item in root.findall("m:si", ns):
                shared.append("".join(node.text or "" for node in item.iter(f"{{{ns['m']}}}t")))
        sheets: list[tuple[str, str]] = []
        rels: dict[str, str] = {}
        if "xl/_rels/workbook.xml.rels" in names:
            rel_root = ElementTree.fromstring(packed.read("xl/_rels/workbook.xml.rels"))
            for rel in rel_root:
                target = rel.get("Target") or ""
                rels[rel.get("Id") or ""] = target.lstrip("/") if target.startswith("/") else "xl/" + target
        if "xl/workbook.xml" in names:
            book = ElementTree.fromstring(packed.read("xl/workbook.xml"))
            for sheet in book.iter(f"{{{ns['m']}}}sheet"):
                target = rels.get(sheet.get(rel_ns) or "", "")
                if target in names:
                    sheets.append((sheet.get("name") or target, target))
        if not sheets:
            sheets = [(name.rsplit("/", 1)[-1], name) for name in sorted(names) if re.match(r"xl/worksheets/sheet\d+\.xml$", name)]
        blocks: list[str] = []
        summary: list[str] = []
        for title, target in sheets:
            root = ElementTree.fromstring(packed.read(target))
            rows: list[list[str]] = []
            total = 0
            for row in root.iter(f"{{{ns['m']}}}row"):
                total += 1
                if len(rows) >= TABLE_ROWS:
                    continue
                cells: dict[int, str] = {}
                for cell in row.findall("m:c", ns):
                    kind = cell.get("t") or ""
                    value_node = cell.find("m:v", ns)
                    value = value_node.text if value_node is not None and value_node.text is not None else ""
                    if kind == "s" and value.isdigit() and int(value) < len(shared):
                        value = shared[int(value)]
                    elif kind == "inlineStr":
                        value = "".join(node.text or "" for node in cell.iter(f"{{{ns['m']}}}t"))
                    elif kind == "b":
                        value = "VERDADERO" if value == "1" else "FALSO"
                    formula = cell.find("m:f", ns)
                    if formula is not None and formula.text:
                        value = f"{value} (={formula.text})" if value else f"={formula.text}"
                    cells[_col_index(cell.get("r") or "")] = value.replace("\t", " ").replace("\n", " ")
                if cells:
                    width = max(cells) + 1
                    rows.append([cells.get(index, "") for index in range(width)])
            columns = max((len(row) for row in rows), default=0)
            summary.append(f"{title}: {total} filas, {columns} columnas")
            body = "\n".join("\t".join(row) for row in rows)
            if total > TABLE_ROWS:
                body += f"\n... y {total - TABLE_ROWS} filas más"
            blocks.append(f"--- hoja: {title} ---\n{body}")
    return {
        "tipo": "excel",
        "detalles": f"Libro de Excel con {len(sheets)} hojas. " + "; ".join(summary),
        "texto": "\n\n".join(blocks),
    }


def _pptx(path: Path) -> dict:
    with zipfile.ZipFile(path) as packed:
        names = packed.namelist()
        slides = sorted(
            (name for name in names if re.match(r"ppt/slides/slide\d+\.xml$", name)),
            key=lambda name: int(re.findall(r"\d+", name)[-1]),
        )
        blocks = []
        for index, name in enumerate(slides, start=1):
            text = _xml_text(packed.read(name), ("a:p",))
            note_name = f"ppt/notesSlides/notesSlide{index}.xml"
            notes = _xml_text(packed.read(note_name), ("a:p",)) if note_name in names else ""
            block = f"--- diapositiva {index} ---\n{text}"
            if notes:
                block += f"\n(notas: {notes})"
            blocks.append(block)
        images = sum(1 for name in names if name.startswith("ppt/media/"))
    details = f"Presentación de PowerPoint con {len(slides)} diapositivas"
    if images:
        details += f" y {images} imágenes"
    return {"tipo": "powerpoint", "detalles": details, "texto": "\n\n".join(blocks)}


def _opendoc(path: Path) -> dict:
    with zipfile.ZipFile(path) as packed:
        text = _xml_text(packed.read("content.xml"), ("text:p", "text:h"), "table:table-cell", "table:table-row")
    kinds = {".odt": "documento de texto", ".ods": "hoja de cálculo", ".odp": "presentación"}
    return {"tipo": "opendocument", "detalles": f"OpenDocument, {kinds.get(path.suffix.lower(), 'documento')}", "texto": text}


def _pdf(path: Path) -> dict:
    try:
        from pypdf import PdfReader
    except ImportError:
        return {"tipo": "pdf", "detalles": "PDF", "texto": "", "vista": "application/pdf", "nota": "Falta el lector de PDF en este equipo."}
    reader = PdfReader(str(path))
    if reader.is_encrypted:
        try:
            reader.decrypt("")
        except Exception:
            return {"tipo": "pdf", "detalles": "PDF protegido con contraseña", "texto": ""}
    pages = len(reader.pages)
    blocks = []
    chars = 0
    for index, page in enumerate(reader.pages, start=1):
        try:
            text = (page.extract_text() or "").strip()
        except Exception:
            text = ""
        chars += len(text)
        blocks.append(f"--- página {index} ---\n{text}")
        if chars > PART_CHARS * 6:
            blocks.append(f"... y {pages - index} páginas más")
            break
    meta = reader.metadata or {}
    title = str(meta.get("/Title") or "").strip()
    details = f"PDF de {pages} páginas" + (f", título: {title}" if title else "")
    result = {"tipo": "pdf", "detalles": details, "texto": "\n\n".join(blocks)}
    if chars < max(40, pages * 25):
        result["vista"] = "application/pdf"
        result["nota"] = "El PDF casi no tiene texto seleccionable: parece escaneado o hecho de imágenes."
    return result


def _table(path: Path, data: bytes) -> dict:
    text = _decode(data)
    sample = text[:20000]
    delimiter = "\t" if path.suffix.lower() == ".tsv" else ","
    try:
        delimiter = csv.Sniffer().sniff(sample, delimiters=",;\t|").delimiter
    except csv.Error:
        pass
    reader = csv.reader(io.StringIO(text), delimiter=delimiter)
    rows = []
    total = 0
    for row in reader:
        total += 1
        if len(rows) < TABLE_ROWS:
            rows.append(row)
    try:
        has_header = csv.Sniffer().has_header(sample)
    except csv.Error:
        has_header = False
    header = rows[0] if rows else []
    body = "\n".join("\t".join(cell.replace("\t", " ") for cell in row) for row in rows)
    if total > TABLE_ROWS:
        body += f"\n... y {total - TABLE_ROWS} filas más"
    columns = max((len(row) for row in rows), default=0)
    if has_header:
        details = f"Tabla CSV con {max(0, total - 1)} filas de datos y {columns} columnas: " + ", ".join(header[:30])
    else:
        details = f"Tabla CSV sin encabezado, {total} filas y {columns} columnas"
    return {"tipo": "tabla", "detalles": details, "texto": body}


def _json(data: bytes) -> dict:
    text = _decode(data)
    try:
        parsed = json.loads(text)
    except json.JSONDecodeError as exc:
        return {"tipo": "json", "detalles": f"JSON con un error en la línea {exc.lineno}", "texto": text}
    if isinstance(parsed, dict):
        details = f"JSON, objeto con {len(parsed)} claves: " + ", ".join(list(map(str, parsed))[:30])
    elif isinstance(parsed, list):
        details = f"JSON, lista con {len(parsed)} elementos"
    else:
        details = "JSON con un valor suelto"
    pretty = json.dumps(parsed, ensure_ascii=False, indent=2) if len(text) < 2_000_000 else text
    return {"tipo": "json", "detalles": details, "texto": pretty}


def _markup(data: bytes, suffix: str) -> dict:
    raw = _decode(data)
    if suffix in {".html", ".htm", ".xhtml"}:
        title = re.search(r"<title[^>]*>(.*?)</title>", raw, re.I | re.S)
        body = re.sub(r"<(script|style)[^>]*>.*?</\1>", " ", raw, flags=re.I | re.S)
        body = re.sub(r"<br\s*/?>|</(p|div|h\d|li|tr)>", "\n", body, flags=re.I)
        text = re.sub(r"<[^>]+>", " ", body)
        text = re.sub(r"[ \t]+", " ", text)
        text = re.sub(r"\n\s*\n+", "\n\n", text).strip()
        details = "Página web" + (f", título: {title.group(1).strip()}" if title else "")
        return {"tipo": "html", "detalles": details, "texto": text + "\n\n--- código ---\n" + raw}
    return {"tipo": "xml", "detalles": "Archivo XML/SVG", "texto": raw}


def _rtf(data: bytes) -> dict:
    raw = data.decode("latin-1", "replace")
    text = re.sub(r"\\'([0-9a-fA-F]{2})", lambda m: bytes([int(m.group(1), 16)]).decode("cp1252", "replace"), raw)
    text = re.sub(r"\\par[d]?\b", "\n", text)
    text = re.sub(r"\{\\\*[^{}]*\}|\\[a-zA-Z]+-?\d* ?|[{}]", "", text)
    return {"tipo": "rtf", "detalles": "Documento RTF", "texto": re.sub(r"\n{3,}", "\n\n", text).strip()}


def _zip(path: Path) -> dict:
    with zipfile.ZipFile(path) as packed:
        infos = packed.infolist()
    lines = [f"{info.filename}\t{_size(info.file_size)}" for info in infos[:300]]
    if len(infos) > 300:
        lines.append(f"... y {len(infos) - 300} más")
    total = sum(info.file_size for info in infos)
    return {"tipo": "zip", "detalles": f"Comprimido con {len(infos)} elementos, {_size(total)} sin comprimir", "texto": "\n".join(lines)}


def _image(path: Path, mime: str) -> dict:
    details = "Imagen"
    try:
        from PIL import Image

        with Image.open(path) as picture:
            details = f"Imagen {picture.format or path.suffix.upper().lstrip('.')} de {picture.width} x {picture.height} píxeles"
    except Exception:
        pass
    return {"tipo": "imagen", "detalles": details, "texto": "", "vista": mime}


def _binary(path: Path, data: bytes) -> dict:
    head = data[:16]
    kind = "Archivo binario"
    if head.startswith(b"MZ"):
        kind = "Programa o biblioteca de Windows (ejecutable)"
    elif head.startswith(b"\x7fELF"):
        kind = "Programa de Linux"
    elif head.startswith(b"Rar!"):
        kind = "Comprimido RAR"
    elif head.startswith(b"7z\xbc\xaf"):
        kind = "Comprimido 7z"
    elif head.startswith(b"\xd0\xcf\x11\xe0"):
        kind = "Documento antiguo de Office (.doc, .xls o .ppt)"
    elif head.startswith(b"SQLite format 3"):
        kind = "Base de datos SQLite"
    strings = re.findall(rb"[\x20-\x7e\xc0-\xff]{6,}", data[:4_000_000])
    sample = "\n".join(item.decode("latin-1", "replace") for item in strings[:400])
    return {"tipo": "binario", "detalles": kind, "texto": "--- texto legible dentro ---\n" + sample if sample else ""}


def _extract(path: Path) -> dict:
    suffix = path.suffix.lower()
    if suffix == ".docx" or suffix == ".docm":
        return _docx(path)
    if suffix in {".xlsx", ".xlsm"}:
        return _xlsx(path)
    if suffix in {".pptx", ".pptm"}:
        return _pptx(path)
    if suffix in {".odt", ".ods", ".odp"}:
        return _opendoc(path)
    if suffix == ".pdf":
        return _pdf(path)
    if suffix in IMAGE_MIME:
        return _image(path, IMAGE_MIME[suffix])
    if suffix in AUDIO_MIME:
        return {"tipo": "audio", "detalles": f"Audio {suffix.lstrip('.').upper()}", "texto": "", "vista": AUDIO_MIME[suffix]}
    if suffix in VIDEO_MIME:
        return {"tipo": "video", "detalles": f"Video {suffix.lstrip('.').upper()}", "texto": "", "vista": VIDEO_MIME[suffix]}
    if suffix == ".zip":
        return _zip(path)
    data = path.read_bytes() if path.stat().st_size <= 60 * 1024 * 1024 else path.open("rb").read(8 * 1024 * 1024)
    if suffix in TABLE_EXT:
        return _table(path, data)
    if suffix == ".json":
        return _json(data)
    if suffix in MARKUP_EXT:
        return _markup(data, suffix)
    if suffix == ".rtf":
        return _rtf(data)
    if suffix in TEXT_EXT or _looks_text(data):
        text = _decode(data)
        lines = text.count("\n") + 1
        label = "Código" if suffix in TEXT_EXT and suffix not in {".txt", ".md", ".log", ".srt", ".vtt"} else "Texto"
        return {"tipo": "texto", "detalles": f"{label} {suffix.lstrip('.') or 'plano'}, {lines} líneas", "texto": text}
    if zipfile.is_zipfile(path):
        return _zip(path)
    return _binary(path, data)


def profile(path: Path) -> dict:
    """Saca el contenido del archivo una sola vez y lo deja en memoria."""
    key = _key(path)
    with _lock:
        if key in _cache:
            return _cache[key]
        waiting = _busy.get(key)
        if waiting is None:
            _busy[key] = threading.Event()
    if waiting is not None:
        waiting.wait(60)
        with _lock:
            if key in _cache:
                return _cache[key]
    try:
        found = _extract(path)
    except (zipfile.BadZipFile, KeyError, ElementTree.ParseError) as exc:
        found = {"tipo": "dañado", "detalles": f"No pude abrirlo por dentro: {exc}", "texto": ""}
    except OSError as exc:
        found = {"tipo": "error", "detalles": f"No pude leerlo: {exc}", "texto": ""}
    found["nombre"] = path.name
    found["peso"] = _size(path.stat().st_size)
    with _lock:
        _cache[key] = found
        event = _busy.pop(key, None)
    if event is not None:
        event.set()
    return found


def _see(path: Path, found: dict, pregunta: str) -> str:
    mime = str(found.get("vista") or "")
    if not mime or _vision is None:
        return ""
    if not _vision_allowed():
        return ""
    if path.stat().st_size > VISION_BYTES:
        return ""
    key = (*_key(path), pregunta.strip())
    with _lock:
        if key in _vision_cache:
            return _vision_cache[key]
    answer = _vision(path, mime, pregunta).strip()
    with _lock:
        _vision_cache[key] = answer
    return answer


def warm(path: Path) -> None:
    """Analiza en segundo plano apenas se carga el archivo."""
    try:
        found = profile(path)
        _see(path, found, "")
    except Exception as exc:  # noqa: BLE001
        print(f"analizar {path.name}: {exc}", flush=True)


def warm_later(path: Path) -> None:
    threading.Thread(target=warm, args=(path,), daemon=True).start()


def short_summary(path: Path, wait: float = 4.0) -> str:
    """Resumen corto para la llamada: tipo, tamaño y cómo empieza."""
    done = threading.Event()
    box: dict = {}

    def job() -> None:
        try:
            box["found"] = profile(path)
        finally:
            done.set()

    threading.Thread(target=job, daemon=True).start()
    if not done.wait(wait) or "found" not in box:
        return ""
    found = box["found"]
    start = " ".join(str(found.get("texto") or "").split())[:900]
    key = (*_key(path), "")
    with _lock:
        seen = _vision_cache.get(key, "")
    line = f"{found.get('detalles')}, {found.get('peso')}."
    if seen:
        line += f" Lo que muestra: {seen[:900]}"
    elif start:
        line += f" Empieza así: {start}"
    return line


def analyze(path: Path, pregunta: str, parte: int) -> dict:
    found = profile(path)
    text = str(found.get("texto") or "")
    parts = max(1, -(-len(text) // PART_CHARS))
    index = min(max(1, parte), parts)
    chunk = text[(index - 1) * PART_CHARS : index * PART_CHARS]
    head = [
        f"Archivo: {path}",
        f"Tipo: {found.get('detalles')}. Peso: {found.get('peso')}.",
    ]
    if found.get("nota"):
        head.append(str(found["nota"]))
    seen = ""
    if found.get("vista"):
        try:
            seen = _see(path, found, pregunta)
        except Exception as exc:  # noqa: BLE001
            head.append(f"No pude mirarlo con el modelo: {exc}")
        if seen:
            head.append("--- lo que contiene, mirado por el modelo ---\n" + seen)
        elif not _vision_allowed():
            head.append(
                "Este archivo hay que mirarlo, y con el modelo local no puedo ver imágenes, audio ni video. "
                "Dile a la persona que para eso cambie a Gemini en Ajustes."
            )
    if chunk:
        label = f"--- contenido (parte {index} de {parts}) ---" if parts > 1 else "--- contenido ---"
        head.append(f"{label}\n{chunk}")
        if index < parts:
            head.append(f"Hay más. Llama analizar_archivo con parte {index + 1} para seguir.")
    elif not seen and not found.get("vista"):
        head.append("No tiene texto que se pueda sacar.")
    head.append("Responde con lo que dice aquí. No inventes lo que no aparece.")
    return {"ok": True, "texto": "\n\n".join(head), "ruta": str(path), "tipo": found.get("tipo"), "partes": parts}
