//! Análisis de cualquier archivo (`backend/analizar.py`).
//!
//! Lo que se puede leer aquí mismo (texto, código, Word, Excel, PowerPoint, PDF con texto,
//! OpenDocument, zip) se saca sin internet. Imágenes, audio, video y PDF escaneados necesitan
//! un modelo que vea (`vision::file_vision`), y solo si el proveedor lo permite.
//! Cada archivo se analiza una vez; el resultado queda en memoria.

use super::shell::decode_cp1252;
use super::vision;
use anyhow::{anyhow, Result};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const PART_CHARS: usize = 60_000;
pub const TABLE_ROWS: usize = 400;
pub const VISION_BYTES: u64 = 45 * 1024 * 1024;

const TEXT_EXT: &[&str] = &[
    ".txt", ".md", ".markdown", ".log", ".ini", ".cfg", ".conf", ".toml", ".yaml", ".yml", ".env", ".py", ".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs",
    ".java", ".kt", ".c", ".h", ".cpp", ".hpp", ".cs", ".go", ".rs", ".rb", ".php", ".swift", ".dart", ".lua", ".r", ".sql", ".sh", ".bat", ".cmd",
    ".ps1", ".psm1", ".vb", ".vbs", ".css", ".scss", ".less", ".vue", ".svelte", ".srt", ".vtt", ".tex", ".gradle", ".properties", ".reg",
    ".gitignore", ".dockerfile", ".m3u",
];
const MARKUP_EXT: &[&str] = &[".html", ".htm", ".xml", ".svg", ".xhtml"];
const TABLE_EXT: &[&str] = &[".csv", ".tsv"];
const IMAGE_MIME: &[(&str, &str)] = &[
    (".png", "image/png"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".webp", "image/webp"),
    (".gif", "image/gif"),
    (".bmp", "image/bmp"),
    (".heic", "image/heic"),
    (".heif", "image/heif"),
    (".tif", "image/tiff"),
    (".tiff", "image/tiff"),
    (".ico", "image/x-icon"),
];
const AUDIO_MIME: &[(&str, &str)] = &[
    (".mp3", "audio/mpeg"),
    (".wav", "audio/wav"),
    (".ogg", "audio/ogg"),
    (".oga", "audio/ogg"),
    (".opus", "audio/ogg"),
    (".m4a", "audio/mp4"),
    (".aac", "audio/aac"),
    (".flac", "audio/flac"),
    (".wma", "audio/x-ms-wma"),
];
const VIDEO_MIME: &[(&str, &str)] = &[
    (".mp4", "video/mp4"),
    (".mov", "video/quicktime"),
    (".avi", "video/x-msvideo"),
    (".mkv", "video/x-matroska"),
    (".webm", "video/webm"),
    (".wmv", "video/x-ms-wmv"),
    (".mpeg", "video/mpeg"),
    (".mpg", "video/mpeg"),
    (".3gp", "video/3gpp"),
];

