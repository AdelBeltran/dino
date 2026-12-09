//! Notas de la persona en `user/notas.json`: título, contenido (HTML limpio), carpeta, fecha y hora.
//! Port de `backend/notas.py` + rutas `/api/notas*` + herramienta `gestionar_notas`.

use crate::error::{ApiError, ApiResult};
use crate::events::{self, DesktopEvent};
use crate::paths;
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, Query};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;

pub const MAX_CONTENT: usize = 400_000;

static LOCK: Lazy<parking_lot::ReentrantMutex<()>> = Lazy::new(|| parking_lot::ReentrantMutex::new(()));

// ---------------------------------------------------------------- utilidades compartidas (tareas, reunión…)

/// `str(v or "")` de Python.
pub(crate) fn py_str(v: Option<&Value>) -> String {
    match v {
        None => String::new(),
        Some(v) if !truthy(v) => String::new(),
        Some(v) => py_str_raw(v),
    }
}

/// `str(v)` de Python para un valor no nulo.
pub(crate) fn py_str_raw(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

/// Veracidad al estilo Python.
pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub(crate) fn opt_truthy(v: Option<&Value>) -> bool {
    v.map(truthy).unwrap_or(false)
}

/// Primeros `n` caracteres (no bytes).
pub(crate) fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Número desde JSON (acepta texto "5", "1,5").
pub(crate) fn as_f64(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', ".").parse::<f64>().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// `html.escape(text, quote)` de Python.
pub(crate) fn escape(text: &str, quote: bool) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quote => out.push_str("&quot;"),
            '\'' if quote => out.push_str("&#x27;"),
            c => out.push(c),
        }
    }
    out
}

/// Lee el cuerpo JSON como objeto (como un modelo de Pydantic con campos opcionales).
pub(crate) fn body_map(body: &Bytes) -> ApiResult<Map<String, Value>> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "El cuerpo debe ser un objeto JSON.")),
        Err(e) => Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, format!("JSON inválido: {e}"))),
    }
}

/// Corre trabajo de disco fuera del hilo async.
pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiError::internal(e.to_string()))
}

/// Escritura atómica de texto (tmp + rename).
pub(crate) fn write_atomic(path: &std::path::Path, tmp: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(tmp, text)?;
    std::fs::rename(tmp, path)
}

/// `json.dumps(value, ensure_ascii=False, indent=2)`.
pub(crate) fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".into())
}

fn base_letter(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ȁ' | 'ȃ' | 'ạ' | 'ả' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' => "a",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ȅ' | 'ȇ' | 'ẹ' | 'ẻ' | 'ẽ' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' | 'ǧ' => "g",
        'ĥ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ǐ' | 'ȉ' | 'ȋ' | 'ỉ' | 'ị' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' | 'ǒ' | 'ȍ' | 'ȏ' | 'ơ' | 'ọ' | 'ỏ' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ţ' | 'ť' | 'ț' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' | 'ư' | 'ụ' | 'ủ' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' | 'ỳ' | 'ỵ' | 'ỷ' | 'ỹ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        '²' => "2",
        '³' => "3",
        '¹' => "1",
        '\u{00a0}' => " ",
        _ => return None,
    })
}

/// Minúsculas sin acentos (`unicodedata.normalize("NFKD")` + quitar marcas combinantes).
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        if ('\u{0300}'..='\u{036f}').contains(&c) {
            continue;
        }
        match base_letter(c) {
            Some(b) => out.push_str(b),
            None => out.push(c),
        }
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

// ---------------------------------------------------------------- HTML: tokenizador mínimo (como html.parser)

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Start(String, Vec<(String, Option<String>)>),
    StartEnd(String, Vec<(String, Option<String>)>),
    End(String),
    Data(String),
}

fn unescape(text: &str) -> String {
    html_escape::decode_html_entities(text).into_owned()
}

fn parse_attrs(raw: &str) -> Vec<(String, Option<String>)> {
    let chars: Vec<char> = raw.chars().collect();
    let mut attrs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '/') {
            i += 1;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' && chars[i] != '/' {
            i += 1;
        }
        if start == i {
            if i < chars.len() {
                i += 1;
            }
            continue;
        }
        let name: String = chars[start..i].iter().collect::<String>().to_lowercase();
        let mut j = i;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        if j < chars.len() && chars[j] == '=' {
            j += 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let value;
            if j < chars.len() && (chars[j] == '"' || chars[j] == '\'') {
                let q = chars[j];
                let vs = j + 1;
                let mut k = vs;
                while k < chars.len() && chars[k] != q {
                    k += 1;
                }
                value = chars[vs..k.min(chars.len())].iter().collect::<String>();
                i = (k + 1).min(chars.len());
            } else {
                let vs = j;
                let mut k = vs;
                while k < chars.len() && !chars[k].is_whitespace() {
                    k += 1;
                }
                value = chars[vs..k].iter().collect::<String>();
                i = k;
            }
            attrs.push((name, Some(unescape(&value))));
        } else {
            attrs.push((name, None));
        }
    }
    attrs
}

