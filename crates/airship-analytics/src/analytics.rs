use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use airship_core::{
    ContactId, CoreContext, Error, EventStream, Feature, FeatureSet, Result, StorageExt,
    clock::{Clock, iso8601},
    privacy::PrivacyObservation,
    runtime::TaskGuard,
    seams::{AnalyticsEvent, AppEvent, EventSink, Identity, MeteredUsage},
};
use async_trait::async_trait;
use parking_lot::{Mutex, ReentrantMutex, ReentrantMutexGuard};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::{
    custom_event::{self, CustomEvent},
    delivery::{Delivery, LOOKUP_RETRY, Lane},
    event::{
        ASSOCIATE_IDENTIFIERS, SCREEN_TRACKING, add_common_fields, anonymize_usage, app_event,
        channel_block, envelope, screen_visit, usage_entry,
    },
    identifiers::{self, AssociatedIdentifiers, Identifiers},
    outbox::Record,
    screen::{Screen, Visit},
    session::{NOTE_EVERY, Sessions},
};

/// Proof that an event is queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracked {
    /// The id the event is reported under.
    pub operation_id: String,
}

/// When and where something happened, and to whom.
#[derive(Debug, Clone)]
pub(crate) struct Moment {
    pub now_ms: i64,
    pub url: Option<String>,
    pub contact: Option<ContactId>,
}

/// Records what the user does and reports it to Airship.
///
/// Reports are written to disk before a call returns and are sent in the background. Clones share
/// one queue. Sending stops when the last clone is dropped and continues in the next run.
#[derive(Clone)]
pub struct Analytics {
    pub(crate) recorder: Arc<Recorder>,
    _running: Arc<Running>,
}

/// Stops the background work when dropped.
struct Running {
    _tasks: Vec<TaskGuard>,
    _privacy: PrivacyObservation,
}

impl Analytics {
    /// Must be created once per [`CoreContext`], because it owns the stored queues.
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Self {
        let delivery = Arc::new(Delivery::new(core.clone(), identity.clone()));
        let recorder = Arc::new(Recorder {
            sessions: Sessions::open(core.storage.clone()),
            presence: Mutex::default(),
            session_report: Mutex::default(),
            recording: ReentrantMutex::default(),
            delivery: delivery.clone(),
            identity,
            core,
        });

        let observer = Arc::downgrade(&recorder);
        let privacy = recorder.core.privacy.observe(move |chosen| {
            if let Some(recorder) = observer.upgrade() {
                recorder.apply_privacy(chosen);
            }
        });
        recorder.apply_privacy(&recorder.core.privacy.chosen());
        let mut tasks = delivery.start();
        let notes = note_activity(recorder.core.clock.clone(), Arc::downgrade(&recorder));
        tasks.push(recorder.core.runtime.spawn(notes));

        Self {
            recorder,
            _running: Arc::new(Running {
                _tasks: tasks,
                _privacy: privacy,
            }),
        }
    }

    /// Whether a report could be sent now: the feature is on and there is a channel. Ask
    /// [`PrivacyManager::is_enabled`](airship_core::PrivacyManager::is_enabled) for the feature
    /// alone.
    pub fn is_enabled(&self) -> bool {
        self.recorder.core.privacy.is_enabled(Feature::Analytics)
            && self.recorder.identity.has_channel()
    }

    /// Turning analytics off discards every report that has not been sent, and the associated
    /// identifiers.
    pub fn set_enabled(&self, enabled: bool) -> Result<()> {
        let privacy = &self.recorder.core.privacy;
        if enabled {
            privacy.enable([Feature::Analytics])
        } else {
            privacy.disable([Feature::Analytics])
        }
    }

    /// Whether the project reports metered usage, from `metered_usage.enabled` in app config.
    ///
    /// Usage recorded earlier waits for this call. It is dropped from then on when disabled.
    pub fn set_metered_usage_enabled(&self, enabled: bool) {
        self.recorder.delivery.set_usage_reporting(enabled);
    }

    /// Call when the contact changes. Events that wait for it are then sent at once.
    pub fn contact_changed(&self) {
        self.recorder.delivery.attribute_again();
    }

    /// Validates the event and queues it.
    ///
    /// Fails with the first of these that applies, as the Web SDK does: [`Error::Validation`] for
    /// an event it cannot report, [`Error::MissingChannel`] while there is no channel, and an
    /// error that [`is_reporting_disabled`](Error::is_reporting_disabled) while analytics are off.
    ///
    /// With
    /// [`custom_events_wait_for_channel`](airship_core::ConfigBuilder::custom_events_wait_for_channel)
    /// the event is kept instead, and sent once there is a channel. It is also kept while the SDK
    /// replaces a channel that the server lost.
    pub async fn track(&self, event: CustomEvent) -> Result<Tracked> {
        let now = self.moment();
        self.run(move |recorder| recorder.track(&event, &now)).await
    }

