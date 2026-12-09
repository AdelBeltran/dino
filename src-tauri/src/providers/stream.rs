//! Lectura por líneas de respuestas en streaming (SSE y NDJSON) y envío con reintento corto.

use super::ProviderError;
use axum::body::Bytes;
use futures::{Stream, StreamExt};
use std::pin::Pin;
use std::time::Duration;

/// Si el servicio no manda nada en este tiempo, se corta (como el timeout de urlopen en Python).
const IDLE: Duration = Duration::from_secs(180);

pub struct Lines {
    inner: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
    buf: Vec<u8>,
    done: bool,
    on_error: ProviderError,
}

impl Lines {
    pub fn new(resp: reqwest::Response, on_error: ProviderError) -> Self {
        Self { inner: Box::pin(resp.bytes_stream()), buf: Vec::new(), done: false, on_error }
    }

    /// Siguiente línea sin el salto (y sin `\r`). `None` al terminar.
    pub async fn next(&mut self) -> Result<Option<String>, ProviderError> {
        loop {
            if let Some(pos) = self.buf.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
            }
            if self.done {
                if self.buf.is_empty() {
                    return Ok(None);
                }
                let rest = std::mem::take(&mut self.buf);
                return Ok(Some(String::from_utf8_lossy(&rest).trim_end_matches('\r').to_string()));
            }
            match tokio::time::timeout(IDLE, self.inner.next()).await {
                Err(_) => return Err(self.on_error.clone()),
                Ok(None) => self.done = true,
                Ok(Some(Err(_))) => return Err(self.on_error.clone()),
                Ok(Some(Ok(chunk))) => self.buf.extend_from_slice(&chunk),
            }
        }
    }
}

/// Contenido de una línea `data:` de SSE.
pub fn sse_data(line: &str) -> Option<&str> {
    line.strip_prefix("data:").map(|d| d.trim())
}

/// Envía la petición; reintenta una vez si el servicio responde 500/502/503/529 (caída breve).
/// Devuelve la respuesta tal cual (con el estado que sea) o el error de red ya traducido.
pub async fn send(build: impl Fn() -> reqwest::RequestBuilder, on_error: &ProviderError) -> Result<reqwest::Response, ProviderError> {
    let mut attempt = 0;
    loop {
        let resp = build().send().await.map_err(|e| {
            tracing::warn!("proveedor: {e}");
            on_error.clone()
        })?;
        let code = resp.status().as_u16();
        if attempt == 0 && matches!(code, 500 | 502 | 503 | 529) {
            attempt += 1;
            tokio::time::sleep(Duration::from_millis(1200)).await;
            continue;
        }
        return Ok(resp);
    }
}

/// Lee el cuerpo de un error (recortado) para registrarlo y clasificarlo.
pub async fn error_body(resp: reqwest::Response) -> String {
    let text = resp.text().await.unwrap_or_default();
    super::clip_chars(&text, 2000)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_lines() {
        assert_eq!(sse_data("data: {\"a\":1}"), Some("{\"a\":1}"));
        assert_eq!(sse_data("event: x"), None);
    }
}
