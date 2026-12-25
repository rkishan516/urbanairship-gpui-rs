use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
    time::Duration,
};

use airship_analytics::Analytics;
use airship_automation::{InAppAutomation, ScheduleState};
use airship_channel::{AirshipIdentity, Channel, Contact};
use airship_core::{
    ChannelId, Config, CoreContext, Error, EventStream, Feature, LocaleManager, PermissionStatus,
    PermissionsManager, PrivacyManager, Result,
    runtime::TaskGuard,
    seams::{ContactInfo, RemoteDataFeed, RemoteDataSource},
};
use airship_remote::{FeatureFlags, RemoteData};
use parking_lot::Mutex;
use tokio::sync::watch;
use url::Url;

use crate::{
    actions::Actions, builder::AirshipBuilder, embedded::EmbeddedViews, navigation::Links,
    navigation::NavigationHandler, preferences::PreferenceCenters, push::Push, scene::Scenes,
    schedules::LocalSchedules,
};

/// The Airship SDK. Clones share one instance, which stops when the last of them is dropped.
///
/// Async methods may be awaited on any executor. Work they started goes on if the future is
/// dropped.
#[derive(Clone)]
pub struct Airship(Arc<Inner>);

/// An [`Airship`] that does not keep the SDK running. For handlers and actions the SDK itself
/// holds on to.
#[derive(Clone)]
pub struct WeakAirship(Weak<Inner>);

pub(crate) struct Parts {
    pub core: CoreContext,
    pub identity: Arc<AirshipIdentity>,
    pub channel: Channel,
    pub contact: Contact,
    pub contact_changes: EventStream<ContactInfo>,
    pub analytics: Analytics,
    pub remote: RemoteData,
    pub schedules: LocalSchedules,
    pub links: Links,
    pub actions: Actions,
    pub scenes: Scenes,
    pub in_app: InAppAutomation,
    pub embedded: EmbeddedViews,
    pub feature_flags: FeatureFlags,
    pub preference_centers: PreferenceCenters,
    pub push: Push,
}

struct Inner {
    /// First, so that the tasks stop before what they work with is dropped. No task holds this
    /// struct, or it would never be dropped.
    phase: Mutex<Phase>,
    /// `None` until the app decided. `Ok` once started.
    started: watch::Sender<Option<Result<()>>>,
    core: CoreContext,
    identity: Arc<AirshipIdentity>,
    channel: Channel,
    contact: Contact,
    analytics: Analytics,
    remote: RemoteData,
    schedules: LocalSchedules,
    links: Links,
    actions: Actions,
    scenes: Scenes,
    in_app: InAppAutomation,
    embedded: EmbeddedViews,
    feature_flags: FeatureFlags,
    preference_centers: PreferenceCenters,
    push: Push,
}

enum Phase {
    Built {
        contact_changes: EventStream<ContactInfo>,
    },
    Running {
        _tasks: Vec<TaskGuard>,
    },
    ShutDown,
}

impl Airship {
    /// An SDK that keeps its data in the configured directory and talks to Airship.
    pub fn builder(config: Config) -> AirshipBuilder {
        AirshipBuilder::from_config(config)
    }

    /// For an app that brings its own runtime, clock, storage or HTTP transport.
    pub fn builder_with(core: CoreContext) -> AirshipBuilder {
        AirshipBuilder::from_core(core)
    }

    pub(crate) fn new(parts: Parts) -> Self {
        Self(Arc::new(Inner {
            phase: Mutex::new(Phase::Built {
                contact_changes: parts.contact_changes,
            }),
            started: watch::Sender::default(),
            core: parts.core,
            identity: parts.identity,
            channel: parts.channel,
            contact: parts.contact,
            analytics: parts.analytics,
            remote: parts.remote,
            schedules: parts.schedules,
            links: parts.links,
            actions: parts.actions,
            scenes: parts.scenes,
            in_app: parts.in_app,
            embedded: parts.embedded,
            feature_flags: parts.feature_flags,
            preference_centers: parts.preference_centers,
            push: parts.push,
        }))
    }

