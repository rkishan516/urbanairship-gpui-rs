//! A device with a fake server, a fake screen and a clock that only tests move.
#![allow(dead_code, reason = "each test binary uses a part of it")]

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use airship_automation::{
    DisplayOutcome, InAppAutomation, PreparedMessage, Renderer, ScheduleState,
};
use airship_core::{
    ChannelId, ConfigBuilder, ContactId, Error, MemoryStorage, Result,
    seams::{
        AnalyticsEvent, AppEvent, ContactInfo, EventSink, Identity, MeteredUsage, RemoteDataFeed,
        RemoteDataInfo, RemoteDataPayload, RemoteDataSnapshot, RemoteDataSource,
    },
    testing::{TEST_EPOCH_MS, TestHarness, harness_with, test_config},
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use tokio::sync::{oneshot, watch};

pub struct Device {
    pub automation: InAppAutomation,
    pub harness: TestHarness,
    pub server: Arc<FakeFeed>,
    pub identity: Arc<FakeIdentity>,
    pub screen: Arc<FakeScreen>,
    pub reports: Arc<Reports>,
}

impl Device {
    /// Runs with these schedules listed.
    pub async fn with(schedules: Value) -> Self {
        let device = Self::new(MemoryStorage::default());
        device.server.list(schedules);
        device.start().await;
        device
    }

    /// Not started. Pass the storage of an earlier device to restart it.
    pub fn new(storage: MemoryStorage) -> Self {
        Self::configured(test_config(), storage)
    }

    pub fn configured(config: ConfigBuilder, storage: MemoryStorage) -> Self {
        Self::on(harness_with(config, storage))
    }

    pub fn on(harness: TestHarness) -> Self {
        let server = Arc::new(FakeFeed::default());
        let identity = Arc::new(FakeIdentity::default());
        let screen = Arc::new(FakeScreen::default());
        let reports = Arc::new(Reports::default());
        let automation = InAppAutomation::new(
            harness.context.clone(),
            identity.clone(),
            reports.clone(),
            server.clone(),
            screen.clone(),
        );
        Self {
            automation,
            harness,
            server,
            identity,
            screen,
            reports,
        }
    }

    pub async fn start(&self) {
        self.automation.start();
        settle().await;
    }

    /// The process dies and comes back later with the same listing from its storage.
    pub async fn restart(self, after: Duration) -> Self {
        let listing = self.server.snapshot.borrow().clone();
        let Self { harness, .. } = self;
        let next = Self::new(harness.storage);
        let elapsed = harness.context.clock.now_ms() - TEST_EPOCH_MS;
        next.harness
            .clock
            .advance(after + Duration::from_millis(elapsed as u64));
        next.server.snapshot.send_replace(listing);
        next.server.confirm(false);
        next.start().await;
        next
    }

    pub async fn emit(&self, event: AppEvent) {
        self.harness.context.app_events.emit(event);
        settle().await;
    }

    pub async fn custom_event(&self, name: &str) {
        self.emit(AppEvent::CustomEvent {
            name: name.into(),
            value: None,
            body: json!({ "event_name": name }),
        })
        .await;
    }

    pub async fn pass(&self, seconds: u64) {
        self.harness.clock.advance(Duration::from_secs(seconds));
        settle().await;
    }

    pub async fn state(&self, id: &str) -> Option<ScheduleState> {
        let schedules = self.automation.schedules().await.expect("engine runs");
        let schedule = schedules.into_iter().find(|schedule| schedule.id == id);
        schedule.map(|schedule| schedule.state)
    }

    pub async fn executions(&self, id: &str) -> u64 {
        let schedules = self.automation.schedules().await.expect("engine runs");
        let schedule = schedules.into_iter().find(|schedule| schedule.id == id);
        schedule.map_or(0, |schedule| schedule.execution_count)
    }
}

/// Lets every task run until all of them wait.
pub async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

/// A modal that shows each time the custom event `go` happens.
pub fn modal(id: &str, extra: Value) -> Value {
    let mut schedule = json!({
        "id": id,
        "type": "in_app_message",
        "created": "2025-12-01T00:00:00Z",
        "limit": 0,
        "triggers": [{"type": "custom_event_count", "goal": 1, "id": format!("{id}-go"),
            "predicate": {"scope": ["event_name"], "value": {"equals": "go"}}}],
        "message": {"name": format!("message {id}"), "display_type": "modal", "display": {}},
    });
    merge(&mut schedule, extra);
    schedule
}

pub fn embedded(id: &str, extra: Value) -> Value {
    let mut schedule = modal(
        id,
        json!({
            "message": {
                "name": id,
                "display_type": "layout",
                "display": {"layout": {"presentation": {"type": "embedded", "embedded_id": "home"}}},
            },
        }),
    );
    merge(&mut schedule, extra);
    schedule
}

/// Adds the members of `extra`, or replaces them.
pub fn merge(object: &mut Value, extra: Value) {
    if let (Value::Object(object), Value::Object(extra)) = (object, extra) {
        object.extend(extra);
    }
}

#[derive(Default)]
pub struct FakeScreen {
    shown: Mutex<Vec<(PreparedMessage, Option<oneshot::Sender<DisplayOutcome>>)>>,
    pub actions: Mutex<Vec<Value>>,
    pub is_out_of_images: AtomicBool,
}

impl FakeScreen {
    /// Ids of all messages shown so far.
    pub fn shown(&self) -> Vec<String> {
        let shown = self.shown.lock();
        shown
            .iter()
            .map(|(message, _)| message.details.id.clone())
            .collect()
    }

    pub fn last(&self) -> PreparedMessage {
        let shown = self.shown.lock();
        shown.last().expect("something was shown").0.clone()
    }

    pub async fn finish(&self) {
        self.close(DisplayOutcome::Finished).await;
    }

    /// Ends the display that has been on screen longest.
    pub async fn close(&self, outcome: DisplayOutcome) {
        let open = {
            let mut shown = self.shown.lock();
            shown.iter_mut().find_map(|(_, open)| open.take())
        };
        let _ = open.expect("something is on screen").send(outcome);
        settle().await;
    }
}

#[async_trait]
impl Renderer for FakeScreen {
    async fn prepare(&self, _: &airship_automation::InAppMessage) -> Result<()> {
        if self.is_out_of_images.load(Ordering::Relaxed) {
            return Err(Error::Timeout);
        }
        Ok(())
    }

    async fn display(&self, message: PreparedMessage) -> DisplayOutcome {
        let (close, closed) = oneshot::channel();
        self.shown.lock().push((message, Some(close)));
        closed.await.expect("closed by the test")
    }

    async fn run_actions(&self, actions: Map<String, Value>) {
        self.actions.lock().push(actions.into());
    }
}

/// What reached the event sink.
#[derive(Default)]
pub struct Reports {
    pub events: Mutex<Vec<AnalyticsEvent>>,
    pub usage: Mutex<Vec<MeteredUsage>>,
    /// Lock it to make reports wait.
    pub disk: Arc<tokio::sync::Mutex<()>>,
}

impl Reports {
    /// Type and body of each event so far, and forgets them.
    pub fn take(&self) -> Vec<(String, Value)> {
        let events = std::mem::take(&mut *self.events.lock());
        let pair = |event: AnalyticsEvent| (event.event_type, Value::from(event.body));
        events.into_iter().map(pair).collect()
    }
}

#[async_trait]
impl EventSink for Reports {
    async fn record(&self, event: AnalyticsEvent) -> Result<()> {
        let _written = self.disk.lock().await;
        self.events.lock().push(event);
        Ok(())
    }

    async fn record_usage(&self, usage: MeteredUsage) -> Result<()> {
        self.usage.lock().push(usage);
        Ok(())
    }
}

pub struct FakeFeed {
    pub snapshot: watch::Sender<Arc<RemoteDataSnapshot>>,
    pub is_stale: AtomicBool,
    pub outdated: Mutex<Vec<RemoteDataInfo>>,
    /// Runs the next time the listing is checked.
    interruption: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Default for FakeFeed {
    fn default() -> Self {
        Self {
            snapshot: watch::channel(Arc::default()).0,
            is_stale: AtomicBool::new(false),
            outdated: Mutex::default(),
            interruption: Mutex::default(),
        }
    }
}

impl FakeFeed {
    pub fn when_asked(&self, interrupt: impl FnOnce() + Send + 'static) {
        *self.interruption.lock() = Some(Box::new(interrupt));
    }

    pub fn list(&self, schedules: Value) {
        self.publish(
            "v1",
            json!({ "in_app_messages": schedules }),
            json!([]),
            json!({}),
        );
    }

    /// Whether the listing is what the server says in this run, or only what an earlier one stored.
    pub fn confirm(&self, is_confirmed: bool) {
        self.snapshot
            .send_modify(|snapshot| Arc::make_mut(snapshot).is_confirmed = is_confirmed);
    }

    /// Adds a listing of the contact and leaves that of the app alone.
    pub fn list_for_contact(&self, schedules: Value) {
        self.snapshot.send_modify(|snapshot| {
            Arc::make_mut(snapshot).payloads.push(RemoteDataPayload {
                payload_type: "in_app_messages".into(),
                timestamp_ms: TEST_EPOCH_MS,
                data: json!({ "in_app_messages": schedules }),
                info: RemoteDataInfo {
                    url: "https://remote-data.test/contact".into(),
                    last_modified: Some("v1".into()),
                    source: RemoteDataSource::Contact,
                    contact_id: Some("a contact".into()),
                },
            });
        });
    }

    pub fn publish(&self, version: &str, messages: Value, experiments: Value, config: Value) {
        let payload = |payload_type: &str, data| RemoteDataPayload {
            payload_type: payload_type.into(),
            timestamp_ms: TEST_EPOCH_MS,
            data,
            info: RemoteDataInfo {
                url: "https://remote-data.test/app".into(),
                last_modified: Some(version.into()),
                source: RemoteDataSource::App,
                contact_id: None,
            },
        };
        self.snapshot.send_replace(Arc::new(RemoteDataSnapshot {
            payloads: vec![
                payload("in_app_messages", messages),
                payload("experiments", json!({ "experiments": experiments })),
                payload("app_config", config),
            ],
            is_loaded: true,
            is_confirmed: true,
        }));
    }
}

#[async_trait]
impl RemoteDataFeed for FakeFeed {
    fn watch(&self) -> watch::Receiver<Arc<RemoteDataSnapshot>> {
        self.snapshot.subscribe()
    }

    async fn is_current(&self, _: &RemoteDataInfo) -> bool {
        let interrupt = self.interruption.lock().take();
        if let Some(interrupt) = interrupt {
            interrupt();
        }
        !self.is_stale.load(Ordering::Relaxed)
    }

    async fn mark_outdated(&self, info: &RemoteDataInfo) {
        self.outdated.lock().push(info.clone());
    }
}

/// The user in front of the device.
pub struct FakeIdentity(watch::Sender<User>);

#[derive(Clone)]
enum User {
    /// An identify or reset is on its way.
    Changing,
    /// Known by an id that the server has yet to replace with its own.
    Unconfirmed(ContactId),
    Known(ContactId),
}

impl Default for FakeIdentity {
    fn default() -> Self {
        Self(watch::Sender::new(User::Known("a contact".into())))
    }
}

impl FakeIdentity {
    pub fn leave(&self) {
        self.0.send_replace(User::Changing);
    }

    pub fn enter(&self, contact: &str) {
        self.0.send_replace(User::Known(contact.into()));
    }

    pub fn enter_unconfirmed(&self, contact: &str) {
        self.0.send_replace(User::Unconfirmed(contact.into()));
    }
}

#[async_trait]
impl Identity for FakeIdentity {
    fn current_channel_id(&self) -> Option<ChannelId> {
        Some(ChannelId::from("a channel"))
    }

    async fn channel_id(&self) -> Result<ChannelId> {
        Ok(ChannelId::from("a channel"))
    }

    fn current_contact_id(&self) -> Option<ContactId> {
        match self.0.borrow().clone() {
            User::Changing => None,
            User::Unconfirmed(contact) | User::Known(contact) => Some(contact),
        }
    }

    async fn contact(&self) -> Result<ContactInfo> {
        let mut user = self.0.subscribe();
        let known = user.wait_for(|user| matches!(user, User::Known(_))).await;
        drop(known.expect("the identity is alive"));
        Ok(ContactInfo {
            contact_id: self.current_contact_id().expect("a known contact"),
            named_user_id: None,
            is_anonymous: true,
        })
    }

    async fn contact_token(&self) -> Result<(ContactId, String)> {
        let contact = self.current_contact_id().expect("a known contact");
        Ok((contact, "contact-token".into()))
    }

    async fn expire_contact_token(&self, _: &str) {}

    fn device_tags(&self) -> BTreeSet<String> {
        BTreeSet::from(["vip".to_owned()])
    }

    fn is_push_opted_in(&self) -> bool {
        false
    }

    fn installed_at_ms(&self) -> i64 {
        0
    }
}
