//! `buscar_internet`: DuckDuckGo (HTML y lite) y Mojeek por scraping, y el índice de Google
//! a través de Gemini (grounding) cuando hay clave de Gemini.

use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::{json, Value};
use std::time::Duration;

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone)]
pub struct Row {
    pub title: String,
    pub href: String,
    pub body: String,
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn take(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// DuckDuckGo no acepta site: con una ruta. La página sí existe: se busca por el dominio.
pub fn search_variants(query: &str) -> Vec<String> {
    static SITE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)site:(\S+)").unwrap());
    static URL: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)https?://\S+").unwrap());
    static SCHEME: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^https?://").unwrap());
    static SITE_ANY: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)site:\S+").unwrap());
    static SITE_PATH: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)site:\S+/").unwrap());
    static URL_PATH: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)https?://\S+/\S+").unwrap());

    let raw = take(&squash(query), 240);
    let add = |text: &str, found: &mut Vec<String>| {
        let clean = take(&squash(text), 240);
        if clean.chars().count() >= 2 && !found.iter().any(|f| f.to_lowercase() == clean.to_lowercase()) {
            found.push(clean);
        }
    };
    let host_of = |token: &str| -> String {
        let t = SCHEME.replace(token, "");
        t.split('/').next().unwrap_or("").trim().to_string()
    };
    let loosened = SITE
        .replace_all(&raw, |c: &regex::Captures| {
            let h = host_of(&c[1]);
            if h.is_empty() { String::new() } else { format!("site:{h}") }
        })
        .into_owned();
    let loosened = URL
        .replace_all(&loosened, |c: &regex::Captures| {
            let h = host_of(&c[0]);
            if h.is_empty() { String::new() } else { format!("site:{h}") }
        })
        .into_owned();
    let bare = SITE_ANY.replace_all(&loosened, " ").into_owned();
    let has_path = SITE_PATH.is_match(&raw) || URL_PATH.is_match(&raw);
    let mut found = Vec::new();
    if has_path {
        add(&loosened, &mut found);
    } else {
        add(&raw, &mut found);
    }
    add(&bare, &mut found);
    found
}

fn search_queries(query: &str) -> Vec<String> {
    let mut found = search_variants(query);
    if found.is_empty() {
        return found;
    }
    let words: Vec<&str> = found[0].split_whitespace().collect();
    if words.len() > 8 {
        let short = words[..8].join(" ");
        if !found.iter().any(|f| f.to_lowercase() == short.to_lowercase()) {
            found.push(short);
        }
    }
    found
}

// ---------------------------------------------------------------- buscadores

fn clean_ddg_href(href: &str) -> String {
    let href = href.trim();
    let full = if href.starts_with("//") { format!("https:{href}") } else { href.to_string() };
    if let Some(pos) = full.find("uddg=") {
        let rest = &full[pos + 5..];
        let enc = rest.split('&').next().unwrap_or("");
        if let Ok(dec) = urlencoding::decode(enc) {
            return dec.into_owned();
        }
    }
    full
}

fn usable(href: &str) -> bool {
    (href.starts_with("http://") || href.starts_with("https://")) && !href.contains("duckduckgo.com/y.js") && !href.contains("duckduckgo.com/l/?")
}

fn text_of(el: scraper::ElementRef) -> String {
    squash(&el.text().collect::<String>())
}

fn parse_ddg_html(html: &str) -> Vec<Row> {
    static RESULT: Lazy<Selector> = Lazy::new(|| Selector::parse("div.result").unwrap());
    static TITLE: Lazy<Selector> = Lazy::new(|| Selector::parse("a.result__a").unwrap());
    static SNIPPET: Lazy<Selector> = Lazy::new(|| Selector::parse(".result__snippet").unwrap());
    let doc = Html::parse_document(html);
    let mut rows = Vec::new();
    for res in doc.select(&RESULT) {
        let classes = res.value().attr("class").unwrap_or("");
        if classes.contains("result--ad") {
            continue;
        }
        let Some(a) = res.select(&TITLE).next() else { continue };
        let href = clean_ddg_href(a.value().attr("href").unwrap_or(""));
        if !usable(&href) {
            continue;
        }
        let body = res.select(&SNIPPET).next().map(text_of).unwrap_or_default();
        rows.push(Row { title: text_of(a), href, body });
        if rows.len() >= 5 {
            break;
        }
    }
    rows
}

