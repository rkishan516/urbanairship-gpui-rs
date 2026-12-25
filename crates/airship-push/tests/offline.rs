//! What becomes of a push that is sent while the app does not run.

#![allow(clippy::unwrap_used)]

mod support;

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use airship_core::{
    MemoryStorage,
    testing::{harness_with, test_config},
};
use airship_mock_server::MockServer;
use airship_push::{AutopushTransport, PushManager, PushSubscription};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use serde_json::{Value, json};
use support::{
    encrypt::{Sender, to_b64},
    next, soon,
};
use tokio::{
    io::{AsyncWriteExt, copy, sink},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use url::Url;

/// The line between the app and the mock's push service. It tells when the service has hung up
/// too, because until then the service takes the app for connected.
struct Line {
    server: Url,
    hung_up: mpsc::UnboundedReceiver<()>,
}

impl Line {
    async fn to(mock: &MockServer) -> Self {
        let mut server: Url = mock.push_url().parse().unwrap();
        let far_end = server.socket_addrs(|| None).unwrap()[0];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        server.set_port(Some(port)).unwrap();
        let (hang_ups, hung_up) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut app, _)) = listener.accept().await {
                let mut service = TcpStream::connect(far_end).await.unwrap();
                let (mut from_app, mut to_app) = app.split();
                let (mut from_service, mut to_service) = service.split();
                let there = async {
                    let _ = copy(&mut from_app, &mut to_service).await;
                    let _ = to_service.shutdown().await;
                };
                let back = async {
                    let _ = copy(&mut from_service, &mut to_app).await;
                    // The app may be gone first.
                    let _ = copy(&mut from_service, &mut sink()).await;
                };
                tokio::join!(there, back);
                let _ = hang_ups.send(());
            }
        });
        Self { server, hung_up }
    }
}

/// The app's own server, which decides how long the push service keeps a message.
struct AppServer(SigningKey);

impl AppServer {
    fn new() -> Self {
        Self(SigningKey::from_slice(&[7; 32]).unwrap())
    }

    fn vapid_public_key(&self) -> String {
        to_b64(self.0.verifying_key().to_encoded_point(false))
    }

    async fn send(&self, to: &PushSubscription, send_id: &str, ttl_seconds: u32) {
        let payload = json!({ "channel_id": "c", "send_id": send_id, "body": "Hi" }).to_string();
        let body = Sender::to_encoded(&to.p256dh, &to.auth).aes128gcm(payload.as_bytes(), 4096, 0);
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let request = http
            .post(&to.endpoint)
            .header("TTL", ttl_seconds)
            .header("Content-Encoding", "aes128gcm")
            .header("Authorization", self.authorization(&to.endpoint))
            .body(body);
        assert_eq!(soon(request.send()).await.unwrap().status(), 201);
    }

    fn authorization(&self, endpoint: &str) -> String {
        let endpoint: Url = endpoint.parse().unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let encode = |part: Value| to_b64(part.to_string());
        let header = encode(json!({ "typ": "JWT", "alg": "ES256" }));
        let claims = encode(json!({
            "aud": endpoint.origin().ascii_serialization(),
            "exp": now.as_secs() + 60 * 60,
            "sub": "mailto:push@example.com",
        }));
        let signed = format!("{header}.{claims}");
        let signature: Signature = self.0.sign(signed.as_bytes());
        let signature = to_b64(signature.to_bytes());
        format!(
            "vapid t={signed}.{signature}, k={}",
            self.vapid_public_key()
        )
    }
}

fn start(line: &Line, app_server: &AppServer, storage: &MemoryStorage) -> PushManager {
    let config = test_config().vapid_public_key(app_server.vapid_public_key());
    let core = harness_with(config, storage.clone()).context;
    let transport = AutopushTransport::new(&core, line.server.clone()).unwrap();
    PushManager::new(&core, Arc::new(transport)).unwrap()
}

#[tokio::test]
async fn a_push_waits_for_the_next_run_as_long_as_its_time_to_live() {
    let mock = MockServer::start().await.unwrap();
    let mut line = Line::to(&mock).await;
    let app_server = AppServer::new();
    let storage = MemoryStorage::default();

    let push = start(&line, &app_server, &storage);
    let subscription = soon(push.opt_in()).await.unwrap();
    push.close();
    soon(line.hung_up.recv()).await.unwrap();

    app_server.send(&subscription, "over at once", 0).await;
    app_server
        .send(&subscription, "good for an hour", 3600)
        .await;

    let push = start(&line, &app_server, &storage);
    let mut messages = push.messages();
    assert_eq!(next(&mut messages).await.push_id, "good for an hour");

    // With the app connected, no time to live is too short.
    app_server.send(&subscription, "right now", 0).await;
    assert_eq!(next(&mut messages).await.push_id, "right now");
    assert_eq!(mock.violations(), []);
}
