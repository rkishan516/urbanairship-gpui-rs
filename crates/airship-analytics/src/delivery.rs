use std::{
    sync::Arc,
    sync::atomic::{AtomicU8, AtomicUsize, Ordering},
    time::Duration,
};

use airship_core::{
    ApiRequest, ContactId, CoreContext, Error, Feature, FeatureSet, Result, runtime::TaskGuard,
    seams::Identity,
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
/// How often a channel or a contact is looked up that has yet to settle. This asks the device, not
/// the server. Not every answer changes the contact, so nobody may announce that it settled.
pub(crate) const LOOKUP_RETRY: Duration = Duration::from_secs(5);
/// The longest pause between attempts that the server refuses for a reason outside the reports.
const LONGEST_REFUSAL_PAUSE: Duration = Duration::from_secs(60 * 60);
/// The longest pause a server can ask for.
const LONGEST_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);
/// How many rejected reports are dropped before the server is left alone for a while. With more,
/// the reason is likely not in the reports.
const MAX_DROPPED: usize = 3;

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
    /// Counts what may let an attribution go through that failed: a new report or contact.
    news: AtomicUsize,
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
            news: AtomicUsize::new(0),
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

    /// A record without a device gets the current channel, and the contact that it names.
    pub fn enqueue(&self, lane: Lane, record: Record) {
        self.route(lane).outbox.push(record);
        self.attribute_again();
    }

    /// Ends the pause after an attribution that failed.
    pub fn attribute_again(&self) {
        self.news.fetch_add(1, Ordering::Relaxed);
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

    /// Discards what was collected under a choice that is no longer among `chosen`. The rest waits
    /// for [`is_allowed`](Self::is_allowed).
    pub fn apply_privacy(&self, chosen: &FeatureSet) {
        if !chosen.contains(&Feature::Analytics) {
            self.events.outbox.clear();
            self.web_events.outbox.clear();
        }
        if chosen.is_empty() {
            self.usage.outbox.clear();
        } else if !self.core.privacy.is_enabled(Feature::Analytics) {
            self.usage.outbox.edit(anonymize_usage);
        }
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

    fn is_allowed(&self, lane: Lane) -> bool {
        let enabled = self.core.privacy.enabled();
        match lane {
            Lane::Events | Lane::WebEvents => enabled.contains(&Feature::Analytics),
            Lane::Usage => {
                let reporting = self.usage_reporting.load(Ordering::Relaxed);
                !enabled.is_empty() && reporting == UsageReporting::On as u8
            }
        }
    }

    fn is_sendable(&self, lane: Lane) -> bool {
        self.is_allowed(lane) && self.route(lane).outbox.has_sendable()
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
            let news = self.news.load(Ordering::Relaxed);
            if let Err(error) = self.attribute().await {
                tracing::debug!(%error, "reports wait for a channel and contact");
                tokio::select! {
                    () = self.core.clock.sleep(LOOKUP_RETRY) => {}
                    () = self.wait_until(|| self.news.load(Ordering::Relaxed) != news) => {}
                }
            }
        }
    }

    /// Ties queued records to the channel and to the contact each of them happened under.
    ///
    /// Records are attributed contact by contact, so one that the server cannot name yet holds up
    /// only its own.
    async fn attribute(&self) -> Result<()> {
        let [events, web_events, usage] =
            Lane::ALL.map(|lane| self.route(lane).outbox.unattributed());
        if events.is_empty() && web_events.is_empty() && usage.is_empty() {
            return Ok(());
        }
        let channel_id = self.identity.channel_id().await?;
        let ids: Vec<_> = web_events.into_iter().map(|(id, _)| id).collect();
        self.web_events
            .outbox
            .attribute(&ids, |body| attribute_web_event(body, &channel_id));
        self.changed.notify_waiters();
        let mut contacts: Vec<&Option<ContactId>> = Vec::new();
        for (_, contact) in events.iter().chain(&usage) {
            if !contacts.contains(&contact) {
                contacts.push(contact);
            }
        }
        let mut result = Ok(());
        for contact in contacts {
            let contact_id = match self.settled_contact(contact.as_ref()).await {
                Ok(contact_id) => contact_id,
                Err(error) => {
                    result = result.and(Err(error));
                    continue;
                }
            };
            let device = Device {
                channel_id: Some(channel_id.clone()),
                contact_id,
            };
            let of_contact = |records: &[(String, Option<ContactId>)]| -> Vec<String> {
                let own = records.iter().filter(|(_, of)| of == contact);
                own.map(|(id, _)| id.clone()).collect()
            };
            self.events
                .outbox
                .attribute(&of_contact(&events), |body| attribute_event(body, &device));
            self.usage
                .outbox
                .attribute(&of_contact(&usage), |entry| attribute_usage(entry, &device));
            self.changed.notify_waiters();
        }
        result
    }

    /// What the server calls the contact that was recorded. `None` if there is none to report, as
    /// for what happened while contacts were turned off.
    async fn settled_contact(&self, recorded: Option<&ContactId>) -> Result<Option<ContactId>> {
        let Some(recorded) = recorded else {
            return Ok(None);
        };
        match self.identity.settled_contact_id(recorded).await {
            Err(error) if is_rejection(&error) => {
                tracing::debug!(%error, "reporting without a contact");
                Ok(None)
            }
            outcome => outcome,
        }
    }

    async fn send_loop(self: Arc<Self>, lane: Lane) {
        let mut refusal_pause = RETRY;
        loop {
            self.wait_until(|| self.is_sendable(lane)).await;
            self.core.clock.sleep(GATHER).await;
            let Err(Failure { error, mut pause }) = self.send(lane).await else {
                refusal_pause = RETRY;
                continue;
            };
            if is_rejection(&error) {
                pause = pause.max(refusal_pause);
                refusal_pause = (refusal_pause * 2).min(LONGEST_REFUSAL_PAUSE);
                tracing::warn!(?lane, %error, ?pause, "reports refused, will retry");
            } else {
                tracing::debug!(?lane, %error, ?pause, "will retry reports");
            }
            self.core.clock.sleep(pause).await;
        }
    }

    /// Sends batches until none are left. Stops at the first one worth retrying.
    async fn send(&self, lane: Lane) -> Result<(), Failure> {
        let route = self.route(lane);
        let _sending = route.sending.lock().await;
        let mut limit = usize::MAX;
        let mut largest = usize::MAX;
        let mut dropped = 0;
        loop {
            if !self.is_sendable(lane) {
                return Ok(());
            }
            let Some(batch) = route.outbox.next_batch(limit) else {
                return Ok(());
            };
            let request = lane.request(&batch, self.core.clock.now_ms())?;
            let response = self.core.api.send(request).await?;
            let asked = response
                .retry_after(self.core.clock.now_ms())
                .unwrap_or_default();
            let count = batch.records.len();
            match response.into_success() {
                Ok(_) => {
                    route.outbox.remove(&batch);
                    limit = limit.saturating_mul(2).min(largest);
                }
                Err(error) if is_about_the_reports(&error) && count > 1 => {
                    tracing::debug!(?lane, %error, count, "will send fewer reports at once");
                    limit = count / 2;
                    if error.status() == Some(413) {
                        largest = limit;
                    }
                }
                Err(error) if is_about_the_reports(&error) && dropped < MAX_DROPPED => {
                    tracing::warn!(?lane, %error, "a report was rejected");
                    route.outbox.remove(&batch);
                    dropped += 1;
                    largest = usize::MAX;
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

/// The server will never accept one of these reports, or not all of them at once. Any other
/// refusal is about the credentials, the address or a proxy, and says nothing about them.
fn is_about_the_reports(error: &Error) -> bool {
    matches!(error.status(), Some(400 | 413 | 422))
}

/// Trying again unchanged is not expected to help.
fn is_rejection(error: &Error) -> bool {
    error.is_client_error() && !error.is_retryable()
}
