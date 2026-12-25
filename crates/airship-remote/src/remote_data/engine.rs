//! Fetches, stores and publishes both sources of remote data.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use airship_core::{
    ApiRequest, Auth, ContactId, CoreContext, Error, Feature, FeatureSet, HttpResponse,
    PARITY_VERSION, PrivacyObservation, Result, StorageExt,
    seams::{
        AppEvent, Identity, RemoteDataInfo, RemoteDataPayload, RemoteDataSnapshot, RemoteDataSource,
    },
};
use parking_lot::MutexGuard;
use tokio::sync::watch;

use super::{
    record::{Record, RecordKey, http_date, parse_payloads},
    source::{Freshness, Source, State},
};
use crate::{
    app_config::AppConfig,
    wait::{MAX_WAIT, time_left, within, within_limit},
};

const RANDOM_VALUE_KEY: &str = "remote_data.random_value";
const RANDOM_VALUES: u16 = 10_000;
const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// The listing of the app does without the contact after this long.
const APP_PATIENCE: Duration = Duration::from_secs(5);

pub(super) struct Engine {
    pub core: CoreContext,
    pub identity: Arc<dyn Identity>,
    random_value: u16,
    is_random_value_stored: AtomicBool,
    app: Source,
    contact: Arc<Source>,
    is_foreground: AtomicBool,
    first_refresh_ended: AtomicBool,
    pub snapshot: watch::Sender<Arc<RemoteDataSnapshot>>,
    pub app_config: watch::Sender<AppConfig>,
}

impl Engine {
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Result<Self> {
        let random_value = core.storage.read(RANDOM_VALUE_KEY).unwrap_or_default();
        let engine = Self {
            is_random_value_stored: AtomicBool::new(random_value.is_some()),
            random_value: random_value.unwrap_or_else(|| rand::random_range(0..RANDOM_VALUES)),
            core,
            identity,
            app: Source::default(),
            contact: Arc::default(),
            is_foreground: AtomicBool::new(true),
            first_refresh_ended: AtomicBool::new(false),
            snapshot: watch::Sender::default(),
            app_config: watch::Sender::default(),
        };
        if let Some(record) = stored_app_listing(&engine.core) {
            engine.apply_app_config(&record.payloads);
            engine.app.state.lock().record = Some(record);
        }
        if engine.contact_source_enabled() {
            let current = engine.identity.reader_contact_id();
            let mut state = engine.contact.state.lock();
            state.record = stored(&engine.core, RemoteDataSource::Contact);
            state.contact_id = state
                .record
                .as_ref()
                .and_then(|record| record.info.contact_id.clone());
            // The last run may have ended between a change of contact and the end of its listing.
            if current.is_some() && state.contact_id != current {
                engine.drop_contact_record(state);
            }
        }
        engine.publish();
        Ok(engine)
    }

    /// Deletes the stored listing of the contact at once when contacts are given up, and now if they
    /// were before.
    pub fn observe_privacy(&self) -> PrivacyObservation {
        let (storage, contact) = (self.core.storage.clone(), self.contact.clone());
        let forget = move |chosen: &FeatureSet| {
            if chosen.contains(&Feature::Contacts) {
                return;
            }
            // Held so that a refresh does not store the listing again.
            let mut state = contact.state.lock();
            // Contacts that come back are no change of contact.
            state.contact_id = None;
            if let Err(error) = storage.remove(storage_key(RemoteDataSource::Contact)) {
                tracing::warn!(%error, "could not delete contact remote data");
            }
            // The refresh loop drops the copy in memory.
            contact.wake.notify_one();
        };
        let privacy = &self.core.privacy;
        let observation = privacy.observe(forget.clone());
        forget(&privacy.chosen());
        observation
    }

    pub fn source(&self, source: RemoteDataSource) -> &Source {
        match source {
            RemoteDataSource::App => &self.app,
            RemoteDataSource::Contact => &self.contact,
        }
    }

    pub fn freshness(&self, source: RemoteDataSource) -> Freshness {
        let locale = self.core.locale.get();
        self.source(source)
            .state
            .lock()
            .freshness(self.core.clock.now_ms(), |key| {
                key.sdk_version == PARITY_VERSION
                    && key.random_value == self.random_value
                    && key.locale == locale
            })
    }

