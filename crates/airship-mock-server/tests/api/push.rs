//! Push from the application server to a decrypted message, over the built-in push service.

use crate::client::{TestClient, answer, registration};
use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit, Nonce};
use airship_mock_server::PushError;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use futures::{SinkExt, StreamExt};
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey, ecdh};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

const SUBSCRIPTION: &str = "7f0c3c1e-0d2b-4a62-9d1a-2f6f0f8f2a11";
const AUTH: [u8; 16] = [7; 16];

struct PushSocket(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl PushSocket {
    async fn open(client: &TestClient) -> Self {
        Self(connect_async(client.server.push_url()).await.unwrap().0)
    }

    async fn send(&mut self, message: Value) {
        self.0
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }

    async fn receive(&mut self) -> Value {
        match self.0.next().await.unwrap().unwrap() {
            Message::Text(text) => serde_json::from_str(&text).unwrap(),
            other => panic!("expected text, got {other:?}"),
        }
    }

    async fn ask(&mut self, message: Value) -> Value {
        self.send(message).await;
        self.receive().await
    }

    /// Returns the user agent id.
    async fn hello(&mut self, uaid: &str) -> String {
        let hello = json!({ "messageType": "hello", "uaid": uaid, "use_webpush": true });
        let answer = self.ask(hello).await;
        assert_eq!(answer["status"], 200);
        answer["uaid"].as_str().unwrap().into()
    }

    /// Returns the push endpoint.
    async fn register(&mut self, key: Option<String>) -> String {
        let mut register = json!({ "messageType": "register", "channelID": SUBSCRIPTION });
        if let Some(key) = key {
            register["key"] = key.into();
        }
        let answer = self.ask(register).await;
        assert_eq!(answer["status"], 200);
        answer["pushEndpoint"].as_str().unwrap().into()
    }
}

fn client_key() -> SecretKey {
    SecretKey::from_slice(&[9; 32]).unwrap()
}

/// Registers a channel whose subscription points at `endpoint`.
async fn subscribe_channel(client: &TestClient, endpoint: &str) -> String {
    let public = client_key().public_key().to_encoded_point(false);
    let mut body = registration(json!({ "opt_in": true, "push_address": endpoint }));
    body["channel"]["web"]["subscription"] =
        json!({ "p256dh": BASE64.encode(public), "auth": BASE64.encode(AUTH) });
    let (status, body) = client.post("/api/web-channels", body).await;
    assert_eq!(status, 201, "{body}");
    body["channel_id"].as_str().unwrap().into()
}

fn derive<const N: usize>(salt: &[u8], input: &[u8], info: &[u8]) -> [u8; N] {
    let mut output = [0; N];
    Hkdf::<Sha256>::new(Some(salt), input)
        .expand(info, &mut output)
        .unwrap();
    output
}

/// The receiving half of RFC 8291, for a message of one record.
fn decrypt(notification: &Value) -> Value {
    let body = BASE64
        .decode(notification["data"].as_str().unwrap())
        .unwrap();
    let (salt, rest) = body.split_at(16);
    let key_length = usize::from(rest[4]);
    let (server_public, sealed) = rest[5..].split_at(key_length);
    let client_key = client_key();
    let client_public = client_key.public_key().to_encoded_point(false);
    let shared = ecdh::diffie_hellman(
        client_key.to_nonzero_scalar(),
        PublicKey::from_sec1_bytes(server_public)
            .unwrap()
            .as_affine(),
    );
    let info = [b"WebPush: info\0", client_public.as_bytes(), server_public].concat();
    let input: [u8; 32] = derive(&AUTH, shared.raw_secret_bytes(), &info);
    let key: [u8; 16] = derive(salt, &input, b"Content-Encoding: aes128gcm\0");
    let nonce: [u8; 12] = derive(salt, &input, b"Content-Encoding: nonce\0");
    let mut opened = Aes128Gcm::new(&key.into())
        .decrypt(Nonce::from_slice(&nonce), sealed)
        .unwrap();
    assert_eq!(opened.pop(), Some(2), "the last record ends in a 2");
    serde_json::from_slice(&opened).unwrap()
}

#[tokio::test]
async fn a_push_travels_from_the_control_endpoint_to_the_subscriber() {
    let client = TestClient::start().await;
    let mut socket = PushSocket::open(&client).await;
    socket.hello("").await;
    let endpoint = socket
        .register(Some(client.server.vapid_public_key()))
        .await;
    let channel = subscribe_channel(&client, &endpoint).await;

    let url = format!("{}/_mock/push", client.server.url());
    let payload = json!({ "title": "Harbour closed", "body": "Storm until noon" });
    let (status, body) = answer(client.http.post(url).body(payload.to_string())).await;
    assert_eq!((status, &body["sent_to"]), (200, &json!([channel])));

    let notification = socket.receive().await;
    assert_eq!(notification["messageType"], "notification");
    assert_eq!(notification["channelID"], SUBSCRIPTION);
    assert_eq!(notification["headers"], json!({ "encoding": "aes128gcm" }));
    let shown = decrypt(&notification);
    assert_eq!(shown["title"], "Harbour closed");
    assert_eq!(shown["channel_id"], channel.as_str());
    assert!(shown["send_id"].is_string());
    client.assert_no_violations();
}

#[tokio::test]
async fn an_unacknowledged_push_is_repeated_after_reconnecting() {
    let client = TestClient::start().await;
    let mut socket = PushSocket::open(&client).await;
    let uaid = socket.hello("").await;
    let endpoint = socket.register(None).await;
    let channel = subscribe_channel(&client, &endpoint).await;
    let push = |id: &str| client.server.send_push(&channel, json!({ "send_id": id }));

    push("one").await.unwrap();
    let first = socket.receive().await;
    drop(socket);
    push("two").await.unwrap();

    let mut socket = PushSocket::open(&client).await;
    assert_eq!(socket.hello(&uaid).await, uaid);
    assert_eq!(socket.receive().await, first);
    let second = socket.receive().await;
    assert_eq!(decrypt(&second)["send_id"], "two");
    let updates: Vec<Value> = [&first, &second]
        .iter()
        .map(|message| json!({ "channelID": message["channelID"], "version": message["version"] }))
        .collect();
    socket
        .send(json!({ "messageType": "ack", "updates": updates }))
        .await;
    assert_eq!(socket.ask(json!({})).await, json!({}));
    drop(socket);

    let mut socket = PushSocket::open(&client).await;
    socket.hello(&uaid).await;
    assert_eq!(socket.ask(json!({})).await, json!({}), "nothing is left");
    client.assert_no_violations();
}

#[tokio::test]
async fn a_subscription_is_bound_to_its_key_and_ends_when_unregistered() {
    let client = TestClient::start().await;
    let mut socket = PushSocket::open(&client).await;
    let uaid = socket.hello("").await;
    let endpoint = socket.register(Some("another-key".into())).await;
    let channel = subscribe_channel(&client, &endpoint).await;

    let refused = client.server.send_push(&channel, json!({})).await;
    assert_eq!(refused, Err(PushError::Refused(401)));
    assert_eq!(client.server.violations().len(), 1);
    client.server.clear_violations();

    let unregister = json!({ "messageType": "unregister", "channelID": SUBSCRIPTION });
    assert_eq!(socket.ask(unregister).await["status"], 200);
    let gone = client.server.send_push(&channel, json!({})).await;
    assert_eq!(gone, Err(PushError::Refused(410)));
    assert!(!uaid.is_empty());
    client.assert_no_violations();
}

#[tokio::test]
async fn pushing_to_nobody_is_an_error() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let url = format!("{}/_mock/push", client.server.url());

    assert_eq!(
        client.server.send_push(&channel, json!({})).await,
        Err(PushError::NotSubscribed(channel))
    );
    assert_eq!(answer(client.http.post(&url).body("{}")).await.0, 409);
    assert_eq!(answer(client.http.post(&url).body("{")).await.0, 400);
}

#[tokio::test]
async fn a_malformed_autopush_message_closes_the_socket() {
    let client = TestClient::start().await;
    let mut early = PushSocket::open(&client).await;
    early
        .send(json!({ "messageType": "register", "channelID": SUBSCRIPTION }))
        .await;
    assert!(matches!(early.0.next().await, Some(Ok(Message::Close(_)))));

    let mut odd = PushSocket::open(&client).await;
    odd.send(json!({ "messageType": "hello", "use_webpush": true, "mood": 1 }))
        .await;
    assert!(matches!(odd.0.next().await, Some(Ok(Message::Close(_)))));

    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            "the first message must be a hello",
            "body: unknown member \"mood\""
        ]
    );
}
