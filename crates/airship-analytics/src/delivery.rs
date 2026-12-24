use std::{
    sync::Arc,
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};

use airship_core::{
    ApiRequest, CoreContext, Error, Feature, FeatureSet, HttpResponse, Result,
    clock::parse_iso8601, runtime::TaskGuard, seams::Identity,
};
use serde_json::json;
use tokio::sync::{Mutex, Notify};

use crate::{
    event::{anonymize_usage, attribute_event, attribute_usage, attribute_web_event, seconds},
    outbox::{Batch, Device, Outbox, Record},
};

/// Lets reports that happen together leave together.
const GATHER: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(61);
/// The longest pause a server can ask for.
const LONGEST_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);

/// One endpoint with its own queue and format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    Events,
    WebEvents,
    Usage,
}

impl Lane {
    const ALL: [Self; 3] = [Self::Events, Self::WebEvents, Self::Usage];

    fn request(self, batch: &Batch, now_ms: i64) -> Result<ApiRequest> {
        let Device {
            channel_id,
            contact_id,
        } = &batch.device;
        let device_headers = |mut request: ApiRequest| {
            request = request.header("X-UA-Device-Family", "web");
            if let Some(id) = channel_id {
                request = request.header("X-UA-Channel-ID", id);
            }
            request
        };
        match self {
            Self::Events => {
                let mut request = device_headers(ApiRequest::post("/warp9/"))
                    .header("Accept", "application/json")
                    .header("X-UA-Sent-At", seconds(now_ms));
                if let Some(id) = contact_id {
                    request = request.header("X-UA-Contact-ID", id);
                }
                request.json(&batch.bodies())
            }
            Self::WebEvents => ApiRequest::post("/api/web-events").json(&batch.bodies()),
            Self::Usage => device_headers(ApiRequest::post("/api/metered-usage"))
                .json(&json!({"usage": batch.bodies()})),
        }
    }
}

/// Whether the project reports metered usage, which Airship decides in app config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum UsageReporting {
    /// App config has not arrived. Usage is queued but not sent.
    Unknown,
    On,
    Off,
}

struct Route {
    outbox: Outbox,
    /// Held while a batch is in flight, so two senders never pick the same batch.
    sending: Mutex<()>,
}

/// Queues reports, finds out who they are about and gets them to Airship.
pub(crate) struct Delivery {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    events: Route,
    web_events: Route,
    usage: Route,
    usage_reporting: AtomicU8,
    /// Signalled when there may be new work for a loop.
    changed: Notify,
}

impl Delivery {
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Self {
        let route = |key| Route {
            outbox: Outbox::open(key, core.storage.clone()),
            sending: Mutex::default(),
        };
        Self {
            events: route("analytics_events"),
            web_events: route("analytics_web_events"),
            usage: route("analytics_usage"),
            usage_reporting: AtomicU8::new(UsageReporting::Unknown as u8),
            changed: Notify::new(),
            core,
            identity,
        }
    }

    /// The loops stop when the returned guards are dropped.
    pub fn start(self: &Arc<Self>) -> Vec<TaskGuard> {
        let runtime = &self.core.runtime;
        let mut tasks = vec![runtime.spawn(self.clone().attribute_loop())];
        tasks.extend(Lane::ALL.map(|lane| runtime.spawn(self.clone().send_loop(lane))));
        tasks
    }

    /// A record without a device gets the current channel and contact.
    pub fn enqueue(&self, lane: Lane, record: Record) {
        self.route(lane).outbox.push(record);
        self.changed.notify_waiters();
    }

    pub fn set_usage_reporting(&self, enabled: bool) {
        let state = if enabled {
            UsageReporting::On
        } else {
            UsageReporting::Off
        };
        self.usage_reporting.store(state as u8, Ordering::Relaxed);
        self.changed.notify_waiters();
    }

    pub fn accepts_usage(&self) -> bool {
        self.usage_reporting.load(Ordering::Relaxed) != UsageReporting::Off as u8
    }

    /// Discards what may not be sent when only `enabled` features are on.
    pub fn apply_privacy(&self, enabled: &FeatureSet) {
        if enabled.contains(&Feature::Analytics) {
            return;
        }
        self.events.outbox.clear();
        self.web_events.outbox.clear();
        if enabled.is_empty() {
            self.usage.outbox.clear();
            return;
        }
        self.usage.outbox.edit(anonymize_usage);
        self.changed.notify_waiters();
    }

    /// Sends everything now instead of on the background schedule.
    ///
    /// Records that still wait for a first registration stay queued.
    pub async fn flush(&self) -> Result<()> {
        let mut result = match self.identity.current_channel_id() {
            Some(_) => self.attribute().await,
            None => Ok(()),
        };
        for lane in Lane::ALL {
            result = result.and(self.send(lane).await.map_err(|failure| failure.error));
        }
        result
    }