    /// The user is now looking at `name`. Reports the time spent on the previous screen.
    pub async fn track_screen(&self, name: impl Into<String>) -> Result<()> {
        let (name, now) = (name.into(), self.moment());
        self.run(move |recorder| recorder.show_screen(Some(name), &now))
            .await
    }

    /// The user left the tracked screen without entering another.
    pub async fn clear_screen(&self) -> Result<()> {
        let now = self.moment();
        self.run(move |recorder| recorder.show_screen(None, &now))
            .await
    }

    pub fn current_screen(&self) -> Option<String> {
        self.recorder.presence.lock().screen.name().map(Into::into)
    }

    /// Where the user is, as an address. A custom event that names no interaction id reports
    /// the last address given here before [`track`](Self::track) was called. The Web SDK takes
    /// the address of the page a little earlier, when the event is made. Kept for this run only,
    /// whatever the privacy choices are.
    pub fn set_url(&self, url: impl Into<String>) {
        self.recorder.presence.lock().url = Some(url.into());
    }

    /// Names the session in every report. A session begins with a run of the application, and
    /// there is none for the rest of a run in which analytics were switched off.
    pub fn session_id(&self) -> Option<String> {
        self.recorder.sessions.current().map(|session| session.id)
    }

    /// The application's own ids for this channel, such as those of another analytics product.
    pub fn associated_identifiers(&self) -> AssociatedIdentifiers {
        AssociatedIdentifiers::new(self.clone())
    }

    /// The application started. Call once per run.
    pub fn app_init(&self) {
        let recorder = &self.recorder;
        recorder.core.app_events.emit(AppEvent::AppInit);
        recorder.arrive(&self.moment(), true);
    }

    /// The application became active. Repeated calls without [`background`](Self::background)
    /// in between do nothing.
    pub fn foreground(&self) {
        let recorder = &self.recorder;
        let now = self.moment();
        {
            let mut presence = recorder.presence.lock();
            if std::mem::replace(&mut presence.is_foreground, true) {
                return;
            }
            presence.screen.resume(now.now_ms);
        }
        recorder.core.app_events.emit(AppEvent::Foreground);
        recorder.arrive(&now, false);
    }

    /// The application is no longer active. Ends the current screen visit, which resumes on
    /// [`foreground`](Self::foreground).
    pub fn background(&self) {
        let recorder = &self.recorder;
        let now = self.moment();
        let visit = {
            let mut presence = recorder.presence.lock();
            if !std::mem::take(&mut presence.is_foreground) {
                return;
            }
            presence.screen.suspend(now.now_ms)
        };
        if let Some(visit) = visit
            && let Err(error) = recorder.report_visit(&visit, &now)
        {
            tracing::debug!(%error, "screen visit not reported");
        }
        recorder.sessions.note_activity(now.now_ms);
        recorder.core.app_events.emit(AppEvent::Background);
    }

    /// Sends queued reports now, for example before the application quits.
    ///
    /// Gives up with [`Error::Timeout`] after `limit`. Whatever is left is sent in the next run.
    pub async fn flush(&self, limit: Duration) -> Result<()> {
        let recorder = self.recorder.clone();
        let flush = async move {
            tokio::select! {
                result = recorder.delivery.flush() => result,
                () = recorder.core.clock.sleep(limit) => Err(Error::Timeout),
            }
        };
        self.recorder.core.runtime.run(flush).await
    }

    /// Taken when the app calls, because recording may happen after the contact or the address
    /// has changed.
    pub(crate) fn moment(&self) -> Moment {
        let recorder = &self.recorder;
        Moment {
            now_ms: recorder.core.clock.now_ms(),
            url: recorder.presence.lock().url.clone(),
            contact: recorder.identity.current_contact_id(),
        }
    }

    /// Runs on the SDK runtime, because recording writes to disk.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Recorder) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let recorder = self.recorder.clone();
        let work = async move { work(&recorder) };
        self.recorder.core.runtime.run(work).await
    }
}

#[async_trait]
impl EventSink for Analytics {
    async fn record(&self, event: AnalyticsEvent) -> Result<()> {
        let now = self.moment();
        self.run(move |recorder| {
            recorder
                .report(&event.event_type, event.body, &now)
                .map(drop)
        })
        .await
    }