fn parse_ddg_lite(html: &str) -> Vec<Row> {
    static LINK: Lazy<Selector> = Lazy::new(|| Selector::parse("a.result-link").unwrap());
    static SNIPPET: Lazy<Selector> = Lazy::new(|| Selector::parse("td.result-snippet").unwrap());
    let doc = Html::parse_document(html);
    let snippets: Vec<String> = doc.select(&SNIPPET).map(text_of).collect();
    let mut rows = Vec::new();
    for (i, a) in doc.select(&LINK).enumerate() {
        let href = clean_ddg_href(a.value().attr("href").unwrap_or(""));
        if !usable(&href) {
            continue;
        }
        rows.push(Row { title: text_of(a), href, body: snippets.get(i).cloned().unwrap_or_default() });
        if rows.len() >= 5 {
            break;
        }
    }
    rows
}

fn parse_mojeek(html: &str) -> Vec<Row> {
    static ITEM: Lazy<Selector> = Lazy::new(|| Selector::parse("ul.results-standard > li").unwrap());
    static TITLE: Lazy<Selector> = Lazy::new(|| Selector::parse("a.title").unwrap());
    static SNIPPET: Lazy<Selector> = Lazy::new(|| Selector::parse("p.s").unwrap());
    let doc = Html::parse_document(html);
    let mut rows = Vec::new();
    for li in doc.select(&ITEM) {
        let Some(a) = li.select(&TITLE).next() else { continue };
        let href = a.value().attr("href").unwrap_or("").trim().to_string();
        if !usable(&href) {
            continue;
        }
        let body = li.select(&SNIPPET).next().map(text_of).unwrap_or_default();
        rows.push(Row { title: text_of(a), href, body });
        if rows.len() >= 5 {
            break;
        }
    }
    rows
}

#[derive(Clone, Copy)]
enum Backend {
    DdgHtml,
    DdgLite,
    Mojeek,
}

const BACKENDS: [Backend; 3] = [Backend::DdgHtml, Backend::DdgLite, Backend::Mojeek];

async fn backend_rows(query: &str, backend: Backend) -> Vec<Row> {
    let http = crate::state::global().http();
    let req = match backend {
        Backend::DdgHtml => http.post("https://html.duckduckgo.com/html/").form(&[("q", query), ("kl", "es-es")]),
        Backend::DdgLite => http.post("https://lite.duckduckgo.com/lite/").form(&[("q", query), ("kl", "es-es")]),
        Backend::Mojeek => http.get("https://www.mojeek.com/search").query(&[("q", query), ("lb", "es")]),
    };
    let resp = req
        .header(reqwest::header::USER_AGENT, BROWSER_UA)
        .header(reqwest::header::ACCEPT_LANGUAGE, "es-ES,es;q=0.9,en;q=0.6")
        .timeout(Duration::from_secs(7))
        .send()
        .await;
    let html = match resp {
        Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
        _ => return Vec::new(),
    };
    match backend {
        Backend::DdgHtml => parse_ddg_html(&html),
        Backend::DdgLite => parse_ddg_lite(&html),
        Backend::Mojeek => parse_mojeek(&html),
    }
}

/// Resultados del índice de Google a través de Gemini (grounding con google_search).
async fn gemini_rows(query: &str) -> Vec<Row> {
    let key = crate::settings::read_keys().gemini;
    if key.is_empty() {
        return Vec::new();
    }
    let model = crate::settings::chat_model("gemini");
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let body = json!({
        "contents": [{"role": "user", "parts": [{"text": query}]}],
        "tools": [{"google_search": {}}],
        "generationConfig": {"temperature": 0.1}
    });
    let resp = crate::state::global().http().post(url).header("x-goog-api-key", key).json(&body).send().await;
    let data: Value = match resp {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or(Value::Null),
        Ok(r) => {
            tracing::warn!("buscar google: http {}", r.status());
            return Vec::new();
        }
        Err(e) => {
            tracing::warn!("buscar google: {e}");
            return Vec::new();
        }
    };
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for cand in data["candidates"].as_array().into_iter().flatten() {
        for chunk in cand["groundingMetadata"]["groundingChunks"].as_array().into_iter().flatten() {
            let href = chunk["web"]["uri"].as_str().unwrap_or("").trim().to_string();
            let title = chunk["web"]["title"].as_str().unwrap_or("").trim().to_string();
            if href.is_empty() || !seen.insert(href.clone()) {
                continue;
            }
            rows.push(Row { title: if title.is_empty() { href.clone() } else { title }, href, body: String::new() });
            if rows.len() >= 5 {
                return rows;
            }
        }
    }
    rows
}