    /// Starts everything. Returns at once, whether or not the network is there. Later calls do
    /// nothing.
    ///
    /// Set handlers and delegates before this. The channel is only created by
    /// [`create`](Self::create), [`register`](Self::register) or [`Channel::create`], and known
    /// from then on.
    pub fn start(&self) {
        let inner = &self.0;
        let mut phase = inner.phase.lock();
        let contact_changes = match std::mem::replace(&mut *phase, Phase::ShutDown) {
            Phase::Built { contact_changes } => contact_changes,
            other => {
                *phase = other;
                return;
            }
        };
        let runtime = &inner.core.runtime;
        let (remote, analytics) = (inner.remote.clone(), inner.analytics.clone());
        let mut tasks = vec![
            runtime.spawn(follow_app_config(remote.clone(), analytics)),
            runtime.spawn(follow_contact(
                remote,
                inner.analytics.clone(),
                inner.contact.id(),
                contact_changes,
            )),
        ];
        inner.remote.start();
        inner.in_app.start();
        inner.analytics.app_init();
        tasks.extend(inner.push.start());
        *phase = Phase::Running { _tasks: tasks };
        // Under the lock, so that a shutdown has the last word.
        inner.started.send_replace(Some(Ok(())));
        drop(phase);
        self.forget_finished_schedules();
    }

    /// Resolves once [`start`](Self::start) was called. Does not wait for the network or for a
    /// channel. Fails with [`Error::Shutdown`] after a [`shutdown`](Self::shutdown).
    pub fn ready(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let mut started = self.0.started.subscribe();
        async move {
            match started.wait_for(Option::is_some).await.as_deref() {
                Ok(Some(outcome)) => outcome.clone(),
                _ => Err(Error::Shutdown),
            }
        }
    }

    /// Sends the edits and events that are queued, those of a message still on screen among them.
    /// Stops reacting to pushes and to changes of the contact and the configuration, and releases
    /// the app's actions and navigation handler.
    ///
    /// The app is shut down whatever this returns. An error only tells why something could not be
    /// sent: [`Error::Timeout`] once `limit` has passed, [`Error::Network`] at once while offline,
    /// and [`Error::Http`] when the server refuses. That is sent in the next run, unless the
    /// server rejected it for what it says. A push that arrives from now on is delivered to the
    /// next run.
    ///
    /// The other tasks stop when the last handle to the SDK or to one of its parts is dropped.
    pub async fn shutdown(self, limit: Duration) -> Result<()> {
        let inner = &self.0;
        // First, while the tasks that pass on the pushes received so far still run.
        inner.push.stop_receiving();
        let phase = {
            let mut phase = inner.phase.lock();
            inner.started.send_replace(Some(Err(Error::Shutdown)));
            std::mem::replace(&mut *phase, Phase::ShutDown)
        };
        inner.actions.unregister_all();
        inner.links.set_handler(None);

        let (identity, analytics) = (inner.identity.clone(), inner.analytics.clone());
        let clock = inner.core.clock.clone();
        let in_app_reports = inner.in_app.flush();
        let flush = async move {
            let _running = phase;
            let send = async {
                let reports = in_app_reports.await;
                let edits = identity.flush().await;
                // Last, because an event waits for the contact it belongs to.
                let events = analytics.flush(limit).await;
                reports.and(edits).and(events)
            };
            tokio::select! {
                biased;
                result = send => result,
                () = clock.sleep(limit) => Err(Error::Timeout),
            }
        };
        inner.core.runtime.run(flush).await
    }

    /// A handle that does not keep the SDK running.
    pub fn downgrade(&self) -> WeakAirship {
        WeakAirship(Arc::downgrade(&self.0))
    }

    /// Creates the channel without asking for push, or returns the one there is.
    pub async fn create(&self) -> Result<ChannelId> {
        self.0.channel.create().await
    }