fn lookup(table: &[(&str, &'static str)], suffix: &str) -> Option<&'static str> {
    table.iter().find(|(s, _)| *s == suffix).map(|(_, m)| *m)
}

type Key = (String, u128, u64);
type Cell = Arc<tokio::sync::OnceCell<Value>>;
static CACHE: Lazy<Mutex<HashMap<Key, Cell>>> = Lazy::new(|| Mutex::new(HashMap::new()));
static VISION_CACHE: Lazy<Mutex<HashMap<(Key, String), String>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn key(path: &Path) -> std::io::Result<Key> {
    let meta = std::fs::metadata(path)?;
    let mtime = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Ok((abs.to_string_lossy().into_owned(), mtime, meta.len()))
}

pub fn size_text(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["bytes", "KB", "MB", "GB"] {
        if value < 1024.0 || unit == "GB" {
            return if unit == "bytes" { format!("{} {unit}", value as u64) } else { format!("{value:.1} {unit}") };
        }
        value /= 1024.0;
    }
    format!("{n} bytes")
}

fn utf16(data: &[u8], big_endian: bool) -> Option<String> {
    if data.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|c| if big_endian { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
        .collect();
    String::from_utf16(&units).ok()
}

/// utf-8 (con o sin BOM), utf-16 con BOM, o cp1252 si nada encaja.
pub fn decode(data: &[u8]) -> String {
    if data.starts_with(&[0xFF, 0xFE]) {
        if let Some(s) = utf16(&data[2..], false) {
            return s;
        }
    } else if data.starts_with(&[0xFE, 0xFF]) {
        if let Some(s) = utf16(&data[2..], true) {
            return s;
        }
    }
    let body = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    match std::str::from_utf8(body) {
        Ok(s) => s.to_string(),
        Err(_) => decode_cp1252(data),
    }
}

fn looks_text(data: &[u8]) -> bool {
    let head = &data[..data.len().min(8192)];
    if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    if head.is_empty() {
        return true;
    }
    let weird = head.iter().filter(|&&b| b < 9 || (13 < b && b < 32)).count();
    (weird as f64) / (head.len() as f64) < 0.02
}

fn unescape(text: &str) -> String {
    static NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"&#(x[0-9A-Fa-f]+|\d+);").unwrap());
    let t = NUM.replace_all(text, |c: &regex::Captures| {
        let raw = &c[1];
        let code = if let Some(h) = raw.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { raw.parse().ok() };
        code.and_then(char::from_u32).map(String::from).unwrap_or_default()
    });
    t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Texto plano de un XML de Office/OpenDocument.
fn xml_text(raw: &[u8], para_tags: &[&str], cell_tag: &str, row_tag: &str) -> String {
    static TAB: Lazy<Regex> = Lazy::new(|| Regex::new(r"<w:tab\s*/>|<a:tab\s*/>|<text:tab\s*/>").unwrap());
    static BR: Lazy<Regex> = Lazy::new(|| Regex::new(r"<w:br\s*/>|<a:br\s*/>|<text:line-break\s*/>").unwrap());
    static TAGS: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
    static TRAIL: Lazy<Regex> = Lazy::new(|| Regex::new(r"[ \t]+$").unwrap());
    static GAPS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());
    let mut xml = String::from_utf8_lossy(raw).into_owned();
    if !cell_tag.is_empty() {
        xml = xml.replace(&format!("</{cell_tag}>"), &format!("</{cell_tag}>\t"));
    }
    if !row_tag.is_empty() {
        xml = xml.replace(&format!("</{row_tag}>"), &format!("</{row_tag}>\n"));
    }
    for tag in para_tags {
        xml = xml.replace(&format!("</{tag}>"), &format!("</{tag}>\n"));
    }
    let xml = TAB.replace_all(&xml, "\t");
    let xml = BR.replace_all(&xml, "\n");
    let text = unescape(&TAGS.replace_all(&xml, ""));
    let lines: Vec<String> = text.split('\n').map(|l| TRAIL.replace(l, "").into_owned()).collect();
    GAPS.replace_all(&lines.join("\n"), "\n\n").trim().to_string()
}

fn out(tipo: &str, detalles: String, texto: String) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("tipo".into(), json!(tipo));
    m.insert("detalles".into(), json!(detalles));
    m.insert("texto".into(), json!(texto));
    m
}

type Zip = zip::ZipArchive<std::fs::File>;

fn open_zip(path: &Path) -> Result<Zip> {
    Ok(zip::ZipArchive::new(std::fs::File::open(path)?)?)
}

fn zip_read(zip: &mut Zip, name: &str) -> Result<Vec<u8>> {
    let mut entry = zip.by_name(name).map_err(|_| anyhow!("falta {name}"))?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf)?;
    Ok(buf)
}

fn zip_names(zip: &Zip) -> Vec<String> {
    zip.file_names().map(String::from).collect()
}

fn docx(path: &Path) -> Result<Map<String, Value>> {
    static HF: Lazy<Regex> = Lazy::new(|| Regex::new(r"^word/(header|footer)\d*\.xml$").unwrap());
    let mut zip = open_zip(path)?;
    let mut names = zip_names(&zip);
    names.sort();
    let body = xml_text(&zip_read(&mut zip, "word/document.xml")?, &["w:p"], "w:tc", "w:tr");
    let mut extras = Vec::new();
    for name in &names {
        if HF.is_match(name) {
            let part = xml_text(&zip_read(&mut zip, name)?, &["w:p"], "", "");
            if !part.is_empty() {
                extras.push(part);
            }
        }
    }
    let images = names.iter().filter(|n| n.starts_with("word/media/")).count();
    let words = body.split_whitespace().count();
    let mut details = format!("Documento de Word, {words} palabras");
    if images > 0 {
        details.push_str(&format!(", {images} imágenes dentro"));
    }
    let text = if extras.is_empty() { body } else { format!("{body}\n\n--- encabezados y pies ---\n{}", extras.join("\n")) };
    Ok(out("word", details, text))
}

fn col_index(r: &str) -> usize {
    let mut value = 0usize;
    for ch in r.chars().take_while(|c| c.is_ascii_uppercase()) {
        value = value * 26 + (ch as usize - 64);
    }
    value.saturating_sub(1)
}