/// Divide HTML en etiquetas y texto (con entidades ya convertidas).
pub(crate) fn tokenize(markup: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let bytes = markup.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    let flush = |toks: &mut Vec<Tok>, from: usize, to: usize| {
        if to > from {
            toks.push(Tok::Data(unescape(&markup[from..to])));
        }
    };
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &markup[i..];
        let next = bytes.get(i + 1).copied().unwrap_or(0);
        if rest.starts_with("<!--") {
            flush(&mut toks, text_start, i);
            let end = rest[4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        if next == b'!' || next == b'?' {
            flush(&mut toks, text_start, i);
            let end = rest.find('>').map(|p| i + p + 1).unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        let closing = next == b'/';
        let name_at = if closing { i + 2 } else { i + 1 };
        if !bytes.get(name_at).map(|b| b.is_ascii_alphabetic()).unwrap_or(false) {
            i += 1;
            continue;
        }
        let Some(gt) = rest.find('>') else {
            // Etiqueta sin cerrar al final: se queda como texto.
            break;
        };
        flush(&mut toks, text_start, i);
        let inner = &markup[name_at..i + gt];
        let name_len = inner
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .unwrap_or(inner.len());
        let name = inner[..name_len].to_lowercase();
        i += gt + 1;
        text_start = i;
        if closing {
            toks.push(Tok::End(name));
            continue;
        }
        let attr_raw = &inner[name_len..];
        let self_closing = attr_raw.trim_end().ends_with('/');
        let attrs = parse_attrs(attr_raw);
        if self_closing {
            toks.push(Tok::StartEnd(name, attrs));
            continue;
        }
        let cdata = name == "script" || name == "style";
        toks.push(Tok::Start(name.clone(), attrs));
        if cdata {
            let lower = markup[i..].to_lowercase();
            let close = format!("</{name}");
            match lower.find(&close) {
                Some(p) => {
                    if p > 0 {
                        toks.push(Tok::Data(markup[i..i + p].to_string()));
                    }
                    let after = &markup[i + p..];
                    let end = after.find('>').map(|q| i + p + q + 1).unwrap_or(bytes.len());
                    toks.push(Tok::End(name));
                    i = end;
                }
                None => {
                    toks.push(Tok::Data(markup[i..].to_string()));
                    i = bytes.len();
                }
            }
            text_start = i;
        }
    }
    flush(&mut toks, text_start, bytes.len());
    toks
}

const ALLOWED: &[&str] = &[
    "p", "br", "h2", "h3", "h4", "ul", "ol", "li", "strong", "b", "em", "i", "u", "s", "code", "pre", "blockquote", "hr", "a",
    "span", "mark", "table", "thead", "tbody", "tr", "th", "td", "details", "summary", "div",
];
const VOID: &[&str] = &["br", "hr"];
const CLASSES: &[&str] = &["hora", "meta", "tramo"];
const SKIP: &[&str] = &["script", "style", "iframe", "object"];

static HTML_HINT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)<(p|h[1-6]|ul|ol|li|div|br|strong|b|em|table|blockquote|details|span)\b").unwrap());
static HREF_OK: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^(https?:|mailto:)").unwrap());

fn map_heading(tag: &str) -> &str {
    match tag {
        "h1" => "h2",
        "h5" | "h6" => "h4",
        t => t,
    }
}

struct Sanitizer {
    out: String,
    open: Vec<String>,
    skip: usize,
}

impl Sanitizer {
    fn start(&mut self, raw: &str, attrs: &[(String, Option<String>)]) {
        let tag = map_heading(raw);
        if SKIP.contains(&tag) {
            self.skip += 1;
            return;
        }
        if self.skip > 0 || !ALLOWED.contains(&tag) {
            return;
        }
        let value = |k: &str| attrs.iter().rev().find(|(n, _)| n == k).and_then(|(_, v)| v.clone());
        let mut extra = String::new();
        if tag == "a" {
            if let Some(href) = value("href") {
                if HREF_OK.is_match(&href) {
                    extra = format!(" href=\"{}\" target=\"_blank\" rel=\"noreferrer\"", escape(&href, true));
                }
            }
        }
        if let Some(class) = value("class") {
            if CLASSES.contains(&class.as_str()) {
                extra.push_str(&format!(" class=\"{class}\""));
            }
        }
        self.out.push_str(&format!("<{tag}{extra}>"));
        if !VOID.contains(&tag) {
            self.open.push(tag.to_string());
        }
    }

    fn end(&mut self, raw: &str) {
        let tag = map_heading(raw);
        if SKIP.contains(&tag) {
            self.skip = self.skip.saturating_sub(1);
            return;
        }
        if self.skip > 0 || !self.open.iter().any(|t| t == tag) {
            return;
        }
        while let Some(last) = self.open.pop() {
            self.out.push_str(&format!("</{last}>"));
            if last == tag {
                break;
            }
        }
    }
}

/// Deja sólo etiquetas permitidas, sin atributos peligrosos.
pub fn sanitize(markup: &str) -> String {
    let mut s = Sanitizer { out: String::new(), open: Vec::new(), skip: 0 };
    for tok in tokenize(markup) {
        match tok {
            Tok::Start(tag, attrs) => s.start(&tag, &attrs),
            Tok::StartEnd(tag, attrs) => {
                s.start(&tag, &attrs);
                if !VOID.contains(&tag.as_str()) && s.open.last().map(|t| t == &tag).unwrap_or(false) {
                    s.end(&tag);
                }
            }
            Tok::End(tag) => s.end(&tag),
            Tok::Data(text) => {
                if s.skip == 0 {
                    s.out.push_str(&escape(&text, false));
                }
            }
        }
    }
    let mut out = s.out;
    for tag in s.open.iter().rev() {
        out.push_str(&format!("</{tag}>"));
    }
    out
}

static BOLD: Lazy<Regex> = Lazy::new(|| Regex::new(r"\*\*(.+?)\*\*").unwrap());
static CODE: Lazy<Regex> = Lazy::new(|| Regex::new(r"`([^`]+)`").unwrap());
static HEADING: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(#{1,4})\s+(.*)$").unwrap());
static BULLET: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[-*•]\s+(.*)$").unwrap());
static NUMBER: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d+[.)]\s+(.*)$").unwrap());

/// `(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])` -> `<em>…</em>` (Rust regex no tiene lookaround).
fn italics(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < c.len() {
        if c[i] == '*' {
            let before_ok = i == 0 || !(is_word(c[i - 1]) || c[i - 1] == '*');
            let after_ok = i + 1 < c.len() && !c[i + 1].is_whitespace();
            if before_ok && after_ok {
                let mut found = None;
                let mut j = i + 2;
                while j < c.len() {
                    if c[j] == '*'
                        && !c[j - 1].is_whitespace()
                        && (j + 1 >= c.len() || !(is_word(c[j + 1]) || c[j + 1] == '*'))
                    {
                        found = Some(j);
                        break;
                    }
                    j += 1;
                }
                if let Some(j) = found {
                    out.push_str("<em>");
                    out.extend(&c[i + 1..j]);
                    out.push_str("</em>");
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

fn inline(text: &str) -> String {
    let text = escape(text, false);
    let text = BOLD.replace_all(&text, "<strong>$1</strong>").into_owned();
    let text = italics(&text);
    CODE.replace_all(&text, "<code>$1</code>").into_owned()
}

/// Contenido de una nota siempre en HTML limpio; acepta HTML, markdown sencillo o texto plano.
pub fn to_html(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if text.trim().is_empty() {
        return String::new();
    }
    if HTML_HINT.is_match(&text) {
        return sanitize(&text);
    }
    let mut out: Vec<String> = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    let mut listing = String::new();
    fn flush(out: &mut Vec<String>, paragraph: &mut Vec<String>, listing: &mut String) {
        if !paragraph.is_empty() {
            out.push(format!("<p>{}</p>", paragraph.iter().map(|l| inline(l)).collect::<Vec<_>>().join("<br>")));
            paragraph.clear();
        }
        if !listing.is_empty() {
            out.push(format!("</{listing}>"));
            listing.clear();
        }
    }
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.is_empty() {
            flush(&mut out, &mut paragraph, &mut listing);
        } else if let Some(h) = HEADING.captures(line) {
            flush(&mut out, &mut paragraph, &mut listing);
            let level = (h[1].len() + 1).clamp(2, 4);
            out.push(format!("<h{level}>{}</h{level}>", inline(&h[2])));
        } else if BULLET.is_match(line) || NUMBER.is_match(line) {
            let (kind, body) = match BULLET.captures(line) {
                Some(b) => ("ul", b[1].to_string()),
                None => ("ol", NUMBER.captures(line).unwrap()[1].to_string()),
            };
            if !paragraph.is_empty() {
                out.push(format!("<p>{}</p>", paragraph.iter().map(|l| inline(l)).collect::<Vec<_>>().join("<br>")));
                paragraph.clear();
            }
            if listing != kind {
                if !listing.is_empty() {
                    out.push(format!("</{listing}>"));
                }
                out.push(format!("<{kind}>"));
                listing = kind.to_string();
            }
            out.push(format!("<li>{}</li>", inline(&body)));
        } else if line == "---" || line == "***" {
            flush(&mut out, &mut paragraph, &mut listing);
            out.push("<hr>".into());
        } else {
            if !listing.is_empty() {
                out.push(format!("</{listing}>"));
                listing.clear();
            }
            paragraph.push(line.to_string());
        }
    }
    flush(&mut out, &mut paragraph, &mut listing);
    out.concat()
}

static TRAILING_WS: Lazy<Regex> = Lazy::new(|| Regex::new(r"[ \t]+\n").unwrap());
static MANY_NL: Lazy<Regex> = Lazy::new(|| Regex::new(r"\n{3,}").unwrap());

/// Texto legible (estilo markdown) de una nota en HTML, para buscar y para que la IA la lea.
pub fn plain(content: &str) -> String {
    if !HTML_HINT.is_match(content) {
        return content.to_string();
    }
    let mut out = String::new();
    let mut lists: Vec<(String, usize)> = Vec::new();
    let start = |tag: &str, out: &mut String, lists: &mut Vec<(String, usize)>| {
        if ["p", "div", "h2", "h3", "h4", "ul", "ol", "table", "blockquote", "details", "pre", "tr"].contains(&tag) {
            out.push('\n');
        }
        match tag {
            "h2" | "h3" | "h4" => {
                let n: usize = tag[1..].parse().unwrap_or(2);
                out.push_str(&"#".repeat(n - 1));
                out.push(' ');
            }
            "ul" | "ol" => lists.push((tag.to_string(), 0)),
            "li" => {
                let depth = "  ".repeat(lists.len().saturating_sub(1));
                match lists.last_mut() {
                    Some((kind, count)) if kind == "ol" => {
                        *count += 1;
                        out.push_str(&format!("\n{depth}{count}. "));
                    }
                    _ => out.push_str(&format!("\n{depth}- ")),
                }
            }
            "br" => out.push('\n'),
            "hr" => out.push_str("\n---\n"),
            "strong" | "b" => out.push_str("**"),
            "td" | "th" => out.push_str(" | "),
            _ => {}
        }
    };
    let end = |tag: &str, out: &mut String, lists: &mut Vec<(String, usize)>| {
        if (tag == "ul" || tag == "ol") && !lists.is_empty() {
            lists.pop();
            out.push('\n');
        } else if tag == "strong" || tag == "b" {
            out.push_str("**");
        } else if ["p", "div", "h2", "h3", "h4", "blockquote", "summary", "pre"].contains(&tag) {
            out.push('\n');
        }
    };
    for tok in tokenize(content) {
        match tok {
            Tok::Start(t, _) => start(&t, &mut out, &mut lists),
            Tok::StartEnd(t, _) => {
                start(&t, &mut out, &mut lists);
                end(&t, &mut out, &mut lists);
            }
            Tok::End(t) => end(&t, &mut out, &mut lists),
            Tok::Data(d) => out.push_str(&d),
        }
    }
    let text = out.replace("****", "");
    let text = TRAILING_WS.replace_all(&text, "\n");
    MANY_NL.replace_all(&text, "\n\n").trim().to_string()
}

// ---------------------------------------------------------------- almacenamiento

#[derive(Debug)]
pub enum NoteError {
    /// Dato inválido (ValueError).
    Invalid(String),
    /// La nota no existe (KeyError).
    Missing,
    /// Archivo dañado u otro error de disco.
    Broken(String),
}

pub type Note = Map<String, Value>;

fn notes_path() -> PathBuf {
    paths::user_dir().join("notas.json")
}

fn read() -> Result<Vec<Note>, String> {
    let path = notes_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return Ok(Vec::new()),
    };
    let data: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            let copy = path.with_file_name(format!("notas.danado-{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            let _ = std::fs::copy(&path, copy);
            return Err("El archivo de notas está dañado; guardé una copia y no lo toqué.".into());
        }
    };
    let items = data.get("notas").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for item in items {
        if let Value::Object(mut m) = item {
            if !opt_truthy(m.get("id")) {
                continue;
            }
            let content = py_str(m.get("contenido"));
            if !content.trim().is_empty() && !HTML_HINT.is_match(&content) {
                m.insert("contenido".into(), Value::String(to_html(&content)));
            }
            out.push(m);
        }
    }
    Ok(out)
}

fn write(items: &[Note]) -> Result<(), String> {
    let path = notes_path();
    if path.exists() {
        let _ = std::fs::copy(&path, path.with_file_name("notas.respaldo.json"));
    }
    let value = json!({ "notas": items });
    write_atomic(&path, &path.with_file_name("notas.tmp"), &pretty(&value)).map_err(|e| format!("No pude guardar las notas: {e}"))
}

fn now_minutes() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string()
}

/// `datetime.fromisoformat(...)` tolerante; devuelve la fecha con hora en minutos.
pub(crate) fn parse_moment(text: &str) -> Option<chrono::NaiveDateTime> {
    use chrono::{NaiveDate, NaiveDateTime};
    let t = text.trim();
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%dT%H"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(t, fmt) {
            return Some(d);
        }
    }
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(t) {
        return Some(d.naive_local());
    }
    for fmt in ["%Y-%m-%dT%H:%M%:z", "%Y-%m-%dT%H:%M:%S%:z", "%Y-%m-%dT%H:%M:%S%.f%:z"] {
        if let Ok(d) = chrono::DateTime::parse_from_str(t, fmt) {
            return Some(d.naive_local());
        }
    }
    if t.len() == 10 {
        if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
            return d.and_hms_opt(0, 0, 0);
        }
    }
    None
}

