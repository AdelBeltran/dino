//! Conexiones de la llamada: el socket del navegador (`Client`) y el socket hacia la nube (`connect`).

use anyhow::{Context, Result};
use axum::extract::ws::{Message, WebSocket};
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use tokio_util::sync::CancellationToken;

/// Lado del navegador: los envíos van por una cola para no bloquear a nadie.
#[derive(Clone)]
pub struct Client {
    tx: mpsc::UnboundedSender<Message>,
    /// Se cancela cuando el navegador cuelga o el socket falla.
    pub hung: CancellationToken,
}

impl Client {
    pub fn new(mut sink: SplitSink<WebSocket, Message>) -> (Self, JoinHandle<()>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
        let hung = CancellationToken::new();
        let flag = hung.clone();
        let writer = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                let closing = matches!(msg, Message::Close(_));
                if sink.send(msg).await.is_err() {
                    flag.cancel();
                    break;
                }
                if closing {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        (Self { tx, hung }, writer)
    }

    pub fn json(&self, value: Value) {
        if self.hung.is_cancelled() {
            return;
        }
        if self.tx.send(Message::Text(value.to_string().into())).is_err() {
            self.hung.cancel();
        }
    }

    pub fn bytes(&self, data: Vec<u8>) {
        if self.hung.is_cancelled() || data.is_empty() {
            return;
        }
        if self.tx.send(Message::Binary(data.into())).is_err() {
            self.hung.cancel();
        }
    }

    pub fn close(&self) {
        let _ = self.tx.send(Message::Close(None));
    }
}

/// Lo que llega del navegador.
pub enum In {
    Audio(Vec<u8>),
    Json(Value),
    Closed,
}

pub async fn recv(stream: &mut SplitStream<WebSocket>) -> In {
    loop {
        match stream.next().await {
            None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return In::Closed,
            Some(Ok(Message::Binary(b))) => {
                if !b.is_empty() {
                    return In::Audio(b.to_vec());
                }
            }
            Some(Ok(Message::Text(t))) => {
                if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(t.as_str()) {
                    return In::Json(v);
                }
            }
            Some(Ok(_)) => {}
        }
    }
}

pub fn tipo(v: &Value) -> &str {
    v.get("tipo").and_then(Value::as_str).unwrap_or("")
}

pub type Upstream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

#[allow(deprecated)]
fn tls() -> Result<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// Abre un websocket seguro hacia la nube (Gemini Live / OpenAI Realtime).
pub async fn connect(url: &str, headers: &[(&str, String)]) -> Result<Upstream> {
    let mut request = url.into_client_request().context("dirección de la llamada inválida")?;
    for (name, value) in headers {
        let name = tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_bytes()).context("cabecera inválida")?;
        request.headers_mut().insert(name, HeaderValue::from_str(value).context("cabecera inválida")?);
    }
    let mut config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
    config.max_message_size = Some(16 * 1024 * 1024);
    config.max_frame_size = Some(16 * 1024 * 1024);
    let fut = tokio_tungstenite::connect_async_tls_with_config(request, Some(config), false, Some(Connector::Rustls(tls()?)));
    let (ws, _resp) = tokio::time::timeout(Duration::from_secs(20), fut)
        .await
        .context("la conexión tardó demasiado")??;
    Ok(ws)
}

/// Texto de un mensaje de la nube (Gemini manda JSON en tramas binarias).
pub fn upstream_json(msg: &tokio_tungstenite::tungstenite::Message) -> Option<Value> {
    use tokio_tungstenite::tungstenite::Message as M;
    match msg {
        M::Text(t) => serde_json::from_str(t.as_str()).ok(),
        M::Binary(b) => serde_json::from_slice(b).ok(),
        _ => None,
    }
}

/// Cola de salida hacia la nube: un solo escritor, el orden se respeta.
pub fn upstream_writer(
    mut sink: SplitSink<Upstream, tokio_tungstenite::tungstenite::Message>,
) -> (mpsc::UnboundedSender<String>, JoinHandle<()>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let task = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(tokio_tungstenite::tungstenite::Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });
    (tx, task)
}