    fn contact_source_enabled(&self) -> bool {
        self.app_config.borrow().fetch_contact_remote_data
            && self.core.privacy.is_enabled(Feature::Contacts)
    }

    /// Remote switches alone never stop refreshes, or Airship could not lift them again.
    fn may_fetch(&self) -> bool {
        let privacy = &self.core.privacy;
        !privacy.chosen().is_empty()
            && (!privacy.enabled().is_empty()
                || !self.app_config.borrow().disabled_features.is_empty())
    }

    fn interval(&self) -> Duration {
        self.core
            .config
            .remote_data_refresh_interval
            .max(MIN_INTERVAL)
    }

    fn interval_left(&self, source: RemoteDataSource) -> Option<Duration> {
        let state = self.source(source).state.lock();
        let fetched_at_ms = state.record.as_ref()?.fetched_at_ms;
        let now_ms = self.core.clock.now_ms();
        Some(time_left(fetched_at_ms, self.interval(), now_ms))
    }

    pub fn is_due(&self, source: RemoteDataSource) -> bool {
        self.freshness(source) != Freshness::Current
            || self
                .interval_left(source)
                .is_none_or(|left| left == Duration::ZERO)
    }

    /// Fetches `source` if it is due. The app record, once there is one, outlives any failure.
    pub async fn refresh(&self, source: RemoteDataSource) -> Result<()> {
        let _turn = self.source(source).in_flight.lock().await;
        loop {
            if let Some(result) = self.attempt(source).await {
                return result;
            }
        }
    }

    /// `None` if the contact changed meanwhile, and the listing of the new one is to be fetched.
    async fn attempt(&self, source: RemoteDataSource) -> Option<Result<()>> {
        let slot = self.source(source);
        if source == RemoteDataSource::Contact && !self.contact_source_enabled() {
            self.drop_contact_record(slot.state.lock());
            return Some(Ok(()));
        }
        if !self.may_fetch() {
            return Some(Err(Error::DataCollectionDisabled));
        }
        if !self.identity.is_channel_expected() {
            return Some(Err(Error::MissingChannel));
        }
        if let Some(error) = slot.state.lock().backing_off(self.core.clock.now_ms()) {
            return Some(Err(error));
        }
        let settled = match source {
            RemoteDataSource::App => {
                // Another contact would make the listing stale as soon as it is there.
                if self.is_due(source) {
                    let _ = self.settle_contact(APP_PATIENCE).await;
                }
                Ok(())
            }
            RemoteDataSource::Contact => self.settle_contact(MAX_WAIT).await,
        };
        let (demand, contact_id) = {
            let mut state = slot.state.lock();
            (state.begin(), state.contact_id.clone())
        };
        if settled.is_ok() && !self.is_due(source) {
            slot.state.lock().recovered();
            return Some(Ok(()));
        }
        let result = match settled {
            Ok(()) => self.fetch(source).await,
            Err(error) => Err(error),
        }
        .and_then(|record| self.keep(record, demand));
        if let Err(error) = &result {
            tracing::debug!(%error, ?source, "remote data refresh failed");
            let mut state = slot.state.lock();
            if contact_id.is_some() && state.contact_id != contact_id && state.may_ask_again() {
                return None;
            }
            state.failed(error.clone(), self.core.clock.now_ms());
        }
        if source == RemoteDataSource::App {
            self.first_refresh_ended.store(true, Ordering::Release);
        }
        self.publish();
        Some(result)
    }

    /// Holds the state for the whole step, so a contact change or an opt-out comes either before
    /// it, and the record is refused, or after it, and the record is deleted.
    fn keep(&self, record: Record, demand: u64) -> Result<()> {
        let source = record.info.source;
        let payloads = record.payloads.clone();
        {
            let mut state = self.source(source).state.lock();
            if source == RemoteDataSource::Contact
                && !self.core.privacy.is_enabled(Feature::Contacts)
            {
                return Ok(());
            }
            if source == RemoteDataSource::Contact && state.contact_id != record.info.contact_id {
                return Err(Error::InvalidResponse(
                    "the contact changed during the refresh".into(),
                ));
            }
            if let Err(error) = self.core.storage.write(storage_key(source), &record) {
                tracing::warn!(%error, ?source, "could not cache remote data");
            }
            state.succeeded(record, demand);
        }
        if source == RemoteDataSource::App {
            self.apply_app_config(&payloads);
        }
        Ok(())
    }