fn attrs(raw: &str) -> HashMap<String, String> {
    static ATTR: Lazy<Regex> = Lazy::new(|| Regex::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    ATTR.captures_iter(raw)
        .map(|c| (c[1].to_string(), unescape(c.get(2).or_else(|| c.get(3)).map(|m| m.as_str()).unwrap_or(""))))
        .collect()
}

/// Elementos `<tag ...>inner</tag>` o `<tag .../>` (con o sin prefijo de espacio de nombres).
fn elements<'a>(xml: &'a str, tag: &str) -> Vec<(HashMap<String, String>, Option<&'a str>)> {
    static RX: Lazy<Mutex<HashMap<String, (Regex, Regex)>>> = Lazy::new(|| Mutex::new(HashMap::new()));
    let (open, close) = RX
        .lock()
        .entry(tag.to_string())
        .or_insert_with(|| {
            (
                Regex::new(&format!(r"<(?:\w+:)?{tag}(\s[^>]*)?>")).unwrap(),
                Regex::new(&format!(r"</(?:\w+:)?{tag}\s*>")).unwrap(),
            )
        })
        .clone();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(m) = open.find_at(xml, pos) {
        let caps = open.captures(&xml[m.start()..m.end()]).unwrap();
        let raw_attrs = caps.get(1).map(|a| a.as_str()).unwrap_or("");
        if raw_attrs.ends_with('/') {
            out.push((attrs(raw_attrs.trim_end_matches('/')), None));
            pos = m.end();
            continue;
        }
        match close.find_at(xml, m.end()) {
            Some(c) => {
                out.push((attrs(raw_attrs), Some(&xml[m.end()..c.start()])));
                pos = c.end();
            }
            None => {
                out.push((attrs(raw_attrs), Some(&xml[m.end()..])));
                break;
            }
        }
    }
    out
}

fn all_t(xml: &str) -> String {
    elements(xml, "t").into_iter().filter_map(|(_, inner)| inner).map(unescape).collect()
}

fn xlsx(path: &Path) -> Result<Map<String, Value>> {
    static SHEET_FILE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^xl/worksheets/sheet\d+\.xml$").unwrap());
    let mut zip = open_zip(path)?;
    let names = zip_names(&zip);
    let has = |n: &str| names.iter().any(|x| x == n);
    let mut shared = Vec::new();
    if has("xl/sharedStrings.xml") {
        let xml = String::from_utf8_lossy(&zip_read(&mut zip, "xl/sharedStrings.xml")?).into_owned();
        for (_, inner) in elements(&xml, "si") {
            shared.push(inner.map(all_t).unwrap_or_default());
        }
    }
    let mut rels: HashMap<String, String> = HashMap::new();
    if has("xl/_rels/workbook.xml.rels") {
        let xml = String::from_utf8_lossy(&zip_read(&mut zip, "xl/_rels/workbook.xml.rels")?).into_owned();
        for (a, _) in elements(&xml, "Relationship") {
            let target = a.get("Target").cloned().unwrap_or_default();
            let full = if let Some(t) = target.strip_prefix('/') { t.to_string() } else { format!("xl/{target}") };
            rels.insert(a.get("Id").cloned().unwrap_or_default(), full);
        }
    }
    let mut sheets: Vec<(String, String)> = Vec::new();
    if has("xl/workbook.xml") {
        let xml = String::from_utf8_lossy(&zip_read(&mut zip, "xl/workbook.xml")?).into_owned();
        for (a, _) in elements(&xml, "sheet") {
            let rid = a.iter().find(|(k, _)| k.ends_with(":id")).map(|(_, v)| v.clone()).unwrap_or_default();
            let target = rels.get(&rid).cloned().unwrap_or_default();
            if has(&target) {
                sheets.push((a.get("name").cloned().unwrap_or_else(|| target.clone()), target));
            }
        }
    }
    if sheets.is_empty() {
        let mut found: Vec<&String> = names.iter().filter(|n| SHEET_FILE.is_match(n)).collect();
        found.sort();
        sheets = found.into_iter().map(|n| (n.rsplit('/').next().unwrap_or(n).to_string(), n.clone())).collect();
    }
    let mut blocks = Vec::new();
    let mut summary = Vec::new();
    for (title, target) in &sheets {
        let xml = String::from_utf8_lossy(&zip_read(&mut zip, target)?).into_owned();
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut total = 0usize;
        for (_, inner) in elements(&xml, "row") {
            total += 1;
            if rows.len() >= TABLE_ROWS {
                continue;
            }
            let Some(inner) = inner else { continue };
            let mut cells: HashMap<usize, String> = HashMap::new();
            for (a, cinner) in elements(inner, "c") {
                let kind = a.get("t").cloned().unwrap_or_default();
                let cinner = cinner.unwrap_or("");
                let mut value = elements(cinner, "v").into_iter().find_map(|(_, v)| v).map(unescape).unwrap_or_default();
                if kind == "s" && !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) {
                    if let Some(s) = value.parse::<usize>().ok().and_then(|i| shared.get(i)) {
                        value = s.clone();
                    }
                } else if kind == "inlineStr" {
                    value = all_t(cinner);
                } else if kind == "b" {
                    value = if value == "1" { "VERDADERO".into() } else { "FALSO".into() };
                }
                if let Some(f) = elements(cinner, "f").into_iter().find_map(|(_, v)| v).map(unescape).filter(|f| !f.is_empty()) {
                    value = if value.is_empty() { format!("={f}") } else { format!("{value} (={f})") };
                }
                cells.insert(col_index(a.get("r").map(String::as_str).unwrap_or("")), value.replace(['\t', '\n'], " "));
            }
            if let Some(width) = cells.keys().max().map(|m| m + 1) {
                rows.push((0..width).map(|i| cells.get(&i).cloned().unwrap_or_default()).collect());
            }
        }
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        summary.push(format!("{title}: {total} filas, {columns} columnas"));
        let mut body = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
        if total > TABLE_ROWS {
            body.push_str(&format!("\n... y {} filas más", total - TABLE_ROWS));
        }
        blocks.push(format!("--- hoja: {title} ---\n{body}"));
    }
    Ok(out("excel", format!("Libro de Excel con {} hojas. {}", sheets.len(), summary.join("; ")), blocks.join("\n\n")))
}

