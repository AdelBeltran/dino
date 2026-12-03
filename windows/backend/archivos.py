"""Lectura, escritura y búsqueda de archivos.

Hermes y OpenClaw no pasan por Word ni por la terminal para esto: leen el
archivo con líneas numeradas, escriben el contenido completo, cambian un
trozo exacto y buscan por nombre o por texto. Un .docx se arma aquí, sin
abrir Word.
"""

from __future__ import annotations

import os
import re
import time
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

FILE_TOOLS = {"leer_archivo", "escribir_archivo", "editar_archivo", "buscar_archivos", "analizar_archivo"}
READ_CHARS = 100_000
WRITE_CHARS = 400_000
SEARCH_HITS = 40
SKIP_DIRS = {
    "node_modules",
    ".git",
    ".venv",
    "__pycache__",
    "AppData",
    "dist-exe",
    ".cursor",
}

_read_stamp: dict[str, int] = {}
_desktop: Path | None = None


def desktop_dir() -> Path:
    global _desktop
    if _desktop is not None:
        return _desktop
    found = ""
    try:
        import ctypes

        buffer = ctypes.create_unicode_buffer(1024)
        if ctypes.windll.shell32.SHGetFolderPathW(None, 0x0010, None, 0, buffer) == 0:
            found = buffer.value
    except Exception:
        found = ""
    path = Path(found) if found else Path()
    if not path.is_dir():
        home = Path.home()
        for candidate in (home / "Desktop", home / "OneDrive" / "Desktop", home / "Escritorio"):
            if candidate.is_dir():
                path = candidate
                break
        else:
            path = home / "Desktop"
    _desktop = path
    return path


def resolve_user_path(raw: str, cwd: str) -> Path:
    text = (raw or "").strip().strip('"').strip("'")
    if not text:
        raise ValueError("Falta la ruta.")
    folded = text.replace("/", "\\")
    low = folded.lower()
    desktop = desktop_dir()
    for label in ("escritorio", "desktop"):
        if low == label or low.startswith(label + "\\"):
            rest = folded[len(label) :].lstrip("\\")
            return (desktop / rest).resolve()
    path = Path(os.path.expandvars(text)).expanduser()
    if not path.is_absolute():
        path = Path(cwd or str(Path.home())) / path
    return path.resolve()


def _app_root() -> Path:
    return Path(__file__).resolve().parents[1]


def _guard(path: Path, write: bool) -> str:
    resolved = path.resolve()
    if resolved.name.lower() in {"claves.json", "integridad.json"} and "user" in {part.lower() for part in resolved.parts}:
        return "Ese archivo guarda datos internos del programa y no se toca."
    if not write:
        return ""
    win = Path(os.environ.get("SystemRoot", r"C:\Windows")).resolve()
    for root in (win, Path(r"C:\Program Files"), Path(r"C:\Program Files (x86)")):
        try:
            resolved.relative_to(root)
            return "No escribo dentro de las carpetas del sistema."
        except ValueError:
            continue
    app = _app_root()
    for folder in ("backend", "frontend", ".venv", "deploy", "dist-exe"):
        base = (app / folder).resolve()
        try:
            resolved.relative_to(base)
            return "Esa carpeta es del programa. Guarda el archivo en el Escritorio o en Documentos."
        except ValueError:
            continue
    return ""


def _stamp(path: Path) -> None:
    try:
        _read_stamp[str(path.resolve())] = path.stat().st_mtime_ns
    except OSError:
        _read_stamp.pop(str(path.resolve()), None)


def _seen(path: Path) -> bool:
    try:
        return _read_stamp.get(str(path.resolve())) == path.stat().st_mtime_ns
    except OSError:
        return False


def _fail(text: str) -> dict:
    return {"ok": False, "error": text, "texto": text}


def _ok(text: str, **extra: object) -> dict:
    payload = {"ok": True, "texto": text}
    payload.update(extra)
    return payload


def read_docx(path: Path) -> str:
    with zipfile.ZipFile(path) as packed:
        xml = packed.read("word/document.xml").decode("utf-8", "replace")
    xml = xml.replace("</w:p>", "\n").replace("<w:tab/>", "\t").replace("<w:br/>", "\n").replace("<w:br />", "\n")
    text = re.sub(r"<[^>]+>", "", xml)
    for source, target in (("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", '"'), ("&apos;", "'")):
        text = text.replace(source, target)
    return re.sub(r"\n{3,}", "\n\n", text).strip()


