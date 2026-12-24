//! Messages of the autopush WebSocket protocol. Each is one JSON text frame.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    base64url,
    crypto::{DecryptError, EncryptedMessage},
};

/// What became of a notification. The server drops its copy whatever the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AckCode {
    Delivered = 100,
    DecryptionFailed = 101,
    NotDelivered = 102,
}

const UNREGISTERED_BY_USER: u16 = 200;

#[derive(Debug, Serialize)]
#[serde(tag = "messageType", rename_all = "snake_case")]
pub(super) enum ClientMessage<'a> {
    Hello {
        #[serde(skip_serializing_if = "Option::is_none")]
        uaid: Option<&'a str>,
        broadcasts: HashMap<String, String>,
        use_webpush: bool,
    },
    Register {
        #[serde(rename = "channelID")]
        channel_id: &'a str,
        key: &'a str,
    },
    Unregister {
        #[serde(rename = "channelID")]
        channel_id: &'a str,
        code: u16,
    },
    Ack {
        updates: [Ack<'a>; 1],
    },
}

#[derive(Debug, Serialize)]
pub(super) struct Ack<'a> {
    #[serde(rename = "channelID")]
    channel_id: &'a str,
    version: &'a str,
    code: u16,
}

pub(super) const PING: &str = "{}";

impl<'a> ClientMessage<'a> {
    pub(super) fn hello(uaid: Option<&'a str>) -> Self {
        Self::Hello {
            uaid,
            broadcasts: HashMap::new(),
            use_webpush: true,
        }
    }

    pub(super) fn unregister(channel_id: &'a str) -> Self {
        Self::Unregister {
            channel_id,
            code: UNREGISTERED_BY_USER,
        }
    }

    pub(super) fn ack(delivery: &'a Delivery, code: AckCode) -> Self {
        Self::Ack {
            updates: [Ack {
                channel_id: &delivery.channel_id,
                version: &delivery.version,
                code: code as u16,
            }],
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum ServerMessage {
    Hello(Hello),
    Register(Registered),
    Unregister(Unregistered),
    Notification(Notification),
    /// Pings, broadcasts, and anything added to the protocol since.
    Other,
}

#[derive(Debug, PartialEq, Deserialize)]
pub(super) struct Hello {
    pub(super) uaid: Option<String>,
    pub(super) status: u16,
}

#[derive(Debug, PartialEq, Deserialize)]
pub(super) struct Registered {
    #[serde(rename = "channelID")]
    pub(super) channel_id: String,
    pub(super) status: u16,
    #[serde(rename = "pushEndpoint")]
    pub(super) endpoint: Option<String>,
}

#[derive(Debug, PartialEq, Deserialize)]
pub(super) struct Unregistered {
    #[serde(rename = "channelID")]
    pub(super) channel_id: String,
    pub(super) status: u16,
}

/// Names one message, and is all an acknowledgement needs.
#[derive(Debug, PartialEq, Deserialize)]
pub(super) struct Delivery {
    #[serde(rename = "channelID")]
    pub(super) channel_id: String,
    pub(super) version: String,
}

#[derive(Debug, PartialEq, Deserialize)]
pub(super) struct Notification {
    #[serde(flatten)]
    pub(super) delivery: Delivery,
    #[serde(default)]
    data: Value,
    #[serde(default)]
    headers: Value,
}

impl ServerMessage {
    pub(super) fn parse(text: &str) -> serde_json::Result<Self> {
        let message: Value = serde_json::from_str(text)?;
        let kind = message.get("messageType").and_then(Value::as_str);
        Ok(match kind {
            Some("hello") => Self::Hello(serde_json::from_value(message)?),
            Some("register") => Self::Register(serde_json::from_value(message)?),
            Some("unregister") => Self::Unregister(serde_json::from_value(message)?),
            Some("notification") => Self::Notification(serde_json::from_value(message)?),
            _ => Self::Other,
        })
    }
}

impl Notification {
    /// `None` for a message without a payload.
    pub(super) fn encrypted(&self) -> Result<Option<EncryptedMessage>, DecryptError> {
        if self.data.is_null() {
            return Ok(None);
        }
        let body = self
            .data
            .as_str()
            .and_then(base64url::decode)
            .ok_or(DecryptError::InvalidParameters)?;
        let header = |name: &str| {
            self.headers.as_object()?.iter().find_map(|(key, value)| {
                key.replace('-', "_")
                    .eq_ignore_ascii_case(name)
                    .then(|| value.as_str())?
            })
        };
        EncryptedMessage::from_headers(
            header("encoding").ok_or(DecryptError::UnsupportedEncoding)?,
            header("encryption"),
            header("crypto_key"),
            body,
        )
        .map(Some)
    }
}