fn pptx(path: &Path) -> Result<Map<String, Value>> {
    static SLIDE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^ppt/slides/slide(\d+)\.xml$").unwrap());
    let mut zip = open_zip(path)?;
    let names = zip_names(&zip);
    let mut slides: Vec<(u64, String)> = names
        .iter()
        .filter_map(|n| SLIDE.captures(n).map(|c| (c[1].parse().unwrap_or(0), n.clone())))
        .collect();
    slides.sort();
    let mut blocks = Vec::new();
    for (index, (_, name)) in slides.iter().enumerate() {
        let index = index + 1;
        let text = xml_text(&zip_read(&mut zip, name)?, &["a:p"], "", "");
        let note_name = format!("ppt/notesSlides/notesSlide{index}.xml");
        let notes = if names.contains(&note_name) { xml_text(&zip_read(&mut zip, &note_name)?, &["a:p"], "", "") } else { String::new() };
        let mut block = format!("--- diapositiva {index} ---\n{text}");
        if !notes.is_empty() {
            block.push_str(&format!("\n(notas: {notes})"));
        }
        blocks.push(block);
    }
    let images = names.iter().filter(|n| n.starts_with("ppt/media/")).count();
    let mut details = format!("Presentación de PowerPoint con {} diapositivas", slides.len());
    if images > 0 {
        details.push_str(&format!(" y {images} imágenes"));
    }
    Ok(out("powerpoint", details, blocks.join("\n\n")))
}

fn opendoc(path: &Path, suffix: &str) -> Result<Map<String, Value>> {
    let mut zip = open_zip(path)?;
    let text = xml_text(&zip_read(&mut zip, "content.xml")?, &["text:p", "text:h"], "table:table-cell", "table:table-row");
    let kind = match suffix {
        ".odt" => "documento de texto",
        ".ods" => "hoja de cálculo",
        ".odp" => "presentación",
        _ => "documento",
    };
    Ok(out("opendocument", format!("OpenDocument, {kind}"), text))
}

fn pdf_string(obj: &pdf_extract::Object) -> String {
    match obj {
        pdf_extract::Object::String(bytes, _) => {
            if bytes.starts_with(&[0xFE, 0xFF]) {
                utf16(&bytes[2..], true).unwrap_or_default()
            } else {
                bytes.iter().map(|&b| b as char).collect()
            }
        }
        _ => String::new(),
    }
}

fn pdf_title(doc: &pdf_extract::Document) -> String {
    let info = match doc.trailer.get(b"Info") {
        Ok(pdf_extract::Object::Reference(id)) => doc.get_object(*id).ok().and_then(|o| o.as_dict().ok()),
        Ok(pdf_extract::Object::Dictionary(d)) => Some(d),
        _ => None,
    };
    info.and_then(|d| d.get(b"Title").ok()).map(pdf_string).unwrap_or_default().trim().to_string()
}

fn pdf(path: &Path) -> Result<Map<String, Value>> {
    let mut doc = pdf_extract::Document::load(path).map_err(|e| anyhow!("{e}"))?;
    if doc.is_encrypted() && doc.decrypt("").is_err() {
        return Ok(out("pdf", "PDF protegido con contraseña".into(), String::new()));
    }
    let pages = doc.get_pages().len();
    let mut blocks = Vec::new();
    let mut chars = 0usize;
    for index in 1..=pages {
        let mut text = String::new();
        {
            let mut output = pdf_extract::PlainTextOutput::new(&mut text);
            if pdf_extract::output_doc_page(&doc, &mut output, index as u32).is_err() {
                text.clear();
            }
        }
        let text = text.trim().to_string();
        chars += text.chars().count();
        blocks.push(format!("--- página {index} ---\n{text}"));
        if chars > PART_CHARS * 6 {
            blocks.push(format!("... y {} páginas más", pages - index));
            break;
        }
    }
    let title = pdf_title(&doc);
    let details = format!("PDF de {pages} páginas") + &if title.is_empty() { String::new() } else { format!(", título: {title}") };
    let mut result = out("pdf", details, blocks.join("\n\n"));
    if chars < 40usize.max(pages * 25) {
        result.insert("vista".into(), json!("application/pdf"));
        result.insert("nota".into(), json!("El PDF casi no tiene texto seleccionable: parece escaneado o hecho de imágenes."));
    }
    Ok(result)
}