def write_docx(path: Path, text: str) -> None:
    paragraphs = re.split(r"\n\s*\n", text.strip()) or [text]
    body: list[str] = []
    for paragraph in paragraphs:
        pieces: list[str] = []
        for index, line in enumerate(paragraph.split("\n")):
            if index:
                pieces.append("<w:br/>")
            pieces.append(f'<w:t xml:space="preserve">{escape(line)}</w:t>')
        body.append(f"<w:p><w:r>{''.join(pieces)}</w:r></w:p>")
    document = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
        f"<w:body>{''.join(body)}<w:sectPr/></w:body></w:document>"
    )
    types = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/word/document.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
        "</Types>"
    )
    rels = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" '
        'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
        'Target="word/document.xml"/>'
        "</Relationships>"
    )
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as packed:
        packed.writestr("[Content_Types].xml", types)
        packed.writestr("_rels/.rels", rels)
        packed.writestr("word/document.xml", document.encode("utf-8"))


def _read_text(path: Path) -> str:
    suffix = path.suffix.lower()
    if suffix == ".docx":
        return read_docx(path)
    if suffix in {".doc", ".pdf", ".xlsx", ".xls", ".pptx", ".odt", ".ods", ".odp", ".zip"}:
        raise ValueError(f"{suffix} no se lee como texto. Usa analizar_archivo con esta misma ruta.")
    if suffix in {".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".mp3", ".wav", ".m4a", ".mp4", ".mov"}:
        raise ValueError("Es una imagen, un audio o un video. Usa analizar_archivo con esta misma ruta.")
    data = path.read_bytes()
    if b"\x00" in data[:4096]:
        raise ValueError("Es un archivo binario. Usa analizar_archivo con esta misma ruta.")
    return data.decode("utf-8", "replace")


def _numbered(text: str, start: int, limit: int) -> tuple[str, bool]:
    lines = text.splitlines()
    begin = max(1, start)
    chunk = lines[begin - 1 : begin - 1 + max(1, limit)]
    more = begin - 1 + len(chunk) < len(lines)
    shown = "\n".join(f"{begin + index}|{line}" for index, line in enumerate(chunk))
    if len(shown) > READ_CHARS:
        shown = shown[:READ_CHARS]
        more = True
    return shown, more


def _strip_line_numbers(content: str) -> str:
    lines = content.splitlines()
    if lines and all(not line.strip() or re.match(r"^\s*\d+\|", line) for line in lines):
        return "\n".join(re.sub(r"^\s*\d+\|", "", line) for line in lines)
    return content


def _write_text(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.suffix.lower() == ".docx":
        write_docx(path, content)
        return
    path.write_text(content, encoding="utf-8", newline="\n")


def leer(ruta: str, cwd: str, inicio: int, limite: int) -> dict:
    path = resolve_user_path(ruta, cwd)
    blocked = _guard(path, False)
    if blocked:
        return _fail(blocked)
    if path.is_dir():
        names = []
        for item in sorted(path.iterdir(), key=lambda entry: (not entry.is_dir(), entry.name.lower()))[:200]:
            kind = "carpeta" if item.is_dir() else "archivo"
            names.append(f"{kind}\t{item.name}")
        return _ok("\n".join(names) or "(vacía)", ruta=str(path))
    if not path.is_file():
        return _fail(f"No existe: {path}")
    text = _read_text(path)
    _stamp(path)
    shown, more = _numbered(text, inicio, limite)
    note = f"Archivo: {path}\nLas líneas van numeradas. Esos números no son del archivo.\n"
    if more:
        note += "Hay más. Vuelve a leer con un inicio más alto.\n"
    return _ok(note + shown, ruta=str(path))


def escribir(ruta: str, contenido: str, cwd: str) -> dict:
    content = _strip_line_numbers(contenido or "")
    if not content.strip():
        return _fail("El contenido llegó vacío. No borro el archivo.")
    if len(content) > WRITE_CHARS:
        return _fail("El texto es demasiado largo para guardarlo de una vez.")
    path = resolve_user_path(ruta, cwd)
    blocked = _guard(path, True)
    if blocked:
        return _fail(blocked)
    if path.suffix.lower() == ".doc":
        return _fail("Usa una ruta .docx. No abras Word.")
    existed = path.exists()
    if existed and not _seen(path):
        return _fail("Ese archivo ya existe. Léelo con leer_archivo y después escribe el contenido completo, o cambia solo un trozo con editar_archivo.")
    _write_text(path, content)
    _stamp(path)
    verb = "Reemplacé" if existed else "Creé"
    return _ok(f"{verb} {path}. Ya quedó guardado. No lo vuelvas a guardar.", ruta=str(path))


def editar(ruta: str, buscar: str, reemplazar: str, cwd: str) -> dict:
    old = buscar or ""
    if not old:
        return _fail("Falta el texto que hay que buscar.")
    path = resolve_user_path(ruta, cwd)
    blocked = _guard(path, True)
    if blocked:
        return _fail(blocked)
    if not path.is_file():
        return _fail(f"No existe: {path}")
    text = _read_text(path)
    count = text.count(old)
    if count == 0:
        return _fail("No encontré ese texto exacto. Lee el archivo y copia el trozo tal cual, sin los números de línea.")
    if count > 1:
        return _fail(f"Ese texto aparece {count} veces. Incluye más contexto para que sea único.")
    _write_text(path, text.replace(old, reemplazar or "", 1))
    _stamp(path)
    return _ok(f"Cambié el trozo en {path}.", ruta=str(path))


def buscar(consulta: str, ruta: str, modo: str, cwd: str) -> dict:
    query = (consulta or "").strip()
    mode = (modo or "nombre").strip().lower()
    if mode not in {"nombre", "contenido", "carpeta"}:
        mode = "nombre"
    root = resolve_user_path(ruta, cwd) if (ruta or "").strip() else Path.home()
    blocked = _guard(root, False)
    if blocked:
        return _fail(blocked)
    if mode == "carpeta":
        if not root.is_dir():
            return _fail(f"No es una carpeta: {root}")
        return leer(str(root), cwd, 1, 200)
    if not query:
        return _fail("Falta qué buscar.")
    if not root.exists():
        return _fail(f"No existe: {root}")
    needle = query.lower()
    hits: list[str] = []
    deadline = time.monotonic() + 6
    seen = 0
    bases = [root] if root.is_dir() else [root.parent]
    for base in bases:
        if root.is_file() and mode == "contenido":
            files = [root]
            dirs = []
        else:
            files = []
            dirs = [base]
        while dirs and time.monotonic() < deadline and len(hits) < SEARCH_HITS and seen < 5000:
            current = dirs.pop(0)
            try:
                entries = list(current.iterdir())
            except OSError:
                continue
            for entry in entries:
                seen += 1
                if entry.is_dir():
                    if entry.name not in SKIP_DIRS and not entry.name.startswith("."):
                        dirs.append(entry)
                    continue
                if mode == "nombre" and needle in entry.name.lower():
                    hits.append(str(entry))
                elif mode == "contenido" and entry.suffix.lower() in {".txt", ".md", ".json", ".csv", ".py", ".docx", ".log"}:
                    try:
                        if entry.stat().st_size > 1_000_000:
                            continue
                        text = _read_text(entry)
                    except (OSError, ValueError, zipfile.BadZipFile):
                        continue
                    for number, line in enumerate(text.splitlines(), start=1):
                        if needle in line.lower():
                            hits.append(f"{entry}:{number}: {line.strip()[:180]}")
                            break
                if len(hits) >= SEARCH_HITS:
                    break
    if not hits:
        return _ok(f"No encontré {query!r} en {root}.", ruta=str(root))
    return _ok("\n".join(hits), ruta=str(root))


def run(name: str, args: dict, cwd: str) -> dict:
    try:
        if name == "leer_archivo":
            return leer(
                str(args.get("ruta") or ""),
                cwd,
                int(args.get("inicio") or 1),
                int(args.get("limite") or 200),
            )
        if name == "escribir_archivo":
            return escribir(str(args.get("ruta") or ""), str(args.get("contenido") or ""), cwd)
        if name == "editar_archivo":
            return editar(
                str(args.get("ruta") or ""),
                str(args.get("buscar") or ""),
                str(args.get("reemplazar") or ""),
                cwd,
            )
        if name == "buscar_archivos":
            return buscar(
                str(args.get("consulta") or ""),
                str(args.get("ruta") or ""),
                str(args.get("modo") or "nombre"),
                cwd,
            )
        if name == "analizar_archivo":
            from backend import analizar

            path = resolve_user_path(str(args.get("ruta") or ""), cwd)
            blocked = _guard(path, False)
            if blocked:
                return _fail(blocked)
            if path.is_dir():
                return leer(str(path), cwd, 1, 200)
            if not path.is_file():
                return _fail(f"No existe: {path}")
            try:
                return analizar.analyze(path, str(args.get("pregunta") or ""), int(args.get("parte") or 1))
            except Exception as exc:  # noqa: BLE001
                return _fail(f"No pude analizar {path.name}: {exc}")
    except ValueError as exc:
        return _fail(str(exc))
    except (OSError, zipfile.BadZipFile) as exc:
        return _fail(f"No pude usar ese archivo: {exc}")
    return _fail("No conozco esa operación de archivos.")
