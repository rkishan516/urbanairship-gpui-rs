//! Test doubles shared by the feature crates.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::watch;

use crate::{
    clock::Clock,
    config::{Config, ConfigBuilder, Credential},
    context::CoreContext,
    error::Result,
    runtime::Runtime,
    storage::MemoryStorage,
    transport::{HttpRequest, HttpResponse, Transport},
};

type Handler = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse> + Send + Sync>;

/// Answers requests with a closure and records them.
pub struct MockTransport {
    handler: Mutex<Handler>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl MockTransport {
    pub fn new(
        handler: impl Fn(&HttpRequest) -> Result<HttpResponse> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            handler: Mutex::new(Box::new(handler)),
            requests: Mutex::default(),
        })
    }

    pub fn set_handler(
        &self,
        handler: impl Fn(&HttpRequest) -> Result<HttpResponse> + Send + Sync + 'static,
    ) {
        *self.handler.lock() = Box::new(handler);
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().clone()
    }

    pub fn requests_to(&self, path_fragment: &str) -> Vec<HttpRequest> {
        self.requests()
            .into_iter()
            .filter(|r| r.url.contains(path_fragment))
            .collect()
    }

    pub fn clear(&self) {
        self.requests.lock().clear();
    }
}

#[async_trait]
impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.requests.lock().push(request.clone());
        tokio::task::yield_now().await;
        (self.handler.lock())(&request)
    }
}

pub fn json_response(status: u16, body: Value) -> Result<HttpResponse> {
    Ok(HttpResponse {
        status,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: body.to_string().into_bytes(),
    })
}

pub fn json_body(request: &HttpRequest) -> Value {
    request
        .body
        .as_deref()
        .and_then(|body| serde_json::from_slice(body).ok())
        .unwrap_or(Value::Null)
}

/// Time moves only through [`TestClock::advance`]. Sleepers wake once their deadline passes.
#[derive(Clone)]
pub struct TestClock(Arc<watch::Sender<Time>>);

#[derive(Clone, Copy)]
struct Time {
    now_ms: i64,
    /// Never goes back.
    elapsed: Duration,
}

impl TestClock {
    pub fn new(now_ms: i64) -> Self {
        let elapsed = Duration::ZERO;
        Self(Arc::new(watch::channel(Time { now_ms, elapsed }).0))
    }

    pub fn advance(&self, by: Duration) {
        self.0.send_modify(|time| {
            time.now_ms += by.as_millis() as i64;
            time.elapsed += by;
        });
    }

    /// The user corrects the date. As with a real clock, sleepers do not notice.
    pub fn set_back(&self, by: Duration) {
        self.0
            .send_modify(|time| time.now_ms -= by.as_millis() as i64);
    }
}

#[async_trait]
impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.borrow().now_ms
    }

    async fn sleep(&self, duration: Duration) {
        let mut time = self.0.subscribe();
        let deadline = time.borrow_and_update().elapsed.saturating_add(duration);
        let _ = time.wait_for(|time| time.elapsed >= deadline).await;
    }
}

/// 2026-01-01T00:00:00Z
pub const TEST_EPOCH_MS: i64 = 1_767_225_600_000;

pub struct TestHarness {
    pub context: CoreContext,
    pub transport: Arc<MockTransport>,
    pub clock: TestClock,
    pub storage: MemoryStorage,
}

pub fn test_config() -> ConfigBuilder {
    Config::builder("test-app-key", Credential::Token("test-token".into()))
}

/// Must be called inside a tokio runtime. Every request gets a 404 until a handler is set.
pub fn harness() -> TestHarness {
    harness_with(test_config(), MemoryStorage::default())
}

/// Pass the storage of an earlier harness to test a restart.
pub fn harness_with(config: ConfigBuilder, storage: MemoryStorage) -> TestHarness {
    let transport = MockTransport::new(|_| json_response(404, Value::Null));
    let clock = TestClock::new(TEST_EPOCH_MS);
    let context = CoreContext::with_services(
        config.build().expect("test config is valid"),
        Runtime::current(),
        Arc::new(clock.clone()),
        Arc::new(storage.clone()),
        transport.clone(),
        "en-US".parse().expect("test locale is valid"),
    )
    .expect("test context builds");
    TestHarness {
        context,
        transport,
        clock,
        storage,
    }
}