/// Lee un CSV respetando comillas.
fn parse_csv(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        any = true;
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            c if c == delim => row.push(std::mem::take(&mut field)),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                any = false;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                any = false;
            }
            c => field.push(c),
        }
    }
    if any || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn sniff_delimiter(sample: &str, default: char) -> char {
    let lines: Vec<&str> = sample.lines().filter(|l| !l.trim().is_empty()).take(20).collect();
    if lines.is_empty() {
        return default;
    }
    let mut best = (default, 0usize, false);
    for d in [',', ';', '\t', '|'] {
        let counts: Vec<usize> = lines.iter().map(|l| l.matches(d).count()).collect();
        let first = counts[0];
        if first == 0 {
            continue;
        }
        let consistent = counts.iter().filter(|&&c| c == first).count();
        let better = consistent > best.1 || (consistent == best.1 && !best.2);
        if better {
            best = (d, consistent, true);
        }
    }
    best.0
}

fn is_number(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.replace(',', ".").parse::<f64>().is_ok()
}

/// Como `csv.Sniffer().has_header`: cada columna vota si la primera fila parece encabezado.
fn has_header(rows: &[Vec<String>]) -> bool {
    if rows.len() < 2 {
        return false;
    }
    let header = &rows[0];
    let sample: Vec<&Vec<String>> = rows[1..].iter().take(20).filter(|r| r.len() == header.len()).collect();
    if sample.is_empty() {
        return false;
    }
    let mut votes = 0i32;
    for (i, head) in header.iter().enumerate() {
        let col: Vec<&String> = sample.iter().map(|r| &r[i]).collect();
        if col.iter().all(|v| is_number(v)) {
            votes += if is_number(head) { -1 } else { 1 };
        } else {
            let len = col[0].chars().count();
            if col.iter().all(|v| v.chars().count() == len) {
                votes += if head.chars().count() != len { 1 } else { -1 };
            }
        }
    }
    votes > 0
}

fn table(path: &Path, data: &[u8], suffix: &str) -> Map<String, Value> {
    let text = decode(data);
    let sample: String = text.chars().take(20000).collect();
    let default = if suffix == ".tsv" { '\t' } else { ',' };
    let delim = sniff_delimiter(&sample, default);
    let all = parse_csv(&text, delim);
    let total = all.len();
    let rows: Vec<Vec<String>> = all.into_iter().take(TABLE_ROWS).collect();
    let header_flag = has_header(&rows);
    let mut body = rows.iter().map(|r| r.iter().map(|c| c.replace('\t', " ")).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n");
    if total > TABLE_ROWS {
        body.push_str(&format!("\n... y {} filas más", total - TABLE_ROWS));
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let details = if header_flag {
        let header: Vec<&str> = rows.first().map(|r| r.iter().take(30).map(String::as_str).collect()).unwrap_or_default();
        format!("Tabla CSV con {} filas de datos y {columns} columnas: {}", total.saturating_sub(1), header.join(", "))
    } else {
        format!("Tabla CSV sin encabezado, {total} filas y {columns} columnas")
    };
    let _ = path;
    out("tabla", details, body)
}

fn json_file(data: &[u8]) -> Map<String, Value> {
    let text = decode(data);
    let parsed: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return out("json", format!("JSON con un error en la línea {}", e.line()), text),
    };
    let details = match &parsed {
        Value::Object(m) => format!("JSON, objeto con {} claves: {}", m.len(), m.keys().take(30).cloned().collect::<Vec<_>>().join(", ")),
        Value::Array(a) => format!("JSON, lista con {} elementos", a.len()),
        _ => "JSON con un valor suelto".into(),
    };
    let pretty = if text.len() < 2_000_000 { serde_json::to_string_pretty(&parsed).unwrap_or(text) } else { text };
    out("json", details, pretty)
}

fn markup(data: &[u8], suffix: &str) -> Map<String, Value> {
    static TITLE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").unwrap());
    static SCRIPT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<script[^>]*>.*?</script>").unwrap());
    static STYLE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?is)<style[^>]*>.*?</style>").unwrap());
    static BREAKS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)<br\s*/?>|</(p|div|h\d|li|tr)>").unwrap());
    static TAGS: Lazy<Regex> = Lazy::new(|| Regex::new(r"<[^>]+>").unwrap());
    static SPACES: Lazy<Regex> = Lazy::new(|| Regex::new(r"[ \t]+").unwrap());
    static GAPS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n\s*\n+").unwrap());
    let raw = decode(data);
    if [".html", ".htm", ".xhtml"].contains(&suffix) {
        let title = TITLE.captures(&raw).map(|c| c[1].trim().to_string());
        let body = SCRIPT.replace_all(&raw, " ");
        let body = STYLE.replace_all(&body, " ");
        let body = BREAKS.replace_all(&body, "\n");
        let text = TAGS.replace_all(&body, " ");
        let text = SPACES.replace_all(&text, " ");
        let text = GAPS.replace_all(&text, "\n\n").trim().to_string();
        let details = "Página web".to_string() + &title.map(|t| format!(", título: {t}")).unwrap_or_default();
        return out("html", details, format!("{text}\n\n--- código ---\n{raw}"));
    }
    out("xml", "Archivo XML/SVG".into(), raw)
}