fn clean_moment(value: Option<&Value>, fallback: &str) -> Result<String, NoteError> {
    let text = py_str(value).trim().replace(' ', "T");
    if text.is_empty() {
        return Ok(fallback.to_string());
    }
    parse_moment(&text)
        .map(|d| d.format("%Y-%m-%dT%H:%M").to_string())
        .ok_or_else(|| NoteError::Invalid("La fecha debe ser AAAA-MM-DD HH:MM.".into()))
}

static SPACES: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());

fn clean(base: &Note, data: &Map<String, Value>) -> Result<Note, NoteError> {
    let mut note = base.clone();
    if data.contains_key("titulo") {
        note.insert("titulo".into(), Value::String(clip(py_str(data.get("titulo")).trim(), 160)));
    }
    if data.contains_key("contenido") {
        let raw = clip(&py_str(data.get("contenido")), MAX_CONTENT);
        note.insert("contenido".into(), Value::String(to_html(&raw)));
    }
    if data.contains_key("carpeta") {
        let folder = SPACES.replace_all(&py_str(data.get("carpeta")), " ").trim().to_string();
        note.insert("carpeta".into(), Value::String(clip(&folder, 60)));
    }
    if data.contains_key("fecha") {
        let fallback = {
            let f = py_str(note.get("fecha"));
            if f.is_empty() { now_minutes() } else { f }
        };
        note.insert("fecha".into(), Value::String(clean_moment(data.get("fecha"), &fallback)?));
    }
    if data.contains_key("fijada") {
        note.insert("fijada".into(), Value::Bool(opt_truthy(data.get("fijada"))));
    }
    if !opt_truthy(note.get("titulo")) {
        let content = plain(&py_str(note.get("contenido")));
        let first = content
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.trim_matches(|c| "#*- ".contains(c)).trim().to_string())
            .unwrap_or_default();
        let title = clip(&first, 80);
        note.insert("titulo".into(), Value::String(if title.is_empty() { "Nota sin título".into() } else { title }));
    }
    Ok(note)
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
enum KeyPart {
    Text(String),
    Num(usize, String),
}