    fn route(&self, lane: Lane) -> &Route {
        match lane {
            Lane::Events => &self.events,
            Lane::WebEvents => &self.web_events,
            Lane::Usage => &self.usage,
        }
    }

    fn is_sendable(&self, lane: Lane) -> bool {
        let allowed = lane != Lane::Usage
            || self.usage_reporting.load(Ordering::Relaxed) == UsageReporting::On as u8;
        allowed && self.route(lane).outbox.has_sendable()
    }

    fn needs_attribution(&self) -> bool {
        Lane::ALL
            .into_iter()
            .any(|lane| !self.route(lane).outbox.unattributed().is_empty())
    }

    async fn wait_until(&self, condition: impl Fn() -> bool) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if condition() {
                return;
            }
            changed.await;
        }
    }

    async fn attribute_loop(self: Arc<Self>) {
        loop {
            self.wait_until(|| self.needs_attribution()).await;
            if let Err(error) = self.attribute().await {
                tracing::debug!(%error, "reports wait for a channel and contact");
                self.core.clock.sleep(RETRY).await;
            }
        }
    }

    /// Ties queued records to the current channel and contact.
    ///
    /// The records are listed first, because one queued while the contact is being looked up may
    /// belong to the next contact.
    async fn attribute(&self) -> Result<()> {
        let [events, web_events, usage] =
            Lane::ALL.map(|lane| self.route(lane).outbox.unattributed());
        if events.is_empty() && web_events.is_empty() && usage.is_empty() {
            return Ok(());
        }
        let channel_id = self.identity.channel_id().await?;
        self.web_events
            .outbox
            .attribute(&web_events, |body| attribute_web_event(body, &channel_id));
        self.changed.notify_waiters();
        if events.is_empty() && usage.is_empty() {
            return Ok(());
        }
        let contact_id = match self.identity.contact().await {
            Ok(contact) => Some(contact.contact_id),
            Err(error) if error.is_retryable() => return Err(error),
            Err(error) => {
                tracing::debug!(%error, "reporting without a contact");
                None
            }
        };
        let current = Device {
            channel_id: Some(channel_id),
            contact_id,
        };
        self.events
            .outbox
            .attribute(&events, |body| attribute_event(body, &current));
        self.usage
            .outbox
            .attribute(&usage, |entry| attribute_usage(entry, &current));
        self.changed.notify_waiters();
        Ok(())
    }

    async fn send_loop(self: Arc<Self>, lane: Lane) {
        loop {
            self.wait_until(|| self.is_sendable(lane)).await;
            self.core.clock.sleep(GATHER).await;
            if let Err(Failure { error, pause }) = self.send(lane).await {
                tracing::debug!(?lane, %error, ?pause, "will retry reports");
                self.core.clock.sleep(pause).await;
            }
        }
    }

    /// Sends batches until none are left. Stops at the first one worth retrying.
    async fn send(&self, lane: Lane) -> Result<(), Failure> {
        let route = self.route(lane);
        let _sending = route.sending.lock().await;
        loop {
            if !self.is_sendable(lane) {
                return Ok(());
            }
            let Some(batch) = route.outbox.next_batch() else {
                return Ok(());
            };
            let request = lane.request(&batch, self.core.clock.now_ms())?;
            let response = self.core.api.send(request).await?;
            let asked = retry_after(&response, self.core.clock.now_ms()).unwrap_or_default();
            match response.into_success() {
                Ok(_) => route.outbox.remove(&batch),
                Err(error) if is_rejection(&error) => {
                    tracing::warn!(?lane, %error, count = batch.records.len(), "reports rejected");
                    route.outbox.remove(&batch);
                }
                Err(error) => {
                    return Err(Failure {
                        error,
                        pause: asked.clamp(RETRY, LONGEST_PAUSE),
                    });
                }
            }
        }
    }
}

/// Why reports are still queued, and how long to leave the server alone.
struct Failure {
    error: Error,
    pause: Duration,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            pause: RETRY,
        }
    }
}

/// The server will never accept these reports.
fn is_rejection(error: &Error) -> bool {
    const REQUEST_TIMEOUT: u16 = 408;
    error.is_client_error() && !error.is_retryable() && error.status() != Some(REQUEST_TIMEOUT)
}

/// Reads `Retry-After`, which is a number of seconds or an ISO 8601 date.
fn retry_after(response: &HttpResponse, now_ms: i64) -> Option<Duration> {
    let value = response.header("Retry-After")?.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let wait_ms = parse_iso8601(value)?.saturating_sub(now_ms);
    Some(Duration::from_millis(wait_ms.try_into().unwrap_or(0)))
}