fn rtf(data: &[u8]) -> Map<String, Value> {
    static HEX: Lazy<Regex> = Lazy::new(|| Regex::new(r"\\'([0-9a-fA-F]{2})").unwrap());
    static PAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\\pard?\b").unwrap());
    static CTRL: Lazy<Regex> = Lazy::new(|| Regex::new(r"\{\\\*[^{}]*\}|\\[a-zA-Z]+-?\d* ?|[{}]").unwrap());
    static GAPS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());
    let raw: String = data.iter().map(|&b| b as char).collect();
    let text = HEX.replace_all(&raw, |c: &regex::Captures| decode_cp1252(&[u8::from_str_radix(&c[1], 16).unwrap_or(b'?')]));
    let text = PAR.replace_all(&text, "\n");
    let text = CTRL.replace_all(&text, "");
    out("rtf", "Documento RTF".into(), GAPS.replace_all(&text, "\n\n").trim().to_string())
}

fn zip_listing(path: &Path) -> Result<Map<String, Value>> {
    let mut zip = open_zip(path)?;
    let mut lines = Vec::new();
    let mut total = 0u64;
    let count = zip.len();
    for i in 0..count {
        let entry = zip.by_index_raw(i)?;
        total += entry.size();
        if i < 300 {
            lines.push(format!("{}\t{}", entry.name(), size_text(entry.size())));
        }
    }
    if count > 300 {
        lines.push(format!("... y {} más", count - 300));
    }
    Ok(out("zip", format!("Comprimido con {count} elementos, {} sin comprimir", size_text(total)), lines.join("\n")))
}

fn image_info(path: &Path, mime: &str, suffix: &str) -> Map<String, Value> {
    let mut details = "Imagen".to_string();
    if let Ok(reader) = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()) {
        let format = reader.format();
        if let Ok((w, h)) = reader.into_dimensions() {
            let name = match format {
                Some(image::ImageFormat::Png) => "PNG".to_string(),
                Some(image::ImageFormat::Jpeg) => "JPEG".to_string(),
                _ => suffix.trim_start_matches('.').to_uppercase(),
            };
            details = format!("Imagen {name} de {w} x {h} píxeles");
        }
    }
    let mut m = out("imagen", details, String::new());
    m.insert("vista".into(), json!(mime));
    m
}

fn binary(data: &[u8]) -> Map<String, Value> {
    static STRINGS: Lazy<regex::bytes::Regex> = Lazy::new(|| regex::bytes::Regex::new(r"(?-u)[\x20-\x7e\xc0-\xff]{6,}").unwrap());
    let head = &data[..data.len().min(16)];
    let kind = if head.starts_with(b"MZ") {
        "Programa o biblioteca de Windows (ejecutable)"
    } else if head.starts_with(b"\x7fELF") {
        "Programa de Linux"
    } else if head.starts_with(b"Rar!") {
        "Comprimido RAR"
    } else if head.starts_with(b"7z\xbc\xaf") {
        "Comprimido 7z"
    } else if head.starts_with(b"\xd0\xcf\x11\xe0") {
        "Documento antiguo de Office (.doc, .xls o .ppt)"
    } else if head.starts_with(b"SQLite format 3") {
        "Base de datos SQLite"
    } else if head.starts_with(&[0xCF, 0xFA, 0xED, 0xFE]) || head.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]) {
        "Programa de macOS"
    } else {
        "Archivo binario"
    };
    let scan = &data[..data.len().min(4_000_000)];
    let sample = STRINGS.find_iter(scan).take(400).map(|m| m.as_bytes().iter().map(|&b| b as char).collect::<String>()).collect::<Vec<_>>().join("\n");
    let text = if sample.is_empty() { String::new() } else { format!("--- texto legible dentro ---\n{sample}") };
    out("binario", kind.into(), text)
}