    /// Opts in to push, asking for permission if need be, and creates the channel.
    pub async fn register(&self) -> Result<ChannelId> {
        self.0.push.register().await?;
        self.0.channel.id().ok_or(Error::MissingChannel)
    }

    /// Whether [`register`](Self::register) has a chance.
    ///
    /// It has none without a push service and a VAPID key, while the push feature is off, or after
    /// the user denied the permission.
    pub async fn can_register(&self) -> bool {
        self.0.push.is_supported()
            && self.0.core.privacy.is_enabled(Feature::Push)
            && self.0.push.permission().await != PermissionStatus::Denied
    }

    /// Whether any privacy feature is on. None is while Airship has switched all of them off
    /// remotely, and at the first start of an app that starts with
    /// [`data_collection_opt_in`](airship_core::ConfigBuilder::data_collection_opt_in), until the
    /// app turns on data collection or a single feature.
    pub fn is_data_collection_enabled(&self) -> bool {
        self.0.core.privacy.is_data_collection_enabled()
    }

    /// Turns all privacy features on, or all of them off, as the Web SDK's
    /// `setDataCollectionEnabled` does. The choice is kept for the next start.
    ///
    /// Turning it off deletes what is stored: events and edits that were not sent yet, and what was
    /// cached about the user. Turning it on again does not bring them back.
    ///
    /// Turning it on fails with [`Error::AnalyticsDisabled`], and changes nothing, in an app that
    /// rules out analytics with
    /// [`disable_analytics`](airship_core::ConfigBuilder::disable_analytics). Such an app turns on
    /// the other features by name, through [`privacy`](Self::privacy).
    pub fn set_data_collection_enabled(&self, is_enabled: bool) -> Result<()> {
        self.0.core.privacy.set_data_collection_enabled(is_enabled)
    }

    /// The app's window became active. Call it at the first activation too.
    pub fn foreground(&self) {
        self.0.push.check_again();
        self.forget_finished_schedules();
        // Analytics tells the others, once its session is there for their events.
        self.0.analytics.foreground();
    }

    /// No window of the app is active any more. Ends the current screen visit, which resumes with
    /// [`foreground`](Self::foreground).
    pub fn background(&self) {
        self.0.analytics.background();
    }

    /// The user sees this screen now.
    pub async fn track_screen(&self, name: &str) -> Result<()> {
        self.0.analytics.track_screen(name).await
    }

    /// The user left the screen for one without a name.
    pub async fn clear_screen(&self) -> Result<()> {
        self.0.analytics.clear_screen().await
    }

    /// Where the user is, for automations that wait for a URL. A relative URL that the SDK opens
    /// starts from this address, unless the navigation handler has a base of its own. Every custom
    /// event without an interaction id also carries this address to Airship, with its query and
    /// fragment, as it carries the address of the page on the web. Each call counts as one visit,
    /// also with the same URL.
    pub fn set_url(&self, url: &Url) {
        self.0.analytics.set_url(url.as_str());
        self.0.in_app.set_url(url);
        self.0.links.set_page(url);
    }

    /// Asked first whenever the SDK opens a URL. What it refuses goes to the
    /// [`AppHost`](crate::AppHost).
    pub fn set_navigation_handler(&self, handler: Option<Arc<dyn NavigationHandler>>) {
        self.0.links.set_handler(handler);
    }

    /// This installation, with its tags, attributes and subscription lists.
    pub fn channel(&self) -> &Channel {
        &self.0.channel
    }

    /// The person behind the channel, who may have other channels too.
    pub fn contact(&self) -> &Contact {
        &self.0.contact
    }

    /// Custom events, screens and associated identifiers.
    pub fn analytics(&self) -> &Analytics {
        &self.0.analytics
    }

    /// Which features the SDK may use.
    pub fn privacy(&self) -> &PrivacyManager {
        &self.0.core.privacy
    }

    /// The language and country that the SDK reports and shows messages for.
    pub fn locale(&self) -> &LocaleManager {
        &self.0.core.locale
    }