fn name_key(title: &str) -> Vec<KeyPart> {
    // Igual que re.split(r"(\d+)", ...): texto, número, texto, número, …, texto.
    fn num(cur: &str) -> KeyPart {
        let trimmed = cur.trim_start_matches('0');
        let n = if trimmed.is_empty() { "0" } else { trimmed };
        KeyPart::Num(n.len(), n.to_string())
    }
    let folded = fold(title);
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut in_digits = false;
    for c in folded.chars() {
        let d = c.is_ascii_digit();
        if d != in_digits {
            parts.push(if in_digits { num(&cur) } else { KeyPart::Text(cur.clone()) });
            cur.clear();
            in_digits = d;
        }
        cur.push(c);
    }
    if in_digits {
        parts.push(num(&cur));
        parts.push(KeyPart::Text(String::new()));
    } else {
        parts.push(KeyPart::Text(cur));
    }
    parts
}

fn sort_notes(items: &mut [Note], orden: &str) {
    if orden == "fecha" {
        items.sort_by(|a, b| py_str(b.get("fecha")).cmp(&py_str(a.get("fecha"))));
    } else {
        items.sort_by_cached_key(|n| name_key(&py_str(n.get("titulo"))));
    }
}

pub fn list_notes(carpeta: Option<&str>, orden: &str) -> Result<Vec<Note>, String> {
    let mut items = {
        let _g = LOCK.lock();
        read()?
    };
    if let Some(folder) = carpeta {
        let wanted = fold(folder);
        items.retain(|n| fold(&py_str(n.get("carpeta"))) == wanted);
    }
    sort_notes(&mut items, orden);
    Ok(items)
}

