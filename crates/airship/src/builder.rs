use std::sync::Arc;

use airship_analytics::Analytics;
use airship_automation::{
    DisplayOutcome, InAppAutomation, InAppMessage, PreparedMessage, Renderer,
};
use airship_channel::AirshipIdentity;
use airship_core::{Config, CoreContext, Error, Result, seams::RemoteDataFeed};
use airship_push::{AutopushTransport, PushManager, PushTransport};
use airship_remote::{FeatureFlags, RemoteData, restore_remote_switches};
use async_trait::async_trait;
use serde_json::{Map, Value};
use url::Url;

use crate::{
    actions::{ActionContext, Actions, BuiltIns},
    airship::{Airship, Parts},
    audience::Audience,
    embedded::EmbeddedViews,
    navigation::{AppHost, Links, NavigationHandler, NoHost},
    preferences::PreferenceCenters,
    push::{Clicks, Push},
    scene::Scenes,
    schedules::LocalSchedules,
};

type MakeRenderer = Box<dyn FnOnce(&Scenes) -> Arc<dyn Renderer> + Send>;

/// Takes what the SDK needs from the app. See [`Airship::builder`].
#[must_use]
pub struct AirshipBuilder {
    base: Base,
    renderer: Option<MakeRenderer>,
    host: Arc<dyn AppHost>,
    navigation: Option<Arc<dyn NavigationHandler>>,
    push: PushService,
}

enum Base {
    Config(Box<Config>),
    Core(CoreContext),
}

enum PushService {
    None,
    Server(Url),
    Custom(Arc<dyn PushTransport>),
}

impl AirshipBuilder {
    pub(crate) fn from_config(config: Config) -> Self {
        Self::new(Base::Config(Box::new(config)))
    }

    pub(crate) fn from_core(core: CoreContext) -> Self {
        Self::new(Base::Core(core))
    }

    fn new(base: Base) -> Self {
        Self {
            base,
            renderer: None,
            host: Arc::new(NoHost),
            navigation: None,
            push: PushService::None,
        }
    }

    /// Shows in-app messages. The renderer gets the [`Scenes`] it connects its scenes with.
    ///
    /// Without one, messages other than embedded ones wait. The SDK runs all actions itself, so
    /// [`Renderer::run_actions`] is never called.
    pub fn renderer<F>(mut self, make: F) -> Self
    where
        F: FnOnce(&Scenes) -> Arc<dyn Renderer> + Send + 'static,
    {
        self.renderer = Some(Box::new(make));
        self
    }

    /// Opens URLs, shares, copies and shows preference centers. Without a host those actions
    /// fail.
    pub fn host(mut self, host: Arc<dyn AppHost>) -> Self {
        self.host = host;
        self
    }

    /// Asked first whenever the SDK opens a URL. See [`Airship::set_navigation_handler`].
    pub fn navigation_handler(mut self, handler: Arc<dyn NavigationHandler>) -> Self {
        self.navigation = Some(handler);
        self
    }

    /// Receives pushes through the autopush server at this `wss` URL. See [`AutopushTransport`].
    pub fn push_server(mut self, url: Url) -> Self {
        self.push = PushService::Server(url);
        self
    }

    /// Receives pushes some other way. Replaces [`push_server`](Self::push_server).
    pub fn push_transport(mut self, transport: Arc<dyn PushTransport>) -> Self {
        self.push = PushService::Custom(transport);
        self
    }

    /// Restores stored state. Nothing is sent before [`Airship::start`], unless an earlier
    /// session left something to send.
    ///
    /// Fails with [`Error::Storage`] while another instance, in this or another process, uses the
    /// same storage directory.
    pub fn build(self) -> Result<Airship> {
        let core = match self.base {
            Base::Config(config) => CoreContext::new(*config)?,
            Base::Core(core) => core,
        };
        // Before anything that may send.
        restore_remote_switches(&core);
        let identity = AirshipIdentity::start(core.clone())?;
        let contact_changes = identity.contact.changes();
        let AirshipIdentity { channel, contact } = identity.clone();
        let identity = Arc::new(identity);

        let analytics = Analytics::new(core.clone(), identity.clone());
        let remote = RemoteData::new(core.clone(), identity.clone())?;
        let feed: Arc<dyn RemoteDataFeed> = Arc::new(remote.clone());
        let schedules = LocalSchedules::new(core.clone(), feed)?;

        let links = Links::new(self.host);
        links.set_handler(self.navigation);
        let audience = Audience::new(channel.clone(), contact.clone(), core.privacy.clone());
        let actions = Actions::new(
            core.runtime.clone(),
            BuiltIns {
                audience: audience.clone(),
                analytics: analytics.clone(),
                permissions: core.permissions.clone(),
                links: links.clone(),
                schedules: schedules.clone(),
            },
        );
        let scenes = Scenes {
            core: core.clone(),
            contact: contact.clone(),
            audience: audience.clone(),
            actions: actions.clone(),
            links: links.clone(),
        };

        let events = Arc::new(analytics.clone());
        let renderer = HostRenderer {
            host: self.renderer.map(|make| make(&scenes)),
            actions: actions.clone(),
        };
        let in_app = InAppAutomation::new(
            core.clone(),
            identity.clone(),
            events.clone(),
            Arc::new(schedules.clone()),
            Arc::new(renderer),
        );
        let feature_flags =
            FeatureFlags::new(core.clone(), identity.clone(), remote.clone(), events);
        let preference_centers = PreferenceCenters {
            centers: airship_remote::PreferenceCenters::new(remote.clone()),
            channel: channel.clone(),
            contact: contact.clone(),
        };

        let transport: Option<Arc<dyn PushTransport>> = match self.push {
            PushService::None => None,
            PushService::Server(url) => Some(Arc::new(AutopushTransport::new(&core, url)?)),
            PushService::Custom(transport) => Some(transport),
        };
        let push_manager = transport
            .map(|transport| PushManager::new(&core, transport))
            .transpose()?;
        let clicks = Clicks {
            core: core.clone(),
            audience,
            analytics: analytics.clone(),
            schedules: schedules.clone(),
            links: links.clone(),
        };
        let push = Push::new(core.clone(), channel.clone(), push_manager, clicks);

        Ok(Airship::new(Parts {
            core,
            identity,
            channel,
            contact,
            contact_changes,
            analytics,
            remote,
            schedules,
            links,
            actions,
            scenes,
            embedded: EmbeddedViews(in_app.clone()),
            in_app,
            feature_flags,
            preference_centers,
            push,
        }))
    }
}

/// The app's renderer, with the actions of automations going to the action registry.
struct HostRenderer {
    host: Option<Arc<dyn Renderer>>,
    actions: Actions,
}

#[async_trait]
impl Renderer for HostRenderer {
    async fn prepare(&self, message: &InAppMessage) -> Result<()> {
        match &self.host {
            Some(host) => host.prepare(message).await,
            // The app watches these itself.
            None if message.embedded_id().is_some() => Ok(()),
            // An error keeps the message for a session that can show it.
            None => Err(Error::UnsupportedContext(
                "in-app messages need a renderer".into(),
            )),
        }
    }

    async fn display(&self, message: PreparedMessage) -> DisplayOutcome {
        match &self.host {
            Some(host) => host.display(message).await,
            None => DisplayOutcome::NotDisplayable("there is no renderer".into()),
        }
    }

    async fn run_actions(&self, actions: Map<String, Value>) {
        self.actions.run(&actions, ActionContext::passive()).await;
    }
}