    /// Refreshes whatever is due. Contact data is best effort and never fails the call.
    pub async fn refresh_all(&self) -> Result<()> {
        let (app, contact) = tokio::join!(
            self.refresh(RemoteDataSource::App),
            self.refresh(RemoteDataSource::Contact)
        );
        // The app listing may just have switched contact data on.
        if contact.is_ok() {
            let _ = self.refresh(RemoteDataSource::Contact).await;
        }
        app
    }

    /// Finds out whose listing is needed, and discards the one of a previous contact.
    async fn settle_contact(&self, limit: Duration) -> Result<()> {
        let contact = async {
            self.identity.channel_id().await?;
            if self.contact_source_enabled() && self.is_due(RemoteDataSource::Contact) {
                // First, because Airship may name another contact with a new token.
                self.identity.contact_token().await?;
            }
            self.identity.contact().await
        };
        let contact = within(&*self.core.clock, limit, contact).await?;
        self.expect_contact(&contact.contact_id);
        Ok(())
    }

    async fn fetch(&self, source: RemoteDataSource) -> Result<Record> {
        match source {
            RemoteDataSource::App => {
                let app_key = &self.core.config.app_key;
                let path = format!("/api/remote-data/app/{app_key}/web/");
                self.fetch_listing(app_key.clone(), path, None, Auth::App)
                    .await
            }
            RemoteDataSource::Contact => {
                let wanted = self.contact.state.lock().contact_id.clone();
                let contact_id = wanted.ok_or(Error::Timeout)?;
                self.fetch_contact_listing(&contact_id).await
            }
        }
    }

    async fn fetch_contact_listing(&self, contact_id: &ContactId) -> Result<Record> {
        let token = self.token_of(contact_id).await?;
        match self.fetch_as_contact(contact_id, token.clone()).await {
            Err(error) if error.status() == Some(401) => {
                self.identity.expire_contact_token(&token).await;
                let token = self.token_of(contact_id).await?;
                self.fetch_as_contact(contact_id, token).await
            }
            result => result,
        }
    }

    async fn token_of(&self, contact_id: &ContactId) -> Result<String> {
        let (owner, token) = within_limit(&*self.core.clock, self.identity.contact_token()).await?;
        if owner != *contact_id {
            return Err(Error::Validation("the contact changed meanwhile".into()));
        }
        Ok(token)
    }

    async fn fetch_as_contact(&self, contact_id: &ContactId, token: String) -> Result<Record> {
        self.fetch_listing(
            contact_id.to_string(),
            format!("/api/remote-data-contact/web/{contact_id}"),
            Some(contact_id.clone()),
            Auth::Bearer(token),
        )
        .await
    }

    /// The value places this installation in a stable slot for server-side percentage rollouts. It
    /// is stored with the first request that carries it, and not before the user allows one.
    fn keep_random_value(&self) {
        if self.is_random_value_stored.load(Ordering::Relaxed) {
            return;
        }
        match self
            .core
            .storage
            .write(RANDOM_VALUE_KEY, &self.random_value)
        {
            Ok(()) => self.is_random_value_stored.store(true, Ordering::Relaxed),
            Err(error) => tracing::warn!(%error, "random value for remote data not stored"),
        }
    }