pub fn get_note(note_id: &str) -> Option<Note> {
    let _g = LOCK.lock();
    read().ok()?.into_iter().find(|n| n.get("id").and_then(|v| v.as_str()) == Some(note_id))
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

pub fn create(data: &Map<String, Value>) -> Result<Note, NoteError> {
    let _g = LOCK.lock();
    let now = now_minutes();
    let mut base = Map::new();
    base.insert("id".into(), Value::String(new_id()));
    base.insert("creada".into(), Value::String(now.clone()));
    base.insert("actualizada".into(), Value::String(now.clone()));
    base.insert("fecha".into(), Value::String(now));
    base.insert("carpeta".into(), Value::String(String::new()));
    base.insert("contenido".into(), Value::String(String::new()));
    base.insert("fijada".into(), Value::Bool(false));
    let note = clean(&base, data)?;
    let mut items = read().map_err(NoteError::Broken)?;
    items.push(note.clone());
    write(&items).map_err(NoteError::Broken)?;
    Ok(note)
}

pub fn update(note_id: &str, data: &Map<String, Value>) -> Result<Note, NoteError> {
    let _g = LOCK.lock();
    let mut items = read().map_err(NoteError::Broken)?;
    let Some(index) = items.iter().position(|n| n.get("id").and_then(|v| v.as_str()) == Some(note_id)) else {
        return Err(NoteError::Missing);
    };
    let mut note = clean(&items[index], data)?;
    if opt_truthy(data.get("agregar")) {
        let extra = to_html(py_str_raw(&data["agregar"]).trim());
        let joined = py_str(note.get("contenido")) + &extra;
        note.insert("contenido".into(), Value::String(clip(&joined, MAX_CONTENT)));
    }
    note.insert("actualizada".into(), Value::String(now_minutes()));
    items[index] = note.clone();
    write(&items).map_err(NoteError::Broken)?;
    Ok(note)
}

pub fn delete(note_id: &str) -> Result<bool, String> {
    let _g = LOCK.lock();
    let items = read()?;
    let before = items.len();
    let kept: Vec<Note> = items.into_iter().filter(|n| n.get("id").and_then(|v| v.as_str()) != Some(note_id)).collect();
    if kept.len() == before {
        return Ok(false);
    }
    write(&kept)?;
    Ok(true)
}

pub fn folders() -> Result<Vec<Value>, String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for item in list_notes(None, "nombre")? {
        let name = py_str(item.get("carpeta"));
        match counts.iter_mut().find(|(n, _)| *n == name) {
            Some((_, c)) => *c += 1,
            None => counts.push((name, 1)),
        }
    }
    counts.sort_by_cached_key(|(n, _)| fold(n));
    Ok(counts.into_iter().map(|(n, t)| json!({"carpeta": n, "total": t})).collect())
}

pub fn find(text: &str) -> Option<Note> {
    let needle = text.trim().trim_matches(|c| c == '[' || c == ']').trim().to_string();
    if needle.is_empty() {
        return None;
    }
    let items = read().ok()?;
    if let Some(n) = items.iter().find(|n| n.get("id").and_then(|v| v.as_str()) == Some(needle.as_str())) {
        return Some(n.clone());
    }
    let folded = fold(&needle);
    let exact: Vec<&Note> = items.iter().filter(|n| fold(&py_str(n.get("titulo"))).trim() == folded).collect();
    if exact.len() == 1 {
        return Some(exact[0].clone());
    }
    let matches: Vec<&Note> = items.iter().filter(|n| fold(&py_str(n.get("titulo"))).contains(&folded)).collect();
    if matches.len() == 1 { Some(matches[0].clone()) } else { None }
}

fn char_find(hay: &str, needle: &str) -> Option<usize> {
    hay.find(needle).map(|b| hay[..b].chars().count())
}

fn snippet(content: &str, words: &[String], size: usize) -> String {
    let content = plain(content);
    let folded = fold(&content);
    let spot = words.iter().filter_map(|w| char_find(&folded, w)).min().unwrap_or(0);
    let start = spot.saturating_sub(size / 3);
    let total = content.chars().count();
    let piece: String = content.chars().skip(start).take(size).collect::<String>().replace('\n', " ");
    format!("{}{}{}", if start > 0 { "…" } else { "" }, piece.trim(), if start + size < total { "…" } else { "" })
}

