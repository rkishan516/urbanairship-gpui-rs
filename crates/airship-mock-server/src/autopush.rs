//! A push service speaking Mozilla's autopush WebSocket protocol, plus the endpoint that
//! application servers post messages to.

use crate::reply::{Rejection, Reply};
use crate::webpush::{MAX_BODY_BYTES, encode_key};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use tokio::sync::mpsc::UnboundedSender;
use uuid::Uuid;

/// Where application servers post messages: this prefix, then a token.
pub const PUSH_PATH: &str = "/_autopush/push/";

#[derive(Default)]
pub struct Autopush {
    /// By user agent id.
    agents: HashMap<String, Agent>,
    next_connection: u64,
}

#[derive(Default)]
struct Agent {
    /// By channel id.
    subscriptions: HashMap<String, Subscription>,
    /// Sent or waiting, but not acknowledged. Delivered again on the next connection.
    pending: Vec<Notification>,
    connection: Option<(u64, UnboundedSender<Value>)>,
}

struct Subscription {
    token: String,
    vapid_key: Option<String>,
}

struct Notification {
    channel_id: String,
    version: String,
    message: Value,
}

/// A message posted to a push endpoint.
pub struct Push<'a> {
    pub token: &'a str,
    pub ttl: Option<&'a str>,
    pub encoding: Option<&'a str>,
    /// The verified VAPID key that signed the request.
    pub vapid_key: Option<String>,
    pub body: &'a [u8],
}

#[derive(Deserialize)]
#[serde(tag = "messageType", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        uaid: Option<String>,
    },
    Register {
        #[serde(rename = "channelID")]
        channel_id: String,
        key: Option<String>,
    },
    Unregister {
        #[serde(rename = "channelID")]
        channel_id: String,
    },
    Ack {
        updates: Vec<Acknowledgement>,
    },
    Nack {
        version: String,
    },
    BroadcastSubscribe,
    Ping,
}

#[derive(Deserialize)]
pub struct Acknowledgement {
    #[serde(rename = "channelID")]
    channel_id: String,
    version: String,
}

/// One WebSocket, from accept to close.
pub struct Connection {
    id: u64,
    agent: Option<String>,
    outbox: UnboundedSender<Value>,
}

impl Autopush {
    pub fn connect(&mut self, outbox: UnboundedSender<Value>) -> Connection {
        self.next_connection += 1;
        Connection {
            id: self.next_connection,
            agent: None,
            outbox,
        }
    }

    pub fn disconnect(&mut self, connection: &Connection) {
        let agent = connection.agent.as_ref();
        if let Some(agent) = agent.and_then(|id| self.agents.get_mut(id))
            && agent.connection.as_ref().map(|(id, _)| *id) == Some(connection.id)
        {
            agent.connection = None;
        }
    }

    /// Handles one validated message. An error names a protocol violation and ends the connection.
    pub fn receive(
        &mut self,
        connection: &mut Connection,
        message: ClientMessage,
        base_url: &str,
    ) -> Result<(), String> {
        if let ClientMessage::Hello { uaid } = message {
            return self.hello(connection, uaid);
        }
        let agent = connection
            .agent
            .as_ref()
            .and_then(|id| self.agents.get_mut(id))
            .ok_or("the first message must be a hello")?;
        let answer = match message {
            ClientMessage::Register { channel_id, key } => {
                let subscription = agent
                    .subscriptions
                    .entry(channel_id.clone())
                    .or_insert_with(|| Subscription {
                        token: Uuid::new_v4().simple().to_string(),
                        vapid_key: key,
                    });
                json!({
                    "messageType": "register",
                    "channelID": channel_id,
                    "status": 200,
                    "pushEndpoint": format!("{base_url}{PUSH_PATH}{}", subscription.token),
                })
            }
            ClientMessage::Unregister { channel_id } => {
                agent.subscriptions.remove(&channel_id);
                agent.pending.retain(|item| item.channel_id != channel_id);
                json!({ "messageType": "unregister", "channelID": channel_id, "status": 200 })
            }
            ClientMessage::Ack { updates } => {
                for update in updates {
                    agent.pending.retain(|item| {
                        item.channel_id != update.channel_id || item.version != update.version
                    });
                }
                return Ok(());
            }
            ClientMessage::Nack { version } => {
                agent.pending.retain(|item| item.version != version);
                return Ok(());
            }
            ClientMessage::Ping => json!({}),
            ClientMessage::BroadcastSubscribe | ClientMessage::Hello { .. } => return Ok(()),
        };
        // A closed socket is noticed by its own loop.
        let _ = connection.outbox.send(answer);
        Ok(())
    }

    fn hello(&mut self, connection: &mut Connection, uaid: Option<String>) -> Result<(), String> {
        if connection.agent.is_some() {
            return Err("a second hello on one connection".into());
        }
        let uaid = uaid
            .filter(|uaid| self.agents.contains_key(uaid))
            .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        connection.agent = Some(uaid.clone());
        let _ = connection.outbox.send(json!({
            "messageType": "hello",
            "uaid": uaid,
            "status": 200,
            "use_webpush": true,
            "broadcasts": {},
        }));
        let agent = self.agents.entry(uaid).or_default();
        for notification in &agent.pending {
            let _ = connection.outbox.send(notification.message.clone());
        }
        agent.connection = Some((connection.id, connection.outbox.clone()));
        Ok(())
    }

    /// Accepts a message from an application server. Errors use the status a push service would.
    pub fn deliver(&mut self, push: Push, base_url: &str) -> Result<Reply, Rejection> {
        let found = self.agents.values_mut().find_map(|agent| {
            let (channel_id, subscription) = agent
                .subscriptions
                .iter()
                .find(|(_, subscription)| subscription.token == push.token)?;
            let found = (channel_id.clone(), subscription.vapid_key.clone());
            Some((found, agent))
        });
        let Some(((channel_id, expected_key), agent)) = found else {
            return Err(Rejection::expected(410, "no such subscription"));
        };
        if expected_key.is_some() && expected_key != push.vapid_key {
            let reason = "the subscription belongs to a different VAPID key";
            return Err(Rejection::violation(401, reason));
        }
        let Some(ttl) = push.ttl.and_then(|ttl| ttl.parse::<u64>().ok()) else {
            return Err(Rejection::violation(400, "missing or invalid TTL header"));
        };
        if push.encoding != Some("aes128gcm") {
            let reason = "Content-Encoding must be aes128gcm";
            return Err(Rejection::violation(400, reason));
        }
        if push.body.len() > MAX_BODY_BYTES {
            let reason = format!("the body is over {MAX_BODY_BYTES} bytes");
            return Err(Rejection::violation(413, reason));
        }

        let version = Uuid::new_v4().simple().to_string();
        let message = json!({
            "messageType": "notification",
            "channelID": channel_id,
            "version": version,
            "ttl": ttl,
            "data": encode_key(push.body),
            "headers": { "encoding": "aes128gcm" },
        });
        let online = agent
            .connection
            .as_ref()
            .is_some_and(|(_, outbox)| outbox.send(message.clone()).is_ok());
        if online || ttl > 0 {
            agent.pending.push(Notification {
                channel_id,
                version: version.clone(),
                message,
            });
        }
        let location = format!("{base_url}/_autopush/message/{version}");
        Ok(Reply::empty(201)
            .header("location", location)
            .header("ttl", ttl.to_string()))
    }
}
