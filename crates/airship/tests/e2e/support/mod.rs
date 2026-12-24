//! An app that uses the SDK, and the server it talks to.

mod host;
mod network;
mod scene;

use std::{sync::Arc, time::Duration};

use airship::{
    Airship, AirshipBuilder, Config, ConfigBuilder, CoreContext, Credential, MemoryStorage,
    Runtime, Site,
};
use airship_core::testing::{TEST_EPOCH_MS, TestClock};
use airship_mock_server::MockServer;
use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::mpsc;

pub use host::{Display, FakeHost, FakePermission, FakeRenderer};
pub use network::Network;
pub use scene::{OpenScene, packed_layout, scene_on_screen};

/// How far the clock moves whenever a test looks for a change. Also how the SDK's short waits,
/// such as the one before events are sent, come to an end.
const TICK: Duration = Duration::from_millis(100);
const PATIENCE: Duration = Duration::from_secs(20);

/// A server and a desktop. Apps launched here one after the other share their storage.
pub struct World {
    pub server: MockServer,
    pub clock: TestClock,
    pub storage: MemoryStorage,
    pub network: Arc<Network>,
}

pub struct App {
    pub airship: Airship,
    pub server: MockServer,
    pub clock: TestClock,
    pub host: Arc<FakeHost>,
    displays: tokio::sync::Mutex<mpsc::UnboundedReceiver<Display>>,
}

impl World {
    pub async fn new() -> Self {
        Self {
            server: MockServer::start().await.unwrap(),
            clock: TestClock::new(TEST_EPOCH_MS),
            storage: MemoryStorage::default(),
            network: Arc::default(),
        }
    }

    pub fn core(&self, configure: impl FnOnce(ConfigBuilder) -> ConfigBuilder) -> CoreContext {
        self.core_on(Runtime::current(), configure)
    }

    pub fn core_on(
        &self,
        runtime: Runtime,
        configure: impl FnOnce(ConfigBuilder) -> ConfigBuilder,
    ) -> CoreContext {
        let credential = Credential::Token(self.server.token().into());
        let config = Config::builder(self.server.app_key(), credential)
            .site(Site::Custom(self.server.url().parse().unwrap()))
            .vapid_public_key(self.server.vapid_public_key())
            .display_interval(Duration::ZERO);
        CoreContext::with_services(
            configure(config).build().unwrap(),
            runtime,
            Arc::new(self.clock.clone()),
            Arc::new(self.storage.clone()),
            self.network.clone(),
            "en-US".parse().unwrap(),
        )
        .unwrap()
    }

    /// Everything wired, nothing started.
    pub fn app(
        &self,
        configure: impl FnOnce(ConfigBuilder) -> ConfigBuilder,
        build: impl FnOnce(AirshipBuilder) -> AirshipBuilder,
    ) -> App {
        let host = Arc::new(FakeHost::default());
        let (shown, displays) = mpsc::unbounded_channel();
        let builder = Airship::builder_with(self.core(configure))
            .host(host.clone())
            .push_server(self.server.push_url().parse().unwrap())
            .renderer(move |scenes| Arc::new(FakeRenderer::new(scenes.clone(), shown)));
        App {
            airship: build(builder).build().unwrap(),
            server: self.server.clone(),
            clock: self.clock.clone(),
            host,
            displays: tokio::sync::Mutex::new(displays),
        }
    }

    pub fn launch(&self) -> App {
        self.launch_with(|config| config)
    }

    pub fn launch_with(&self, configure: impl FnOnce(ConfigBuilder) -> ConfigBuilder) -> App {
        let app = self.app(configure, |builder| builder);
        app.airship.start();
        app.airship.foreground();
        app
    }
}

impl App {
    /// A running app with a channel and settled remote data.
    pub async fn registered() -> Self {
        let app = World::new().await.launch();
        app.create_channel().await;
        app
    }