    async fn record_usage(&self, usage: MeteredUsage) -> Result<()> {
        let now = self.moment();
        self.run(move |recorder| recorder.record_usage(&usage, &now))
            .await
    }
}

#[derive(Default)]
struct Presence {
    is_foreground: bool,
    /// Whether analytics are not in effect.
    is_paused: bool,
    screen: Screen,
    /// The address the application reported last.
    url: Option<String>,
}

async fn report_session_with_channel(
    clock: Arc<dyn Clock>,
    mut privacy_changes: EventStream<FeatureSet>,
    identity: Arc<dyn Identity>,
    recorder: Weak<Recorder>,
) {
    while let Err(error) = identity.channel_id().await {
        tracing::debug!(%error, "the session waits for a channel");
        tokio::select! {
            () = clock.sleep(LOOKUP_RETRY) => {}
            // With every feature off nobody can wait for a channel. This ends that.
            Some(_) = privacy_changes.recv() => {}
        }
    }
    if let Some(recorder) = recorder.upgrade() {
        recorder.report_session(clock.now_ms());
    }
}

/// Keeps the time of the last use fresh while the user is there, because a crash tells nobody.
async fn note_activity(clock: Arc<dyn Clock>, recorder: Weak<Recorder>) {
    loop {
        clock.sleep(NOTE_EVERY).await;
        let Some(recorder) = recorder.upgrade() else {
            return;
        };
        let presence = recorder.presence.lock();
        if presence.is_foreground {
            recorder.sessions.note_activity(clock.now_ms());
        }
    }
}

/// Turns what happened into queued reports and app events.
pub(crate) struct Recorder {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    delivery: Arc<Delivery>,
    pub(crate) sessions: Sessions,
    presence: Mutex<Presence>,
    /// Waits for a channel to report the session.
    session_report: Mutex<Option<TaskGuard>>,
    /// Held while something is recorded and while a privacy change discards what was recorded.
    /// So whatever is accepted after a change outlives it.
    recording: ReentrantMutex<()>,
}