static WORDS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\w+").unwrap());

pub fn search(query: &str, limit: usize) -> Result<Vec<Note>, String> {
    let folded_q = fold(query);
    let words: Vec<String> =
        WORDS.find_iter(&folded_q).map(|m| m.as_str().to_string()).filter(|w| w.chars().count() > 1).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let phrase = folded_q.trim().to_string();
    let mut scored: Vec<(f64, Note)> = Vec::new();
    for item in read()? {
        let title = fold(&py_str(item.get("titulo")));
        let body = fold(&plain(&py_str(item.get("contenido"))));
        let folder = fold(&py_str(item.get("carpeta")));
        let mut score = 0.0;
        for w in &words {
            score += (title.matches(w.as_str()).count() * 6 + folder.matches(w.as_str()).count() * 3) as f64
                + body.matches(w.as_str()).count().min(12) as f64;
        }
        if !phrase.is_empty() && words.len() > 1 && body.contains(&phrase) {
            score += 10.0;
        }
        if !phrase.is_empty() && title.contains(&phrase) {
            score += 15.0;
        }
        let hits = words.iter().filter(|w| title.contains(w.as_str()) || body.contains(w.as_str()) || folder.contains(w.as_str())).count();
        if hits == 0 {
            continue;
        }
        score *= hits as f64 / words.len() as f64;
        scored.push((score, item));
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(scored
        .into_iter()
        .take(limit)
        .map(|(_, mut item)| {
            let extract = snippet(&py_str(item.get("contenido")), &words, 240);
            item.insert("extracto".into(), Value::String(extract));
            item
        })
        .collect())
}

fn line(item: &Note) -> String {
    let folder = py_str(item.get("carpeta"));
    let folder = if folder.is_empty() { String::new() } else { format!(" · carpeta {folder}") };
    let size = plain(&py_str(item.get("contenido"))).chars().count();
    format!(
        "[{}] {} ({}{folder}, {size} caracteres)",
        py_str(item.get("id")),
        item.get("titulo").map(py_str_raw).unwrap_or_else(|| "None".into()),
        py_str(item.get("fecha")).replace('T', " ")
    )
}

// ---------------------------------------------------------------- herramienta

fn tool_sync(args: &Value) -> Value {
    let get = |k: &str| args.get(k);
    let action = {
        let a = py_str(get("accion")).trim().to_lowercase();
        if a.is_empty() { "listar".to_string() } else { a }
    };
    let orden = if get("orden").and_then(|v| v.as_str()) == Some("fecha") { "fecha" } else { "nombre" };
    let result: Result<Value, NoteError> = (|| {
        match action.as_str() {
            "cerrar" => return Ok(json!({"ok": true, "texto": "Cerré el panel de notas de la isla."})),
            "mostrar" => {
                let items = list_notes(None, orden).map_err(NoteError::Broken)?;
                if items.is_empty() {
                    return Ok(json!({"ok": true, "texto": "No hay notas todavía; la isla muestra la lista vacía."}));
                }
                return Ok(json!({"ok": true, "texto": format!("Abrí en la isla sus {} notas, con scroll, para ordenarlas, leerlas o borrarlas ahí. Díselo en una frase.", items.len())}));
            }
            "listar" => {
                let folder = get("carpeta").filter(|v| !v.is_null() && v.as_str() != Some(""));
                let folder_s = folder.map(py_str_raw);
                let items = list_notes(folder_s.as_deref(), orden).map_err(NoteError::Broken)?;
                if items.is_empty() {
                    return Ok(json!({"ok": true, "texto": format!("No hay notas{}", if folder.is_some() { " en esa carpeta." } else { " todavía." })}));
                }
                let shown: Vec<String> = items.iter().take(120).map(line).collect();
                let more = if items.len() > shown.len() { format!("\n… y {} más.", items.len() - shown.len()) } else { String::new() };
                return Ok(json!({"ok": true, "texto": format!("{} notas:\n{}{more}", items.len(), shown.join("\n"))}));
            }
            "carpetas" => {
                let found = folders().map_err(NoteError::Broken)?;
                if found.is_empty() {
                    return Ok(json!({"ok": true, "texto": "No hay notas todavía."}));
                }
                let lines: Vec<String> = found
                    .iter()
                    .map(|r| {
                        let name = py_str(r.get("carpeta"));
                        format!("{}: {}", if name.is_empty() { "(sin carpeta)".to_string() } else { name }, r["total"])
                    })
                    .collect();
                return Ok(json!({"ok": true, "texto": lines.join("\n")}));
            }
            "buscar" => {
                let query = {
                    let q = py_str(get("consulta"));
                    if q.is_empty() { py_str(get("buscar")) } else { q }
                }
                .trim()
                .to_string();
                let hits = search(&query, 8).map_err(NoteError::Broken)?;
                if hits.is_empty() {
                    return Ok(json!({"ok": true, "texto": format!("No encontré notas sobre «{query}». Prueba con otras palabras o llama listar.")}));
                }
                let body: Vec<String> = hits.iter().map(|h| format!("{}\n{}", line(h), py_str(h.get("extracto")))).collect();
                return Ok(json!({
                    "ok": true,
                    "texto": format!("{}\n\nSi necesitas el texto completo, llama leer con el id.", body.join("\n\n")),
                    "id": hits[0].get("id").cloned().unwrap_or(Value::Null),
                }));
            }
            "crear" => {
                let mut data = Map::new();
                for k in ["titulo", "contenido", "carpeta", "fecha"] {
                    if let Some(v) = get(k) {
                        if !v.is_null() && v.as_str() != Some("") {
                            data.insert(k.into(), v.clone());
                        }
                    }
                }
                let note = create(&data)?;
                return Ok(json!({"ok": true, "texto": format!("Creé la nota {}.", line(&note)), "id": note["id"]}));
            }
            "ordenar" => {
                let changes = get("cambios").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let mut done = Vec::new();
                let mut missing = Vec::new();
                for change in changes.iter().take(300) {
                    let Some(change) = change.as_object() else { continue };
                    let wanted = change.get("id").map(py_str_raw).unwrap_or_else(|| "None".into());
                    let Some(target) = find(&wanted) else {
                        missing.push(wanted);
                        continue;
                    };
                    let mut patch = Map::new();
                    for k in ["carpeta", "titulo"] {
                        if let Some(v) = change.get(k) {
                            patch.insert(k.into(), v.clone());
                        }
                    }
                    if !patch.is_empty() {
                        let id = py_str(target.get("id"));
                        update(&id, &patch)?;
                        done.push(id);
                    }
                }
                let mut text = format!("Organicé {} notas.", done.len());
                if !missing.is_empty() {
                    text.push_str(&format!(" No encontré: {}.", missing.iter().take(10).cloned().collect::<Vec<_>>().join(", ")));
                }
                return Ok(json!({"ok": true, "texto": text}));
            }
            _ => {}
        }
        let target = find(&get("id").map(|v| if v.is_null() { String::new() } else { py_str_raw(v) }).unwrap_or_default())
            .or_else(|| find(&get("buscar").map(|v| if v.is_null() { String::new() } else { py_str_raw(v) }).unwrap_or_default()));
        let known = ["leer", "editar", "borrar"].contains(&action.as_str());
        let Some(target) = target else {
            return Ok(json!({"ok": false, "texto": "No encontré una sola nota con eso. Llama buscar o listar y usa el id."}));
        };
        let id = py_str(target.get("id"));
        match action.as_str() {
            "leer" => {
                let content: Vec<char> = plain(&py_str(target.get("contenido"))).chars().collect();
                let start = as_f64(get("desde")).map(|f| f.max(0.0) as usize).unwrap_or(0);
                let start_c = start.min(content.len());
                let piece: String = content[start_c..(start_c + 20000).min(content.len())].iter().collect();
                let piece_len = piece.chars().count();
                let more = if start + piece_len < content.len() {
                    format!(
                        "\n[Siguen {} caracteres; llama leer con desde={}.]",
                        content.len() - start - piece_len,
                        start + piece_len
                    )
                } else {
                    String::new()
                };
                Ok(json!({"ok": true, "texto": format!("{}\n\n{piece}{more}", line(&target)), "id": id}))
            }
            "editar" => {
                let mut data = Map::new();
                for k in ["titulo", "contenido", "carpeta", "fecha", "agregar"] {
                    if let Some(v) = get(k) {
                        if !v.is_null() {
                            data.insert(k.into(), v.clone());
                        }
                    }
                }
                if data.is_empty() {
                    return Ok(json!({"ok": false, "texto": "No dijiste qué cambiar."}));
                }
                let note = update(&id, &data)?;
                Ok(json!({"ok": true, "texto": format!("Actualicé {}.", line(&note)), "id": note["id"]}))
            }
            "borrar" => {
                delete(&id).map_err(NoteError::Broken)?;
                Ok(json!({"ok": true, "texto": format!("Borré la nota {}.", target.get("titulo").map(py_str_raw).unwrap_or_default())}))
            }
            _ => {
                debug_assert!(!known);
                Ok(json!({"ok": false, "texto": "Acción desconocida. Usa mostrar, cerrar, listar, carpetas, buscar, leer, crear, editar, ordenar o borrar."}))
            }
        }
    })();
    match result {
        Ok(v) => v,
        Err(NoteError::Invalid(msg)) => json!({"ok": false, "texto": msg}),
        Err(NoteError::Missing) => json!({"ok": false, "texto": "Esa nota ya no existe."}),
        Err(NoteError::Broken(msg)) => json!({"ok": false, "texto": format!("Falló gestionar_notas: {msg}")}),
    }
}

/// Herramienta `gestionar_notas`. Además abre/cierra el panel de notas en la isla (como `execute_tool`).
pub async fn tool(args: &serde_json::Value) -> serde_json::Value {
    let owned = args.clone();
    let found = tokio::task::spawn_blocking(move || tool_sync(&owned))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "texto": format!("Falló gestionar_notas: {e}")}));
    let action = py_str(args.get("accion")).to_lowercase();
    if action == "cerrar" {
        events::emit(DesktopEvent::CloseIslandNotes);
    } else {
        let orden = if args.get("orden").and_then(|v| v.as_str()) == Some("fecha") { "fecha" } else { "" };
        events::emit(DesktopEvent::OpenIslandNotes { resalta: py_str(found.get("id")), orden: orden.into() });
    }
    found
}