fn suffix_of(path: &Path) -> String {
    path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

fn extract(path: &Path) -> Result<Map<String, Value>> {
    let suffix = suffix_of(path);
    let s = suffix.as_str();
    match s {
        ".docx" | ".docm" => return docx(path),
        ".xlsx" | ".xlsm" => return xlsx(path),
        ".pptx" | ".pptm" => return pptx(path),
        ".odt" | ".ods" | ".odp" => return opendoc(path, s),
        ".pdf" => return pdf(path),
        ".zip" => return zip_listing(path),
        _ => {}
    }
    if let Some(mime) = lookup(IMAGE_MIME, s) {
        return Ok(image_info(path, mime, s));
    }
    if let Some(mime) = lookup(AUDIO_MIME, s) {
        let mut m = out("audio", format!("Audio {}", s.trim_start_matches('.').to_uppercase()), String::new());
        m.insert("vista".into(), json!(mime));
        return Ok(m);
    }
    if let Some(mime) = lookup(VIDEO_MIME, s) {
        let mut m = out("video", format!("Video {}", s.trim_start_matches('.').to_uppercase()), String::new());
        m.insert("vista".into(), json!(mime));
        return Ok(m);
    }
    let size = std::fs::metadata(path)?.len();
    let data = if size <= 60 * 1024 * 1024 {
        std::fs::read(path)?
    } else {
        let mut buf = vec![0u8; 8 * 1024 * 1024];
        let mut f = std::fs::File::open(path)?;
        let n = f.read(&mut buf)?;
        buf.truncate(n);
        buf
    };
    if TABLE_EXT.contains(&s) {
        return Ok(table(path, &data, s));
    }
    if s == ".json" {
        return Ok(json_file(&data));
    }
    if MARKUP_EXT.contains(&s) {
        return Ok(markup(&data, s));
    }
    if s == ".rtf" {
        return Ok(rtf(&data));
    }
    if TEXT_EXT.contains(&s) || looks_text(&data) {
        let text = decode(&data);
        let lines = text.matches('\n').count() + 1;
        let label = if TEXT_EXT.contains(&s) && ![".txt", ".md", ".log", ".srt", ".vtt"].contains(&s) { "Código" } else { "Texto" };
        let kind = if s.is_empty() { "plano" } else { s.trim_start_matches('.') };
        return Ok(out("texto", format!("{label} {kind}, {lines} líneas"), text));
    }
    if data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06") {
        if let Ok(m) = zip_listing(path) {
            return Ok(m);
        }
    }
    Ok(binary(&data))
}

fn extract_full(path: &Path) -> Value {
    let mut found = match extract(path) {
        Ok(m) => m,
        Err(e) => {
            let io_err = e.downcast_ref::<std::io::Error>().is_some();
            if io_err {
                out("error", format!("No pude leerlo: {e}"), String::new())
            } else {
                out("dañado", format!("No pude abrirlo por dentro: {e}"), String::new())
            }
        }
    };
    found.insert("nombre".into(), json!(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    found.insert("peso".into(), json!(size_text(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))));
    Value::Object(found)
}

/// Saca el contenido del archivo una sola vez y lo deja en memoria.
pub async fn profile(path: &Path) -> Result<Value> {
    let k = key(path)?;
    let cell = CACHE.lock().entry(k).or_default().clone();
    let p = path.to_path_buf();
    let v = cell
        .get_or_init(|| async move {
            tokio::task::spawn_blocking(move || extract_full(&p))
                .await
                .unwrap_or_else(|e| json!({"tipo": "dañado", "detalles": format!("No pude abrirlo por dentro: {e}"), "texto": ""}))
        })
        .await;
    Ok(v.clone())
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("")
}

async fn see(path: &Path, found: &Value, pregunta: &str) -> Result<String> {
    let mime = str_of(found, "vista");
    if mime.is_empty() || !vision::file_vision_allowed(mime) {
        return Ok(String::new());
    }
    if std::fs::metadata(path)?.len() > VISION_BYTES {
        return Ok(String::new());
    }
    let ck = (key(path)?, pregunta.trim().to_string());
    if let Some(hit) = VISION_CACHE.lock().get(&ck) {
        return Ok(hit.clone());
    }
    let answer = vision::file_vision(path, mime, pregunta).await?.trim().to_string();
    VISION_CACHE.lock().insert(ck, answer.clone());
    Ok(answer)
}

/// Analiza en segundo plano apenas se carga el archivo.
pub async fn warm(path: PathBuf) {
    let result = async {
        let found = profile(&path).await?;
        see(&path, &found, "").await
    }
    .await;
    if let Err(e) = result {
        tracing::warn!("analizar {}: {e}", path.display());
    }
}

pub fn warm_later(path: PathBuf) {
    tokio::spawn(warm(path));
}

/// Resumen corto para la llamada: tipo, tamaño y cómo empieza.
pub async fn short_summary(path: &Path, wait: Duration) -> String {
    let Ok(Ok(found)) = tokio::time::timeout(wait, profile(path)).await else { return String::new() };
    let start: String = str_of(&found, "texto").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(900).collect();
    let seen = key(path).ok().and_then(|k| VISION_CACHE.lock().get(&(k, String::new())).cloned()).unwrap_or_default();
    let mut line = format!("{}, {}.", str_of(&found, "detalles"), str_of(&found, "peso"));
    if !seen.is_empty() {
        line.push_str(&format!(" Lo que muestra: {}", seen.chars().take(900).collect::<String>()));
    } else if !start.is_empty() {
        line.push_str(&format!(" Empieza así: {start}"));
    }
    line
}

fn not_visible_note() -> &'static str {
    let (provider, _) = crate::settings::resolve_provider();
    if provider == "local" || provider.is_empty() {
        "Este archivo hay que mirarlo, y con el modelo local no puedo ver imágenes, audio ni video. Dile a la persona que para eso cambie a Gemini en Ajustes."
    } else {
        "Este archivo hay que mirarlo, y con este proveedor no puedo ver audio, video ni PDF escaneados. Dile a la persona que para eso cambie a Gemini en Ajustes."
    }
}