async fn find_rows(variants: &[String]) -> Option<(Vec<Row>, String)> {
    for consulta in variants {
        for backend in BACKENDS {
            let rows = backend_rows(consulta, backend).await;
            if !rows.is_empty() {
                return Some((rows, consulta.clone()));
            }
        }
        let rows = tokio::time::timeout(Duration::from_secs(12), gemini_rows(consulta)).await.unwrap_or_default();
        if !rows.is_empty() {
            return Some((rows, consulta.clone()));
        }
    }
    None
}

/// Busca en internet. Devuelve el mismo dict que la versión Python.
pub async fn search_web(query: &str) -> Value {
    let variants = search_queries(query);
    if variants.is_empty() {
        return json!({"ok": false, "error": "La búsqueda llegó vacía.", "resultados": []});
    }
    let clean = variants[0].clone();
    let found = match tokio::time::timeout(Duration::from_secs(28), find_rows(&variants)).await {
        Err(_) => {
            return json!({
                "ok": false,
                "error": "La búsqueda tardó demasiado. Vuelve a intentar con menos palabras.",
                "consulta": clean,
                "resultados": [],
            })
        }
        Ok(None) => {
            return json!({
                "ok": false,
                "error": "Ningún buscador devolvió páginas. Llama buscar_internet otra vez con menos palabras.",
                "consulta": clean,
                "resultados": [],
            })
        }
        Ok(Some(f)) => f,
    };
    let (rows, used) = found;
    let mut results = Vec::new();
    let mut lines = Vec::new();
    for row in rows {
        let title = row.title.trim();
        let href = row.href.trim();
        let body = row.body.trim();
        if href.is_empty() {
            continue;
        }
        results.push(json!({"titulo": take(title, 180), "url": take(href, 1800), "resumen": take(body, 400)}));
        let label = (if title.is_empty() { href } else { title }).replace(['[', ']'], "").replace('\n', " ");
        lines.push(format!("- [{}]({href})", label.trim()));
        if !body.is_empty() {
            lines.push(format!("  {body}"));
        }
    }
    if results.is_empty() {
        return json!({"ok": false, "error": "La búsqueda no devolvió resultados.", "consulta": clean, "resultados": []});
    }
    json!({
        "ok": true,
        "consulta": used,
        "resultados": results,
        "texto": take(&lines.join("\n"), 4000),
        "aviso": "Estos resultados sí existen y ya se muestran en el chat. Díselos. No digas que no se encontraron.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants() {
        assert_eq!(search_variants("  clima   bogotá "), vec!["clima bogotá".to_string()]);
        let v = search_variants("precio site:https://ejemplo.com/tienda/x");
        assert_eq!(v, vec!["precio site:ejemplo.com".to_string(), "precio".to_string()]);
        let v = search_variants("lee https://ejemplo.com/a/b");
        assert_eq!(v[0], "lee site:ejemplo.com");
        assert!(search_variants("x").is_empty());
    }

    #[test]
    fn ddg_parsing() {
        let html = r#"<div class="result results_links"><h2><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fejemplo.com%2Fa&rut=1">Ejemplo</a></h2>
        <a class="result__snippet">Un resumen</a></div>
        <div class="result result--ad"><a class="result__a" href="https://duckduckgo.com/y.js?ad">Ad</a></div>"#;
        let rows = parse_ddg_html(html);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].href, "https://ejemplo.com/a");
        assert_eq!(rows[0].body, "Un resumen");
    }
}