    pub async fn create_channel(&self) -> String {
        let id = self.wait_for(self.airship.create()).await.unwrap();
        id.to_string()
    }

    pub fn channel(&self) -> airship_mock_server::Channel {
        let id = self.airship.channel().id().unwrap();
        self.server.channel(id.as_str()).unwrap()
    }

    pub fn clock_ms(&self) -> i64 {
        self.airship.core().clock.now_ms()
    }

    pub fn contact(&self) -> Option<airship_mock_server::Contact> {
        self.server.contact(self.airship.contact().id()?.as_str())
    }

    pub fn events_of_type(&self, kind: &str) -> Vec<Value> {
        self.server.events_of_type(kind)
    }

    /// Lets time pass until `future` is done.
    pub async fn wait_for<T>(&self, future: impl Future<Output = T>) -> T {
        let ticking = async {
            loop {
                tokio::time::sleep(Duration::from_millis(1)).await;
                self.clock.advance(TICK);
            }
        };
        let done = async {
            tokio::select! {
                done = future => done,
                () = ticking => unreachable!("time never ends"),
            }
        };
        match tokio::time::timeout(PATIENCE, done).await {
            Ok(done) => done,
            Err(_) => panic!("nothing happened. {}", self.history()),
        }
    }

    /// Lets time pass until `check` returns something.
    pub async fn until<T>(&self, what: &str, mut check: impl FnMut() -> Option<T>) -> T {
        let found = Mutex::new(None);
        let looking = self.wait_for(async {
            loop {
                if let Some(it) = check() {
                    *found.lock() = Some(it);
                    return;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        });
        if tokio::time::timeout(PATIENCE / 2, looking).await.is_err() {
            panic!("no {what}. {}", self.history());
        }
        found.into_inner().unwrap()
    }

    pub async fn until_true(&self, what: &str, mut check: impl FnMut() -> bool) {
        self.until(what, || check().then_some(())).await;
    }

    /// The first `count` events of this type, once the server has them.
    pub async fn until_events(&self, kind: &str, count: usize) -> Vec<Value> {
        self.until(kind, || {
            let events = self.events_of_type(kind);
            (events.len() >= count).then_some(events)
        })
        .await
    }

    /// Lets everything that is about to happen, happen.
    pub async fn settle(&self) {
        self.wait_for(tokio::time::sleep(Duration::from_millis(60)))
            .await;
    }

    pub async fn next_display(&self) -> Display {
        let mut displays = self.displays.lock().await;
        let next = tokio::time::timeout(PATIENCE / 2, self.wait_for(displays.recv())).await;
        match next {
            Ok(display) => display.unwrap(),
            Err(_) => panic!("nothing displayed. {}", self.history()),
        }
    }

    pub async fn has_display(&self) -> bool {
        self.settle().await;
        !self.displays.lock().await.is_empty()
    }

    /// Quits the app, and checks that the server had nothing to complain about.
    pub async fn finish(self) {
        let airship = self.airship.clone();
        let flushed = self
            .wait_for(airship.shutdown(Duration::from_secs(5)))
            .await;
        flushed.unwrap();
        assert_no_violations(&self.server);
    }

    fn history(&self) -> String {
        let requests: Vec<_> = self
            .server
            .requests()
            .iter()
            .map(|it| format!("{} {} {}", it.method, it.path, it.status))
            .collect();
        let violations = self.server.violations();
        format!("Requests: {requests:#?}\nViolations: {violations:#?}")
    }
}

pub fn assert_no_violations(server: &MockServer) {
    let violations = server.violations();
    assert!(violations.is_empty(), "{violations:#?}");
}

/// The part of a list of events that a test cares about.
pub fn field<'a>(events: &'a [Value], pointer: &str) -> Vec<&'a Value> {
    let missing = &Value::Null;
    events
        .iter()
        .map(|it| it.pointer(pointer).unwrap_or(missing))
        .collect()
}