// ---------------------------------------------------------------- rutas

const NOTE_FIELDS: &[&str] = &["titulo", "contenido", "carpeta", "fecha", "fijada"];

fn note_body(body: &Bytes) -> ApiResult<Map<String, Value>> {
    let raw = body_map(body)?;
    Ok(raw.into_iter().filter(|(k, v)| NOTE_FIELDS.contains(&k.as_str()) && !v.is_null()).collect())
}

fn note_err(e: NoteError) -> ApiError {
    match e {
        NoteError::Invalid(m) => ApiError::bad(m),
        NoteError::Missing => ApiError::not_found("Esa nota ya no existe."),
        NoteError::Broken(m) => ApiError::internal(m),
    }
}

async fn get_notas(Query(q): Query<HashMap<String, String>>) -> ApiResult<Json<Value>> {
    let query = q.get("q").cloned().unwrap_or_default();
    let orden = if q.get("orden").map(|s| s.as_str()) == Some("fecha") { "fecha" } else { "nombre" };
    blocking(move || {
        if !query.trim().is_empty() {
            let notes = search(&query, 50).map_err(ApiError::internal)?;
            return Ok(Json(json!({"notas": notes, "busqueda": true})));
        }
        let notes = list_notes(None, orden).map_err(ApiError::internal)?;
        let folders = folders().map_err(ApiError::internal)?;
        Ok(Json(json!({"notas": notes, "carpetas": folders})))
    })
    .await?
}