impl Recorder {
    /// Refuses when analytics are off. They cannot be turned off while the guard lives.
    pub fn require_enabled(&self) -> Result<ReentrantMutexGuard<'_, ()>> {
        let recording = self.recording.lock();
        self.core.privacy.require(Feature::Analytics)?;
        Ok(recording)
    }

    /// Discards what was collected under a choice that is no longer among `chosen`. A remote
    /// switch-off only keeps its own time out of the visit to the current screen.
    fn apply_privacy(&self, chosen: &FeatureSet) {
        let _recording = self.recording.lock();
        self.delivery.apply_privacy(chosen);
        let is_paused = !self.core.privacy.is_enabled(Feature::Analytics);
        let mut presence = self.presence.lock();
        let was_paused = std::mem::replace(&mut presence.is_paused, is_paused);
        let is_chosen = chosen.contains(&Feature::Analytics);
        self.sessions.allow(is_chosen);
        if is_chosen {
            if was_paused && !is_paused {
                presence.screen.restart(self.core.clock.now_ms());
            }
            return;
        }
        presence.screen = Screen::None;
        drop(presence);
        if let Err(error) = self.core.storage.remove(identifiers::KEY) {
            tracing::warn!(%error, "could not remove associated identifiers");
        }
    }

    /// Queues an event with the common fields and tells the triggers.
    pub fn report(
        &self,
        event_type: &str,
        mut data: Map<String, Value>,
        now: &Moment,
    ) -> Result<Tracked> {
        let _recording = self.require_enabled()?;
        if let Some(event) = app_event(event_type, &data) {
            self.core.app_events.emit(event);
        }
        add_common_fields(&mut data, &self.core.locale.get(), self.sessions.current());
        Ok(self.enqueue_event(event_type, data, now))
    }

    fn enqueue_event(&self, event_type: &str, data: Map<String, Value>, now: &Moment) -> Tracked {
        let id = Uuid::new_v4().to_string();
        self.delivery.enqueue(
            Lane::Events,
            Record {
                body: envelope(event_type, &id, now.now_ms, data),
                id: id.clone(),
                device: None,
                contact: now.contact.clone(),
            },
        );
        Tracked { operation_id: id }
    }

    fn track(&self, event: &CustomEvent, now: &Moment) -> Result<Tracked> {
        let _recording = self.recording.lock();
        event.validate()?;
        let waits = self.core.config.custom_events_wait_for_channel;
        if !waits && !self.identity.has_channel() {
            return Err(Error::MissingChannel);
        }
        self.core.privacy.require(Feature::Analytics)?;
        let mut data = event.data(now.url.as_deref());
        if let Some(send_id) = self.sessions.current().and_then(|it| it.send_id) {
            data.insert("conversion_send_id".into(), send_id.into());
        }
        self.report(custom_event::EVENT_TYPE, data, now)
    }

    /// During a remote switch-off the screen is remembered but not reported, so that the time after
    /// it counts for the right screen.
    fn show_screen(&self, name: Option<String>, now: &Moment) -> Result<()> {
        let _recording = self.recording.lock();
        if !self.core.privacy.is_enabled(Feature::Analytics) {
            if self.core.privacy.chosen().contains(&Feature::Analytics) {
                self.presence.lock().screen.show(name, now.now_ms);
            }
            return Err(Error::AnalyticsDisabled);
        }
        self.core
            .app_events
            .emit(AppEvent::ScreenView { name: name.clone() });
        let visit = self.presence.lock().screen.show(name, now.now_ms);
        match visit {
            Some(visit) => self.report_visit(&visit, now),
            None => Ok(()),
        }
    }

    fn report_visit(&self, visit: &Visit, now: &Moment) -> Result<()> {
        self.report(SCREEN_TRACKING, screen_visit(visit), now)
            .map(drop)
    }

    pub fn identifiers(&self) -> Result<Identifiers> {
        Ok(self
            .core
            .storage
            .read(identifiers::KEY)?
            .unwrap_or_default())
    }

    pub fn edit_identifiers(
        &self,
        edit: impl FnOnce(&Identifiers) -> Result<Identifiers>,
        now: &Moment,
    ) -> Result<()> {
        let _recording = self.require_enabled()?;
        let before = self.identifiers()?;
        let after = edit(&before)?;
        if before == after {
            return Ok(());
        }
        self.core.storage.write(identifiers::KEY, &after)?;
        let data = after.into_iter().map(|(k, v)| (k, v.into())).collect();
        self.enqueue_event(ASSOCIATE_IDENTIFIERS, data, now);
        Ok(())
    }

    fn record_usage(&self, usage: &MeteredUsage, now: &Moment) -> Result<()> {
        let _recording = self.recording.lock();
        let enabled = self.core.privacy.enabled();
        if enabled.is_empty() {
            drop(self.require_enabled()?);
        }
        if usage.product.is_empty() || !self.delivery.accepts_usage() {
            tracing::debug!(usage.event_id, "metered usage not reported");
            return Ok(());
        }
        let mut record = Record {
            id: usage.event_id.clone(),
            device: None,
            contact: usage.contact_id.clone().or_else(|| now.contact.clone()),
            body: usage_entry(usage),
        };
        if !enabled.contains(&Feature::Analytics) {
            anonymize_usage(&mut record);
        }
        self.delivery.enqueue(Lane::Usage, record);
        Ok(())
    }

    /// A session that begins is reported at once, or as soon as there is a channel.
    fn arrive(self: &Arc<Self>, now: &Moment, is_start: bool) {
        let _recording = self.recording.lock();
        if !self.sessions.arrive(now.now_ms, is_start) {
            return;
        }
        if self.identity.has_channel() {
            self.report_session(now.now_ms);
            return;
        }
        let report = report_session_with_channel(
            self.core.clock.clone(),
            self.core.privacy.changes(),
            self.identity.clone(),
            Arc::downgrade(self),
        );
        *self.session_report.lock() = Some(self.core.runtime.spawn(report));
    }

    /// For the Web SDK a run begins with the creation of the channel. So that is the time it
    /// reports, and analytics have to be on then.
    fn report_session(&self, now_ms: i64) {
        let _recording = self.recording.lock();
        let Some(session) = self.sessions.take_unreported() else {
            return;
        };
        if self.require_enabled().is_ok() {
            let mut fields = Map::new();
            fields.insert("session_id".into(), session.id.into());
            if let Some(send_id) = session.send_id {
                fields.insert("send_id".into(), send_id.into());
            }
            self.report_web_event("session", fields, now_ms);
        }
    }

    pub fn report_web_event(&self, event_type: &str, fields: Map<String, Value>, now_ms: i64) {
        let id = Uuid::new_v4().to_string();
        let mut body = json!({
            "event_type": event_type,
            "event_id": id,
            "occurred": iso8601(now_ms),
        });
        if let Value::Object(body) = &mut body {
            body.extend(fields);
        }
        body["channel"] = channel_block(
            &self.core.locale.get(),
            self.identity.is_push_opted_in(),
            &self.core.config.app_version,
        );
        self.delivery.enqueue(
            Lane::WebEvents,
            Record {
                id,
                device: None,
                contact: None,
                body,
            },
        );
    }
}
