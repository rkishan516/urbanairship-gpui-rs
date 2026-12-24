use std::{sync::Arc, time::Duration};

use airship_core::{Clock, Error, Result};
use futures::{SinkExt, StreamExt};
use rustls::{ClientConfig, RootCertStore, crypto::ring};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};
use url::Url;

use super::wire::{ClientMessage, Hello, ServerMessage};

/// Push payloads are limited to 4 KB, so anything near this size is not autopush.
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// A WebSocket that speaks autopush messages.
pub(super) struct Socket {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
    clock: Arc<dyn Clock>,
}

impl Socket {
    /// Neither connecting nor the hello has a time limit of its own.
    pub(super) async fn open(
        server: Url,
        uaid: Option<String>,
        clock: Arc<dyn Clock>,
    ) -> Result<(Self, Hello)> {
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let (stream, _) = connect_async_tls_with_config(
            server.as_str(),
            Some(limits),
            false,
            Some(Connector::Rustls(tls_config()?)),
        )
        .await
        .map_err(network_error)?;
        let mut socket = Self { stream, clock };
        socket.send(&ClientMessage::hello(uaid.as_deref())).await?;
        loop {
            if let ServerMessage::Hello(hello) = socket.receive().await? {
                return Ok((socket, hello));
            }
        }
    }

    pub(super) async fn send(&mut self, message: &ClientMessage<'_>) -> Result<()> {
        self.send_text(to_json(message)?).await
    }

    pub(super) async fn send_text(&mut self, text: String) -> Result<()> {
        tokio::select! {
            result = self.stream.send(Message::text(text)) => result.map_err(network_error),
            () = self.clock.sleep(WRITE_TIMEOUT) => Err(Error::Timeout),
        }
    }

    /// The next message. Unreadable ones are skipped. Fails once the connection is over.
    ///
    /// Safe to drop at any await point.
    pub(super) async fn receive(&mut self) -> Result<ServerMessage> {
        loop {
            let frame = match self.stream.next().await {
                Some(frame) => frame.map_err(network_error)?,
                None => return Err(closed()),
            };
            match frame {
                Message::Text(text) => match ServerMessage::parse(&text) {
                    Ok(message) => return Ok(message),
                    Err(error) => tracing::warn!(%error, "ignoring a malformed autopush message"),
                },
                Message::Close(_) => return Err(closed()),
                _ => {}
            }
        }
    }

    pub(super) async fn close(mut self) {
        tokio::select! {
            _ = self.stream.close(None) => {}
            () = self.clock.sleep(WRITE_TIMEOUT) => {}
        }
    }
}

/// Names the crypto provider, because the process may have more than one compiled in.
#[expect(
    deprecated,
    reason = "ring lacks post-quantum key exchange, but the alternative needs cmake to build"
)]
fn tls_config() -> Result<Arc<ClientConfig>> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(network_error)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

fn to_json(message: &impl Serialize) -> Result<String> {
    serde_json::to_string(message).map_err(|error| Error::InvalidValue(error.to_string()))
}

fn network_error(error: impl std::fmt::Display) -> Error {
    Error::Network(error.to_string())
}

fn closed() -> Error {
    Error::Network("the push service closed the connection".into())
}
