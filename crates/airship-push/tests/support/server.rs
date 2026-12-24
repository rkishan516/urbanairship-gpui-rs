//! An autopush server on the loopback interface that says only what the test tells it to.

use airship_push::{PushSubscription, crypto::EncryptedMessage};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};
use url::Url;

use super::{
    encrypt::{Sender, to_b64},
    soon,
};

pub struct FakeAutopush {
    listener: TcpListener,
    pub url: Url,
}

impl FakeAutopush {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        Self {
            listener,
            url: url.parse().unwrap(),
        }
    }

    pub async fn accept(&self) -> Peer {
        let (stream, _) = soon(self.listener.accept()).await.unwrap();
        Peer(soon(accept_async(stream)).await.unwrap())
    }

    /// Accepts a client that must say hello with `uaid`, and answers with `answer`.
    pub async fn greet(&self, uaid: Option<&str>, answer: &str) -> Peer {
        let mut peer = self.accept().await;
        let mut hello = json!({"messageType": "hello", "broadcasts": {}, "use_webpush": true});
        if let Some(uaid) = uaid {
            hello["uaid"] = uaid.into();
        }
        assert_eq!(peer.receive().await, hello);
        peer.send(json!({
            "messageType": "hello", "uaid": answer, "status": 200,
            "use_webpush": true, "broadcasts": {},
        }))
        .await;
        peer
    }
}

pub struct Peer(WebSocketStream<TcpStream>);

impl Peer {
    /// `None` once the client has gone.
    pub async fn try_receive(&mut self) -> Option<Value> {
        loop {
            match soon(self.0.next()).await? {
                Ok(Message::Text(text)) => return Some(serde_json::from_str(&text).unwrap()),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    pub async fn receive(&mut self) -> Value {
        self.try_receive().await.expect("the client hung up")
    }

    pub async fn send(&mut self, message: Value) {
        self.send_text(&message.to_string()).await;
    }

    pub async fn send_text(&mut self, text: &str) {
        self.0.send(Message::text(text)).await.unwrap();
    }

    pub async fn hang_up(mut self) {
        let _ = self.0.close(None).await;
    }

    /// Takes a register request for `key`, answers it, and returns the channel id.
    pub async fn register(&mut self, key: &str, endpoint: &str) -> String {
        let request = self.receive().await;
        let channel_id = request["channelID"].as_str().unwrap().to_owned();
        assert_eq!(
            request,
            json!({"messageType": "register", "channelID": channel_id, "key": key})
        );
        self.send(json!({
            "messageType": "register", "channelID": channel_id,
            "status": 200, "pushEndpoint": endpoint,
        }))
        .await;
        channel_id
    }

    /// Takes a register request and refuses it.
    pub async fn refuse_registration(&mut self, status: u16) -> String {
        let request = self.receive().await;
        assert_eq!(request["messageType"], "register");
        let channel_id = request["channelID"].as_str().unwrap().to_owned();
        self.send(json!({
            "messageType": "register", "channelID": channel_id, "status": status,
        }))
        .await;
        channel_id
    }

    /// Takes an unregister request and grants it.
    pub async fn expect_unregister(&mut self, channel_id: &str) {
        let request = json!({"messageType": "unregister", "channelID": channel_id, "code": 200});
        assert_eq!(self.receive().await, request);
        self.send(json!({
            "messageType": "unregister", "channelID": channel_id, "status": 200,
        }))
        .await;
    }

    pub async fn notify(
        &mut self,
        channel_id: &str,
        version: &str,
        to: &PushSubscription,
        text: &[u8],
    ) {
        let body = Sender::to_encoded(&to.p256dh, &to.auth).aes128gcm(text, 4096, 0);
        self.send(json!({
            "messageType": "notification", "channelID": channel_id, "version": version,
            "data": to_b64(body), "headers": {"encoding": "aes128gcm"},
        }))
        .await;
    }

    pub async fn notify_aesgcm(
        &mut self,
        channel_id: &str,
        version: &str,
        to: &PushSubscription,
        text: &[u8],
    ) {
        let sender = Sender::to_encoded(&to.p256dh, &to.auth);
        let EncryptedMessage::AesGcm {
            body,
            salt,
            sender_public_key,
            record_size,
        } = sender.aesgcm(text, 4096, 0)
        else {
            unreachable!()
        };
        self.send(json!({
            "messageType": "notification", "channelID": channel_id, "version": version,
            "data": to_b64(body),
            "headers": {
                "encoding": "aesgcm",
                "encryption": format!("salt={};rs={record_size}", to_b64(salt)),
                "crypto_key": format!("dh={}", to_b64(sender_public_key)),
            },
        }))
        .await;
    }

    pub async fn expect_ack(&mut self, channel_id: &str, version: &str, code: u16) {
        assert_eq!(
            self.receive().await,
            json!({
                "messageType": "ack",
                "updates": [{"channelID": channel_id, "version": version, "code": code}],
            })
        );
    }
}
