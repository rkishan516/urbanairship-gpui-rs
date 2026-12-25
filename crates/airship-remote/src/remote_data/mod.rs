mod engine;
mod record;
#[cfg(test)]
mod recovery_tests;
mod source;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use airship_core::{
    ContactId, CoreContext, Error, PrivacyObservation, Result,
    runtime::TaskGuard,
    seams::{Identity, RemoteDataFeed, RemoteDataInfo, RemoteDataSnapshot, RemoteDataSource},
};
use async_trait::async_trait;
use parking_lot::Mutex;
use tokio::sync::watch;

use crate::{app_config::AppConfig, wait::within_limit};
use engine::Engine;
pub use engine::restore_remote_switches;
use source::Freshness;

/// Content Airship delivers to this installation and its contact, kept fresh in the background.
#[derive(Clone)]
pub struct RemoteData(Arc<Handle>);

struct Handle {
    engine: Arc<Engine>,
    tasks: Mutex<Vec<TaskGuard>>,
    _privacy: PrivacyObservation,
}

impl RemoteData {
    /// Loads the cached listing and applies its app config. Nothing is fetched yet.
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Result<Self> {
        let engine = Arc::new(Engine::new(core, identity)?);
        Ok(Self(Arc::new(Handle {
            _privacy: engine.observe_privacy(),
            engine,
            tasks: Mutex::default(),
        })))
    }

    /// Refreshes as soon as there is a channel, then on every trigger until the last handle is
    /// dropped.
    pub fn start(&self) {
        let mut tasks = self.0.tasks.lock();
        if !tasks.is_empty() {
            return;
        }
        let engine = &self.0.engine;
        let runtime = &engine.core.runtime;
        tasks.push(runtime.spawn(engine.clone().follow_triggers()));
        for source in [RemoteDataSource::App, RemoteDataSource::Contact] {
            tasks.push(runtime.spawn(engine.clone().keep_fresh(source)));
        }
    }

    /// Asks the server for changes even if the listing is current.
    pub async fn refresh(&self) -> Result<()> {
        let engine = self.0.engine.clone();
        engine.mark_stale(RemoteDataSource::App);
        engine.mark_stale(RemoteDataSource::Contact);
        let runtime = engine.core.runtime.clone();
        runtime.run(async move { engine.refresh_all().await }).await
    }

    /// The listing after a refresh, if one is due. When the refresh fails or is slow the cached
    /// listing is returned. It is an error if there has never been one, while data collection is
    /// off, or before the app asked for a channel.
    pub async fn latest(&self) -> Result<Arc<RemoteDataSnapshot>> {
        let refreshed = self.refresh_if_due().await;
        let snapshot = self.snapshot();
        match refreshed {
            Err(error @ (Error::DataCollectionDisabled | Error::MissingChannel)) => Err(error),
            Err(error) if !self.has_app_listing() => Err(error),
            _ => Ok(snapshot),
        }
    }

    /// Settings Airship controls for the project. Holds defaults until a listing is loaded.
    pub fn app_config(&self) -> watch::Receiver<AppConfig> {
        self.0.engine.app_config.subscribe()
    }

    /// Call when the contact id changes. Drops the previous contact's content at once.
    pub fn contact_changed(&self, contact_id: &ContactId) {
        self.0.engine.expect_contact(contact_id);
    }

    pub(crate) fn snapshot(&self) -> Arc<RemoteDataSnapshot> {
        self.0.engine.forget_former_reader();
        self.0.engine.snapshot.borrow().clone()
    }

    pub(crate) fn has_app_listing(&self) -> bool {
        self.0
            .engine
            .source(RemoteDataSource::App)
            .state
            .lock()
            .record
            .is_some()
    }

    pub(crate) fn is_data_collection_enabled(&self) -> bool {
        self.0.engine.core.privacy.is_data_collection_enabled()
    }

    /// Whether nothing speaks for another look at the app listing yet.
    pub(crate) fn is_app_listing_current(&self) -> bool {
        !self.0.engine.is_due(RemoteDataSource::App)
    }

    /// Stops waiting after a while, but the refresh itself goes on.
    pub(crate) async fn refresh_if_due(&self) -> Result<()> {
        let engine = self.0.engine.clone();
        let CoreContext { runtime, clock, .. } = engine.core.clone();
        let refresh = runtime.run(async move { engine.refresh_all().await });
        // The timer needs the SDK's runtime, whoever awaits this.
        runtime
            .run(async move { within_limit(&*clock, refresh).await })
            .await
    }
}

#[async_trait]
impl RemoteDataFeed for RemoteData {
    fn watch(&self) -> watch::Receiver<Arc<RemoteDataSnapshot>> {
        self.0.engine.snapshot.subscribe()
    }

    /// A failed refresh is not evidence of a change, so content stays current while offline.
    async fn is_current(&self, info: &RemoteDataInfo) -> bool {
        let _ = self.refresh_if_due().await;
        let engine = &self.0.engine;
        engine.freshness(info.source) != Freshness::Outdated
            && engine
                .source(info.source)
                .state
                .lock()
                .record
                .as_ref()
                .is_some_and(|record| record.info == *info)
    }

    async fn mark_outdated(&self, info: &RemoteDataInfo) {
        let engine = &self.0.engine;
        {
            let mut state = engine.source(info.source).state.lock();
            if state.record.as_ref().is_none_or(|r| r.info != *info) {
                return;
            }
            state.refetch_whole = true;
        }
        engine.mark_stale(info.source);
        let _ = self.refresh_if_due().await;
    }
}