    /// Asks the app's delegates for permissions, such as for notifications.
    pub fn permissions(&self) -> &PermissionsManager {
        &self.0.core.permissions
    }

    /// Push notifications.
    pub fn push(&self) -> &Push {
        &self.0.push
    }

    /// What pushes, messages and buttons can start.
    pub fn actions(&self) -> &Actions {
        &self.0.actions
    }

    /// Connects scenes to the SDK, for an app that draws them itself.
    pub fn scenes(&self) -> &Scenes {
        &self.0.scenes
    }

    /// Feature flags.
    pub fn feature_flags(&self) -> &FeatureFlags {
        &self.0.feature_flags
    }

    /// The project's preference centers.
    pub fn preference_centers(&self) -> &PreferenceCenters {
        &self.0.preference_centers
    }

    /// When and whether in-app messages show.
    pub fn in_app(&self) -> &InAppAutomation {
        &self.0.in_app
    }

    /// Messages for places inside the app.
    pub fn embedded(&self) -> &EmbeddedViews {
        &self.0.embedded
    }

    /// The same parts, grouped the way the web SDK groups them.
    pub fn components(&self) -> Components<'_> {
        Components {
            embedded_views: self.embedded(),
            feature_flags: self.feature_flags(),
            in_app_automation: self.in_app(),
            preference_centers: self.preference_centers(),
        }
    }

    /// What the app configured.
    pub fn config(&self) -> &Config {
        &self.0.core.config
    }

    /// Shared services, for code that extends the SDK.
    pub fn core(&self) -> &CoreContext {
        &self.0.core
    }

    fn forget_finished_schedules(&self) {
        let (in_app, schedules) = (self.0.in_app.clone(), self.0.schedules.clone());
        drop(self.0.core.runtime.run(async move {
            let states = in_app.schedules().await?;
            let finished: BTreeSet<_> = states
                .into_iter()
                .filter(|schedule| schedule.state == ScheduleState::Finished)
                .map(|schedule| schedule.id)
                .collect();
            schedules
                .prune(&finished)
                .inspect_err(|error| tracing::warn!(%error, "finished schedules not removed"))
        }));
    }
}

impl WeakAirship {
    /// `None` once the last [`Airship`] is gone.
    pub fn upgrade(&self) -> Option<Airship> {
        self.0.upgrade().map(Airship)
    }
}

/// The four components of the web SDK. See [`Airship::components`].
#[derive(Clone, Copy)]
pub struct Components<'a> {
    /// [`Airship::embedded`].
    pub embedded_views: &'a EmbeddedViews,
    /// [`Airship::feature_flags`].
    pub feature_flags: &'a FeatureFlags,
    /// [`Airship::in_app`].
    pub in_app_automation: &'a InAppAutomation,
    /// [`Airship::preference_centers`].
    pub preference_centers: &'a PreferenceCenters,
}

/// Usage is held back until the project's configuration is known. Until then "disabled" is only
/// a default, and passing it on would discard usage from an offline start.
async fn follow_app_config(remote: RemoteData, analytics: Analytics) {
    let mut config = remote.app_config();
    let mut listing = remote.watch();
    loop {
        let is_config_known = listing
            .borrow_and_update()
            .payloads
            .iter()
            .any(|payload| payload.info.source == RemoteDataSource::App);
        let is_enabled = config.borrow_and_update().metered_usage_enabled;
        if is_config_known {
            analytics.set_metered_usage_enabled(is_enabled);
        }
        let changed = tokio::select! {
            changed = config.changed() => changed,
            changed = listing.changed() => changed,
        };
        if changed.is_err() {
            return;
        }
    }
}

async fn follow_contact(
    remote: RemoteData,
    analytics: Analytics,
    current: Option<airship_core::ContactId>,
    mut changes: EventStream<ContactInfo>,
) {
    if let Some(contact_id) = current {
        remote.contact_changed(&contact_id);
    }
    while let Some(contact) = changes.recv().await {
        remote.contact_changed(&contact.contact_id);
        analytics.contact_changed();
    }
}