pub async fn analyze(path: &Path, pregunta: &str, parte: i64) -> Result<Value> {
    let found = profile(path).await?;
    let text = str_of(&found, "texto");
    let total_chars = text.chars().count();
    let parts = total_chars.div_ceil(PART_CHARS).max(1);
    let index = (parte.max(1) as usize).min(parts);
    let chunk: String = text.chars().skip((index - 1) * PART_CHARS).take(PART_CHARS).collect();
    let mut head = vec![
        format!("Archivo: {}", path.display()),
        format!("Tipo: {}. Peso: {}.", str_of(&found, "detalles"), str_of(&found, "peso")),
    ];
    let nota = str_of(&found, "nota");
    if !nota.is_empty() {
        head.push(nota.to_string());
    }
    let vista = str_of(&found, "vista");
    let mut seen = String::new();
    if !vista.is_empty() {
        match see(path, &found, pregunta).await {
            Ok(s) => seen = s,
            Err(e) => head.push(format!("No pude mirarlo con el modelo: {e}")),
        }
        if !seen.is_empty() {
            head.push(format!("--- lo que contiene, mirado por el modelo ---\n{seen}"));
        } else if !vision::file_vision_allowed(vista) {
            head.push(not_visible_note().into());
        }
    }
    if !chunk.is_empty() {
        let label = if parts > 1 { format!("--- contenido (parte {index} de {parts}) ---") } else { "--- contenido ---".into() };
        head.push(format!("{label}\n{chunk}"));
        if index < parts {
            head.push(format!("Hay más. Llama analizar_archivo con parte {} para seguir.", index + 1));
        }
    } else if seen.is_empty() && vista.is_empty() {
        head.push("No tiene texto que se pueda sacar.".into());
    }
    head.push("Responde con lo que dice aquí. No inventes lo que no aparece.".into());
    Ok(json!({
        "ok": true,
        "texto": head.join("\n\n"),
        "ruta": path.to_string_lossy(),
        "tipo": found.get("tipo").cloned().unwrap_or(Value::Null),
        "partes": parts,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn helpers() {
        assert_eq!(size_text(500), "500 bytes");
        assert_eq!(size_text(2048), "2.0 KB");
        assert_eq!(col_index("C7"), 2);
        assert_eq!(col_index("AA1"), 26);
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert!(looks_text(b"hola\nmundo"));
        assert_eq!(xml_text(b"<w:p><w:r><w:t>a &amp; b</w:t></w:r></w:p><w:p>c</w:p>", &["w:p"], "", ""), "a & b\nc");
        let rows = parse_csv("a;b\n1;\"x;y\"\n", ';');
        assert_eq!(rows, vec![vec!["a", "b"], vec!["1", "x;y"]]);
        assert_eq!(sniff_delimiter("a;b;c\n1;2;3", ','), ';');
        assert!(has_header(&[vec!["nombre".into(), "edad".into()], vec!["ana".into(), "30".into()], vec!["luis".into(), "41".into()]]));
    }

    #[test]
    fn xlsx_parsing() {
        let dir = std::env::temp_dir().join(format!("dino-an-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.xlsx");
        let f = std::fs::File::create(&path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        let files = [
            ("xl/workbook.xml", r#"<workbook xmlns:r="x"><sheets><sheet name="Datos" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/sharedStrings.xml", r#"<sst><si><t>Hola</t></si><si><r><t>Mun</t></r><r><t xml:space="preserve">do</t></r></si></sst>"#),
            ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row><row r="2"><c r="A2"><f>1+1</f><v>2</v></c><c r="B2" t="b"><v>1</v></c></row><row r="3"/></sheetData></worksheet>"#),
        ];
        for (n, d) in files {
            z.start_file(n, o).unwrap();
            z.write_all(d.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let m = xlsx(&path).unwrap();
        assert_eq!(m["detalles"], "Libro de Excel con 1 hojas. Datos: 3 filas, 3 columnas");
        assert_eq!(m["texto"], "--- hoja: Datos ---\nHola\t\tMundo\n2 (=1+1)\tVERDADERO");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