    async fn fetch_listing(
        &self,
        source_id: String,
        path: String,
        contact_id: Option<ContactId>,
        auth: Auth,
    ) -> Result<Record> {
        let source = match contact_id {
            Some(_) => RemoteDataSource::Contact,
            None => RemoteDataSource::App,
        };
        self.keep_random_value();
        let key = RecordKey {
            source_id,
            sdk_version: PARITY_VERSION.to_owned(),
            random_value: self.random_value,
            locale: self.core.locale.get(),
        };
        let mut query = vec![
            ("sdk_version", key.sdk_version.clone()),
            ("random_value", key.random_value.to_string()),
        ];
        if let Some(country) = key.locale.country() {
            query.push(("language", key.locale.language().to_owned()));
            query.push(("country", country.to_owned()));
        }
        let previous = {
            let state = self.source(source).state.lock();
            state
                .record
                .clone()
                .filter(|record| record.key == key && !state.refetch_whole)
        };

        let mut request = ApiRequest::get(path.as_str()).auth(auth);
        for (name, value) in &query {
            request = request.query(name, value);
        }
        if let Some(since) = previous
            .as_ref()
            .and_then(|record| record.info.last_modified.as_ref())
        {
            request = request.header("If-Modified-Since", since);
        }
        let started_at_ms = self.core.clock.now_ms();
        let response = self.core.api.send(request).await?;
        let fetched_at_ms = self.core.clock.now_ms();
        if response.status == 304
            && let Some(previous) = previous
        {
            return Ok(Record {
                fetched_at_ms,
                ..previous
            });
        }
        let asked_wait = response.retry_after(fetched_at_ms).unwrap_or_default();
        let response: HttpResponse = response.into_success().inspect_err(|_| {
            self.source(source).state.lock().asked_to_wait(asked_wait);
        })?;
        let query: Vec<String> = query
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let info = RemoteDataInfo {
            url: format!("{path}?{}", query.join("&")),
            last_modified: Some(
                response
                    .header("Last-Modified")
                    .map_or_else(|| http_date(started_at_ms), str::to_owned),
            ),
            source,
            contact_id,
        };
        Ok(Record {
            payloads: parse_payloads(&response, &info)?,
            key,
            fetched_at_ms,
            info,
        })
    }

    /// Notes who the contact is now and discards a listing that belongs to someone else. The app
    /// listing is looked at again too, because the next user must not act on an old one.
    pub fn expect_contact(&self, contact_id: &ContactId) {
        let mut state = self.contact.state.lock();
        if state.contact_id.as_ref() == Some(contact_id) {
            return;
        }
        let previous = state.contact_id.replace(contact_id.clone());
        self.drop_contact_record(state);
        if previous.is_some() {
            self.mark_stale(RemoteDataSource::App);
            self.mark_stale(RemoteDataSource::Contact);
        }
    }

    /// Nothing tells that another user is about to take over, so readers look.
    pub fn forget_former_reader(&self) {
        let Some(reader) = self.identity.reader_contact_id() else {
            return;
        };
        let state = self.contact.state.lock();
        let owner = state.record.as_ref().map(|it| &it.info.contact_id);
        if owner.is_some_and(|it| it.as_ref() != Some(&reader)) {
            self.drop_contact_record(state);
        }
    }

    fn drop_contact_record(&self, mut state: MutexGuard<'_, State>) {
        if state.record.take().is_none() {
            return;
        }
        if let Err(error) = self
            .core
            .storage
            .remove(storage_key(RemoteDataSource::Contact))
        {
            tracing::warn!(%error, "could not delete contact remote data");
        }
        drop(state);
        self.publish();
    }

    fn apply_app_config(&self, payloads: &[RemoteDataPayload]) {
        let config = AppConfig::from_payloads(payloads);
        let disabled = config.disabled_features.clone();
        let contact_toggled =
            self.app_config.borrow().fetch_contact_remote_data != config.fetch_contact_remote_data;
        self.app_config.send_if_modified(|current| {
            let changed = *current != config;
            *current = config;
            changed
        });
        self.core.privacy.set_remotely_disabled(disabled);
        if contact_toggled {
            self.contact.wake.notify_one();
        }
    }

    fn publish(&self) {
        self.snapshot.send_if_modified(|current| {
            let (app, is_confirmed) = {
                let state = self.app.state.lock();
                (state.record.clone(), state.is_confirmed)
            };
            let contact = self.contact.state.lock().record.clone();
            let next = RemoteDataSnapshot {
                is_loaded: app.is_some() || self.first_refresh_ended.load(Ordering::Acquire),
                is_confirmed,
                payloads: [app, contact]
                    .into_iter()
                    .flatten()
                    .flat_map(|record| record.payloads)
                    .collect(),
            };
            let changed = **current != next;
            if changed {
                *current = Arc::new(next);
            }
            changed
        });
    }