async fn post_nota(body: Bytes) -> ApiResult<Json<Value>> {
    let data = note_body(&body)?;
    blocking(move || create(&data).map(|n| Json(json!({"nota": n}))).map_err(note_err)).await?
}

async fn put_nota(UrlPath(id): UrlPath<String>, body: Bytes) -> ApiResult<Json<Value>> {
    let data = note_body(&body)?;
    blocking(move || update(&id, &data).map(|n| Json(json!({"nota": n}))).map_err(note_err)).await?
}

async fn delete_nota(UrlPath(id): UrlPath<String>) -> ApiResult<Json<Value>> {
    blocking(move || match delete(&id) {
        Ok(true) => Ok(Json(json!({"ok": true}))),
        Ok(false) => Err(ApiError::not_found("Esa nota ya no existe.")),
        Err(m) => Err(ApiError::internal(m)),
    })
    .await?
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/notas", get(get_notas).post(post_nota))
        .route("/api/notas/{id}", put(put_nota).delete(delete_nota))
}

pub fn on_startup(_state: AppState) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_to_html() {
        assert_eq!(to_html("# Hola\n- uno\n- dos\n\ntexto **fuerte** y *suave*"),
            "<h2>Hola</h2><ul><li>uno</li><li>dos</li></ul><p>texto <strong>fuerte</strong> y <em>suave</em></p>");
        assert_eq!(to_html("1. a\n2) b"), "<ol><li>a</li><li>b</li></ol>");
        assert_eq!(to_html("a < b\nc"), "<p>a &lt; b<br>c</p>");
        assert_eq!(to_html("   "), "");
        assert_eq!(to_html("x\n---\ny"), "<p>x</p><hr><p>y</p>");
        assert_eq!(to_html("usa `code` aquí"), "<p>usa <code>code</code> aquí</p>");
        assert_eq!(to_html("2*3*4"), "<p>2*3*4</p>");
    }

    #[test]
    fn sanitizer() {
        assert_eq!(sanitize("<p onclick='x'>hi<script>alert(1)</script></p>"), "<p>hi</p>");
        assert_eq!(sanitize("<h1>T</h1><a href=\"https://a.b?x=1&amp;y=2\">l</a>"),
            "<h2>T</h2><a href=\"https://a.b?x=1&amp;y=2\" target=\"_blank\" rel=\"noreferrer\">l</a>");
        assert_eq!(sanitize("<a href='javascript:x'>l</a>"), "<a>l</a>");
        assert_eq!(sanitize("<p class=\"hora\">1</p><p class=\"evil\">2"), "<p class=\"hora\">1</p><p>2</p>");
        assert_eq!(sanitize("<ul><li>a<li>b</ul>"), "<ul><li>a<li>b</li></li></ul>");
        assert_eq!(sanitize("a<br/>b &amp; c"), "a<br>b &amp; c");
        assert_eq!(sanitize("<div><iframe><p>x</p></iframe>y</div>"), "<div>y</div>");
    }

    #[test]
    fn plain_text() {
        assert_eq!(plain("<h2>T</h2><p>Hola <strong>yo</strong></p><ol><li>a</li><li>b</li></ol>"), "# T\n\nHola **yo**\n\n1. a\n2. b");
        assert_eq!(plain("sin html"), "sin html");
    }

    #[test]
    fn folding_and_keys() {
        assert_eq!(fold("Canción ÁRBOL Ñandú"), "cancion arbol nandu");
        let mut titles = vec!["nota 10", "nota 2", "Árbol", "abc"];
        titles.sort_by_cached_key(|t| name_key(t));
        assert_eq!(titles, vec!["abc", "Árbol", "nota 2", "nota 10"]);
        assert!(name_key("1a") < name_key("a"));
    }

    #[test]
    fn moments() {
        assert_eq!(clean_moment(Some(&json!("2026-01-05 08:30")), "x").unwrap(), "2026-01-05T08:30");
        assert_eq!(clean_moment(Some(&json!("2026-01-05")), "x").unwrap(), "2026-01-05T00:00");
        assert_eq!(clean_moment(Some(&json!("")), "fb").unwrap(), "fb");
        assert!(clean_moment(Some(&json!("ayer")), "x").is_err());
    }

    #[test]
    fn titles_from_content() {
        let base = Map::new();
        let mut data = Map::new();
        data.insert("contenido".into(), json!("## Compras\n- pan"));
        let note = clean(&base, &data).unwrap();
        assert_eq!(note["titulo"], "Compras");
    }

    #[test]
    fn snippets() {
        let s = snippet("<p>uno dos tres</p>", &["dos".into()], 240);
        assert_eq!(s, "uno dos tres");
    }
}
