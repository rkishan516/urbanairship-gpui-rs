#![allow(dead_code)]

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use airship_analytics::Analytics;
use airship_core::{
    ChannelId, ConfigBuilder, ContactId, Error, HttpRequest, HttpResponse, MemoryStorage, Result,
    seams::{ContactInfo, Identity},
    testing::{TestHarness, harness_with, json_body, json_response, test_config},
};
use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::sync::watch;

pub const WARP9: &str = "/warp9/";
pub const WEB_EVENTS: &str = "/api/web-events";
pub const USAGE: &str = "/api/metered-usage";

/// Channel and contact that a test can change or withhold.
pub struct FakeIdentity {
    pub channel: watch::Sender<Option<ChannelId>>,
    /// `None` while contacts are turned off.
    pub contact: watch::Sender<Option<ContactId>>,
    /// What the server calls a contact, if not by its own id. `None` until it answers.
    pub settled: watch::Sender<BTreeMap<ContactId, Option<Result<Option<ContactId>>>>>,
}

impl FakeIdentity {
    pub fn set_contact(&self, contact: &str) {
        self.contact.send_replace(Some(contact.into()));
    }

    /// What the server says about a contact from now on.
    pub fn settle(&self, contact: &str, answer: Option<Result<Option<ContactId>>>) {
        self.settled.send_modify(|settled| {
            settled.insert(contact.into(), answer);
        });
    }
}

#[async_trait]
impl Identity for FakeIdentity {
    fn current_channel_id(&self) -> Option<ChannelId> {
        self.channel.borrow().clone()
    }

    async fn channel_id(&self) -> Result<ChannelId> {
        let mut channel = self.channel.subscribe();
        let id = channel
            .wait_for(Option::is_some)
            .await
            .map_err(|_| Error::Shutdown)?;
        id.clone().ok_or(Error::MissingChannel)
    }

    fn current_contact_id(&self) -> Option<ContactId> {
        self.contact.borrow().clone()
    }

    async fn settled_contact_id(&self, id: &ContactId) -> Result<Option<ContactId>> {
        let mut settled = self.settled.subscribe();
        let answers = settled.wait_for(|answers| answers.get(id).is_none_or(Option::is_some));
        let answers = answers.await.map_err(|_| Error::Shutdown)?;
        let answer = answers.get(id).cloned().flatten();
        answer.unwrap_or_else(|| Ok(Some(id.clone())))
    }

    async fn contact(&self) -> Result<ContactInfo> {
        Err(Error::MissingChannel)
    }

    async fn contact_token(&self) -> Result<(ContactId, String)> {
        Err(Error::MissingChannel)
    }

    async fn expire_contact_token(&self, _token: &str) {}

    fn device_tags(&self) -> BTreeSet<String> {
        BTreeSet::new()
    }

    fn is_push_opted_in(&self) -> bool {
        true
    }

    fn installed_at_ms(&self) -> i64 {
        0
    }
}

pub struct Fixture {
    pub analytics: Analytics,
    pub identity: Arc<FakeIdentity>,
    pub harness: TestHarness,
}

pub fn accept_all(_: &HttpRequest) -> Result<HttpResponse> {
    json_response(200, json!({"ok": true}))
}

pub fn answer(status: u16) -> impl Fn(&HttpRequest) -> Result<HttpResponse> + Send + Sync {
    move |_| json_response(status, json!({}))
}

impl Fixture {
    pub fn new() -> Self {
        Self::restart(MemoryStorage::default())
    }

    /// A new run of the application over the storage of an earlier one.
    pub fn restart(storage: MemoryStorage) -> Self {
        Self::with(test_config(), storage)
    }

    /// An application that lets custom events wait for a channel.
    pub fn patient(storage: MemoryStorage) -> Self {
        Self::with(test_config().custom_events_wait_for_channel(true), storage)
    }

    fn with(config: ConfigBuilder, storage: MemoryStorage) -> Self {
        let harness = harness_with(config.app_version("1.2.3"), storage);
        harness.transport.set_handler(accept_all);
        let identity = Arc::new(FakeIdentity {
            channel: watch::Sender::new(Some("channel-1".into())),
            contact: watch::Sender::new(Some("contact-1".into())),
            settled: watch::Sender::default(),
        });
        let analytics = Analytics::new(harness.context.clone(), identity.clone());
        Self {
            analytics,
            identity,
            harness,
        }
    }

    /// Moves time forward and lets the background loops react.
    pub async fn advance(&self, by: Duration) {
        settle().await;
        self.harness.clock.advance(by);
        settle().await;
    }

    /// Waits past the pause that gathers reports into one request.
    pub async fn deliver(&self) {
        self.advance(Duration::from_millis(500)).await;
    }

    pub fn requests(&self, path: &str) -> Vec<HttpRequest> {
        self.harness.transport.requests_to(path)
    }

    /// Every event the endpoint has received, in order.
    pub fn sent(&self, path: &str) -> Vec<Value> {
        self.requests(path)
            .iter()
            .flat_map(|request| match json_body(request) {
                Value::Array(events) => events,
                Value::Object(mut body) => match body.remove("usage") {
                    Some(Value::Array(usage)) => usage,
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            })
            .collect()
    }

    pub fn sent_names(&self) -> Vec<String> {
        let names = self.sent(WARP9);
        let names = names
            .iter()
            .filter_map(|e| e["data"]["event_name"].as_str());
        names.map(Into::into).collect()
    }
}

/// Runs the other tasks of this single-threaded test until they all wait.
pub async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// Replaces a generated value so the rest can be compared exactly.
pub fn take(value: &mut Value, pointer: &str) -> Value {
    value
        .pointer_mut(pointer)
        .map(Value::take)
        .unwrap_or_default()
}

pub fn header<'a>(request: &'a HttpRequest, name: &str) -> Option<&'a str> {
    let mut headers = request.headers.iter();
    headers
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}