    pub fn mark_stale(&self, source: RemoteDataSource) {
        let slot = self.source(source);
        slot.state.lock().mark_stale();
        slot.wake.notify_one();
    }

    fn wake_all(&self) {
        self.app.wake.notify_one();
        self.contact.wake.notify_one();
    }

    /// Without in-app automation nothing needs the listing of a contact that comes back, until
    /// somebody asks for it.
    fn privacy_changed(&self) {
        self.app.wake.notify_one();
        let privacy = &self.core.privacy;
        if !self.contact_source_enabled() || privacy.is_enabled(Feature::InAppAutomation) {
            self.contact.wake.notify_one();
        }
    }

    /// Keeps `source` fresh until the task is dropped.
    pub async fn keep_fresh(self: Arc<Self>, source: RemoteDataSource) {
        loop {
            // The outcome is kept in the source's state, which decides the next wait.
            let _ = self.refresh(source).await;
            let wait = self.next_refresh_in(source);
            let timer = async {
                match wait {
                    Some(wait) => self.core.clock.sleep(wait).await,
                    None => std::future::pending().await,
                }
            };
            let first_channel = async {
                if self.identity.has_channel() || self.identity.channel_id().await.is_err() {
                    std::future::pending().await
                }
            };
            tokio::select! {
                () = self.source(source).wake.notified() => {}
                () = timer => {}
                () = first_channel => {}
            }
        }
    }

    /// `None` when only a trigger may start the next refresh.
    fn next_refresh_in(&self, source: RemoteDataSource) -> Option<Duration> {
        let enabled = match source {
            RemoteDataSource::App => true,
            RemoteDataSource::Contact => self.contact_source_enabled(),
        };
        if !enabled
            || !self.may_fetch()
            || !self.identity.is_channel_expected()
            || !self.is_foreground.load(Ordering::Acquire)
        {
            return None;
        }
        let retry_in = self
            .source(source)
            .state
            .lock()
            .retry_in(self.core.clock.now_ms());
        retry_in.or_else(|| {
            if self.freshness(source) == Freshness::Current {
                self.interval_left(source)
            } else {
                Some(Duration::ZERO)
            }
        })
    }

    /// Subscribes before returning, so events sent right after `start` are not missed.
    pub fn follow_triggers(self: Arc<Self>) -> impl Future<Output = ()> + Send + 'static {
        let mut locales = self.core.locale.changes();
        let mut privacy = self.core.privacy.changes();
        let mut app_events = self.core.app_events.subscribe();
        async move {
            loop {
                tokio::select! {
                    Some(_) = locales.recv() => {
                        self.mark_stale(RemoteDataSource::App);
                        self.mark_stale(RemoteDataSource::Contact);
                    }
                    Some(_) = privacy.recv() => self.privacy_changed(),
                    Some(event) = app_events.recv() => match event {
                        AppEvent::Foreground => {
                            self.is_foreground.store(true, Ordering::Release);
                            self.wake_all();
                        }
                        AppEvent::Background => self.is_foreground.store(false, Ordering::Release),
                        _ => {}
                    },
                    else => return,
                }
            }
        }
    }
}

/// Applies the switches of the cached app config, so that nothing is sent before
/// [`RemoteData::new`](super::RemoteData::new) for a feature that Airship switched off.
pub fn restore_remote_switches(core: &CoreContext) {
    if let Some(record) = stored_app_listing(core) {
        let config = AppConfig::from_payloads(&record.payloads);
        core.privacy.set_remotely_disabled(config.disabled_features);
    }
}

fn stored_app_listing(core: &CoreContext) -> Option<Record> {
    stored(core, RemoteDataSource::App).filter(|it| it.key.source_id == core.config.app_key)
}

fn stored(core: &CoreContext, source: RemoteDataSource) -> Option<Record> {
    core.storage
        .read(storage_key(source))
        .inspect_err(|error| tracing::warn!(%error, ?source, "ignored cached remote data"))
        .ok()
        .flatten()
}

fn storage_key(source: RemoteDataSource) -> &'static str {
    match source {
        RemoteDataSource::App => "remote_data.app",
        RemoteDataSource::Contact => "remote_data.contact",
    }
}
