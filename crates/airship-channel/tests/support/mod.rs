#![allow(dead_code)]

use std::sync::Arc;

use airship_channel::{AirshipIdentity, PushSubscription};
use airship_core::{
    ConfigBuilder, HttpRequest, HttpResponse, MemoryStorage, Method, Result, Storage,
    testing::{TestHarness, harness_with, json_body, json_response, test_config},
};
use parking_lot::Mutex;
use serde_json::{Value, json};

type Answer = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse> + Send + Sync>;

pub const CREATE: &str = "/api/web-channels";
pub const CHANNEL_EDITS: &str = "/api/channels/sdk/batch/";
pub const IDENTIFY: &str = "/api/contacts/identify/v2_web";

/// An app session against a server that accepts everything unless told otherwise.
///
/// Resolving gives the contact `anon`, identifying `ann` gives `contact-ann`, and a reset gives
/// `fresh`.
pub struct Session {
    pub harness: TestHarness,
    pub identity: AirshipIdentity,
    overrides: Arc<Mutex<Vec<(String, Answer)>>>,
}

impl Session {
    pub fn new() -> Self {
        Self::with(test_config(), MemoryStorage::default())
    }

    pub fn with(config: ConfigBuilder, storage: MemoryStorage) -> Self {
        Self::from_harness(harness_with(config, storage))
    }

    pub fn from_harness(harness: TestHarness) -> Self {
        let overrides: Arc<Mutex<Vec<(String, Answer)>>> = Arc::default();
        let special = overrides.clone();
        harness.transport.set_handler(move |request| {
            for (path, answer) in special.lock().iter() {
                if request.url.contains(path) {
                    return answer(request);
                }
            }
            default_answer(request)
        });
        let identity = AirshipIdentity::start(harness.context.clone()).expect("starts");
        Self {
            harness,
            identity,
            overrides,
        }
    }

    pub async fn with_channel() -> Self {
        let session = Self::new();
        session.identity.channel.create().await.expect("a channel");
        settle().await;
        session.harness.transport.clear();
        session
    }

    /// Ends this session and starts another one with the same storage and time.
    pub async fn restart(self) -> Self {
        self.restart_with(test_config()).await
    }

    pub async fn restart_with(self, config: ConfigBuilder) -> Self {
        let Self {
            harness, identity, ..
        } = self;
        drop(identity);
        settle().await;
        let next = harness_with(config, harness.storage.clone());
        next.clock.advance(std::time::Duration::from_millis(
            (harness.context.clock.now_ms() - next.context.clock.now_ms()) as u64,
        ));
        Self::from_harness(next)
    }

    /// Answers requests to `path` this way until [`Session::recover`].
    pub fn answer(&self, path: &str, status: u16, body: Value) {
        self.answer_with(path, move |_| json_response(status, body.clone()));
    }

    pub fn answer_with(
        &self,
        path: &str,
        answer: impl Fn(&HttpRequest) -> Result<HttpResponse> + Send + Sync + 'static,
    ) {
        self.overrides
            .lock()
            .insert(0, (path.to_owned(), Box::new(answer)));
    }

    pub fn recover(&self) {
        self.overrides.lock().clear();
    }

    pub fn sent(&self, path: &str) -> Vec<HttpRequest> {
        self.harness.transport.requests_to(path)
    }

    pub fn bodies(&self, path: &str) -> Vec<Value> {
        self.sent(path).iter().map(json_body).collect()
    }

    /// Every request so far as `METHOD path`.
    pub fn trace(&self) -> Vec<String> {
        let requests = self.harness.transport.requests();
        requests.iter().map(describe).collect()
    }

    pub fn stored(&self, key: &str) -> Value {
        self.harness
            .storage
            .get(key)
            .expect("storage works")
            .unwrap_or_default()
    }

    pub async fn pass(&self, seconds: u64) {
        self.pass_ms(seconds * 1000).await;
    }

    pub async fn pass_ms(&self, milliseconds: u64) {
        settle().await;
        self.harness
            .clock
            .advance(std::time::Duration::from_millis(milliseconds));
        settle().await;
    }
}

fn describe(request: &HttpRequest) -> String {
    let path = request.url.split(".com").last().unwrap_or_default();
    let method = match request.method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        _ => "OTHER",
    };
    if path == IDENTIFY {
        let action = json_body(request)["action"]["type"].clone();
        return action.as_str().unwrap_or("unknown").to_owned();
    }
    format!("{method} {path}")
}

fn default_answer(request: &HttpRequest) -> Result<HttpResponse> {
    let body = json_body(request);
    let body = if request.url.ends_with(CREATE) {
        json!({ "ok": true, "channel_id": "channel-1" })
    } else if request.url.ends_with(IDENTIFY) {
        let action = &body["action"];
        match action["type"].as_str() {
            Some("identify") => {
                let name = action["named_user_id"].as_str().unwrap_or_default();
                contact(&format!("contact-{name}"), false)
            }
            Some("reset") => contact("fresh", true),
            _ => contact("anon", true),
        }
    } else {
        json!({ "ok": true })
    };
    json_response(200, body)
}

pub fn contact(id: &str, is_anonymous: bool) -> Value {
    json!({
        "ok": true,
        "contact": { "contact_id": id, "is_anonymous": is_anonymous, "novelty": [1] },
        "token": format!("token-of-{id}"),
        "token_expires_in": 3_600_000,
    })
}

pub fn subscription() -> PushSubscription {
    PushSubscription {
        endpoint: "https://push.example/abc".into(),
        p256dh: "public".into(),
        auth: "secret".into(),
    }
}

/// Lets every background task run until it waits for time or for the app.
pub async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}
