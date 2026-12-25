#![allow(clippy::unwrap_used)]

mod support;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use airship_core::{
    CoreContext, Emitter, Error, EventStream, Feature, MemoryStorage, Permission,
    PermissionDelegate, PermissionStatus, Result, Storage,
    config::{ConfigBuilder, NotificationDefaults},
    seams::AppEvent,
    testing::{harness_with, test_config},
};
use airship_push::{
    AutopushTransport, ConnectionState, PushManager, PushSubscription, PushTransport, RawPush,
};
use async_trait::async_trait;
use futures::FutureExt;
use parking_lot::Mutex;
use serde_json::{Value, json};
use support::{clock::StepClock, next, server::FakeAutopush, soon};
use tokio::sync::watch;

/// The public key from RFC 8291, appendix A, and another valid point.
const KEY: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const OTHER_KEY: &str =
    "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";

/// A transport whose push service is always in reach unless told otherwise.
#[derive(Default)]
struct FakeTransport {
    calls: watch::Sender<Vec<String>>,
    failures: Mutex<Vec<Error>>,
    /// Makes `subscribe` wait for a push service that never answers.
    hangs: bool,
    acknowledged: watch::Sender<Vec<String>>,
    messages: Emitter<RawPush>,
    subscription: watch::Sender<Option<PushSubscription>>,
    connection: watch::Sender<ConnectionState>,
}

fn subscription_for(key: &str) -> PushSubscription {
    PushSubscription {
        endpoint: format!("https://push.test/{key}"),
        p256dh: "p".into(),
        auth: "a".into(),
    }
}

impl FakeTransport {
    fn called(&self, call: impl Into<String>) {
        self.calls.send_modify(|calls| calls.push(call.into()));
    }

    /// Waits for exactly these calls, then forgets them.
    async fn expect_calls(&self, expected: &[&str]) {
        let mut calls = self.calls.subscribe();
        let seen = soon(calls.wait_for(|calls| calls.len() >= expected.len()))
            .await
            .unwrap()
            .clone();
        assert_eq!(seen, expected);
        self.calls.send_modify(Vec::clear);
    }

    fn push(&self, id: &str, payload: Value) {
        self.messages.emit(RawPush {
            id: id.into(),
            data: Some(payload.to_string().into_bytes()),
        });
    }
}

#[async_trait]
impl PushTransport for FakeTransport {
    async fn subscribe(&self, vapid_public_key: &str) -> Result<PushSubscription> {
        if self.hangs {
            self.called(format!("subscribe {vapid_public_key}"));
            std::future::pending::<()>().await;
        }
        let failure = self.failures.lock().pop();
        let subscription = subscription_for(vapid_public_key);
        if failure.is_none() {
            self.subscription.send_replace(Some(subscription.clone()));
        }
        self.called(format!("subscribe {vapid_public_key}"));
        failure.map_or(Ok(subscription), Err)
    }

    async fn unsubscribe(&self) -> Result<()> {
        self.subscription.send_replace(None);
        self.called("unsubscribe");
        Ok(())
    }

    async fn disconnect(&self) {
        self.called("disconnect");
    }

    fn messages(&self) -> EventStream<RawPush> {
        self.messages.subscribe()
    }

    fn subscription(&self) -> watch::Receiver<Option<PushSubscription>> {
        self.subscription.subscribe()
    }

    fn connection(&self) -> watch::Receiver<ConnectionState> {
        self.connection.subscribe()
    }

    fn acknowledge(&self, id: &str) {
        self.acknowledged.send_modify(|ids| ids.push(id.to_owned()));
    }
}

struct App {
    core: CoreContext,
    clock: StepClock,
    storage: MemoryStorage,
    transport: Arc<FakeTransport>,
    push: PushManager,
}

fn config() -> ConfigBuilder {
    test_config().vapid_public_key(KEY)
}

fn core_with(config: ConfigBuilder, storage: &MemoryStorage) -> (CoreContext, StepClock) {
    let clock = StepClock::new();
    let core = CoreContext {
        clock: Arc::new(clock.clone()),
        ..harness_with(config, storage.clone()).context
    };
    (core, clock)
}

fn start(config: ConfigBuilder, storage: MemoryStorage, transport: FakeTransport) -> App {
    let (core, clock) = core_with(config, &storage);
    let transport = Arc::new(transport);
    App {
        push: PushManager::new(&core, transport.clone()).unwrap(),
        core,
        clock,
        storage,
        transport,
    }
}

/// An app whose user has opted in, before and after a restart.
async fn opted_in() -> App {
    let app = start(config(), MemoryStorage::default(), FakeTransport::default());
    soon(app.push.opt_in()).await.unwrap();
    // The second call comes from the background task and changes nothing.
    let subscribe = format!("subscribe {KEY}");
    app.transport.expect_calls(&[&subscribe, &subscribe]).await;
    app
}

fn payload(send_id: &str) -> Value {
    json!({"channel_id": "c", "send_id": send_id, "body": "Hi"})
}

struct Answers(PermissionStatus, PermissionStatus);

#[async_trait]
impl PermissionDelegate for Answers {
    async fn check(&self) -> PermissionStatus {
        self.0
    }

    async fn request(&self) -> PermissionStatus {
        self.1
    }
}

#[tokio::test]
async fn opting_in_returns_the_subscription_and_opting_out_drops_it() {
    let app = opted_in().await;
    assert!(app.push.is_opted_in());
    assert_eq!(
        *app.push.subscription().borrow(),
        Some(subscription_for(KEY))
    );

    soon(app.push.opt_out()).await.unwrap();
    app.transport.expect_calls(&["unsubscribe"]).await;
    assert!(!app.push.is_opted_in());
    assert_eq!(*app.push.subscription().borrow(), None);
}

fn hanging() -> FakeTransport {
    FakeTransport {
        hangs: true,
        ..FakeTransport::default()
    }
}

#[tokio::test]
async fn opting_out_does_not_wait_for_a_reconnect_that_hangs() {
    let app = start(config(), opted_in().await.storage, hanging());
    let subscribe = format!("subscribe {KEY}");
    app.transport.expect_calls(&[&subscribe]).await;
    soon(app.push.opt_out()).await.unwrap();
    app.transport.expect_calls(&["unsubscribe"]).await;
    assert!(!app.push.is_opted_in());
    let app = start(config(), app.storage.clone(), FakeTransport::default());
    assert!(!app.push.is_opted_in());
}

#[tokio::test]
async fn an_opt_out_is_told_from_no_choice_also_after_a_restart() {
    let app = start(config(), MemoryStorage::default(), FakeTransport::default());
    soon(app.push.opt_out()).await.unwrap();
    assert!(!app.push.has_opted_out());
    soon(app.push.opt_in()).await.unwrap();
    assert!(!app.push.has_opted_out());
    soon(app.push.opt_out()).await.unwrap();
    assert!(app.push.has_opted_out());

    let app = start(config(), app.storage.clone(), FakeTransport::default());
    assert!(app.push.has_opted_out());
    soon(app.push.opt_in()).await.unwrap();
    assert!(!app.push.has_opted_out());
}

#[tokio::test]
async fn opting_out_ends_an_opt_in_that_hangs() {
    let app = start(config(), MemoryStorage::default(), hanging());
    let opting_in = app.push.opt_in();
    let subscribe = format!("subscribe {KEY}");
    app.transport.expect_calls(&[&subscribe]).await;
    soon(app.push.opt_out()).await.unwrap();
    assert!(soon(opting_in).await.is_err());
    assert!(!app.push.is_opted_in());
    assert_eq!(*app.push.subscription().borrow(), None);
}

#[tokio::test]
async fn the_latest_choice_wins() {
    let app = opted_in().await;
    let opting_out = app.push.opt_out();
    let opting_in = app.push.opt_in();
    soon(opting_out).await.unwrap();
    soon(opting_in).await.unwrap();
    assert!(app.push.is_opted_in());
    assert!(app.push.subscription().borrow().is_some());

    let opting_in = app.push.opt_in();
    let opting_out = app.push.opt_out();
    assert!(!app.push.is_opted_in());
    soon(opting_out).await.unwrap();
    assert_eq!(soon(opting_in).await, Err(Error::UserDeniedPermission));
    assert!(!app.push.is_opted_in());
    assert_eq!(*app.push.subscription().borrow(), None);
}

#[tokio::test]
async fn opting_in_requires_privacy_a_key_and_permission() {
    let refused = async |config: ConfigBuilder, permission: Option<Answers>| {
        let app = start(config, MemoryStorage::default(), FakeTransport::default());
        if let Some(answers) = permission {
            app.core
                .permissions
                .set_delegate(Permission::DisplayNotifications, Arc::new(answers));
        }
        let error = soon(app.push.opt_in()).await.unwrap_err();
        assert!(!app.push.is_opted_in());
        assert_eq!(*app.transport.calls.borrow(), Vec::<String>::new());
        error
    };
    use PermissionStatus::{Denied, Granted, NotDetermined};

    assert_eq!(
        refused(config().data_collection_opt_in(true), None).await,
        Error::FeatureDisabled(Feature::Push)
    );
    assert_eq!(
        refused(config().enabled_features([Feature::Analytics].into()), None).await,
        Error::FeatureDisabled(Feature::Push)
    );
    for config in [test_config(), test_config().vapid_public_key("short")] {
        assert!(matches!(
            refused(config, None).await,
            Error::InvalidConfiguration(_)
        ));
    }
    for answers in [
        Answers(Denied, Granted),
        Answers(NotDetermined, Denied),
        Answers(NotDetermined, NotDetermined),
    ] {
        assert_eq!(
            refused(config(), Some(answers)).await,
            Error::UserDeniedPermission
        );
    }
}

#[tokio::test]
async fn opting_in_asks_for_an_open_permission() {
    let app = start(config(), MemoryStorage::default(), FakeTransport::default());
    app.core.permissions.set_delegate(
        Permission::DisplayNotifications,
        Arc::new(Answers(
            PermissionStatus::NotDetermined,
            PermissionStatus::Granted,
        )),
    );
    soon(app.push.opt_in()).await.unwrap();
}

#[tokio::test]
async fn a_failed_opt_in_leaves_nothing_behind() {
    let transport = FakeTransport::default();
    transport.failures.lock().push(Error::Timeout);
    let app = start(config(), MemoryStorage::default(), transport);
    assert_eq!(soon(app.push.opt_in()).await, Err(Error::Timeout));
    assert!(!app.push.is_opted_in());
    app.transport
        .expect_calls(&[&format!("subscribe {KEY}"), "unsubscribe"])
        .await;
}

/// Refuses the next write once told to.
struct FailsOnce {
    inner: MemoryStorage,
    fails: AtomicBool,
}

impl Storage for FailsOnce {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        self.inner.get(key)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        if self.fails.swap(false, Ordering::Relaxed) {
            return Err(Error::Storage("the disk is full".into()));
        }
        self.inner.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.inner.remove(key)
    }

    fn clear(&self) -> Result<()> {
        self.inner.clear()
    }
}

#[tokio::test]
async fn an_opt_in_that_could_not_be_stored_is_stored_by_the_next_one() {
    let storage = MemoryStorage::default();
    let (mut core, _clock) = core_with(config(), &storage);
    core.storage = Arc::new(FailsOnce {
        inner: storage.clone(),
        fails: AtomicBool::new(true),
    });
    let push = PushManager::new(&core, Arc::new(FakeTransport::default())).unwrap();
    let outcome = soon(push.opt_in()).await;
    assert!(matches!(outcome, Err(Error::Storage(_))), "{outcome:?}");
    assert!(!push.is_opted_in());

    soon(push.opt_in()).await.unwrap();
    assert!(push.is_opted_in());
    let restarted = start(config(), storage, FakeTransport::default());
    assert!(restarted.push.is_opted_in());
}

#[tokio::test]
async fn a_failed_repeat_of_the_opt_in_keeps_the_first_one() {
    let app = opted_in().await;
    app.transport.failures.lock().push(Error::Timeout);
    assert_eq!(soon(app.push.opt_in()).await, Err(Error::Timeout));
    assert!(app.push.is_opted_in());
    app.transport
        .expect_calls(&[&format!("subscribe {KEY}")])
        .await;
}

#[tokio::test]
async fn a_restart_reconnects_with_the_configured_key_until_it_works() {
    let storage = opted_in().await.storage;
    let transport = FakeTransport::default();
    transport
        .failures
        .lock()
        .extend([Error::Timeout, Error::Network("down".into())]);
    let app = start(
        test_config().vapid_public_key(OTHER_KEY),
        storage,
        transport,
    );
    assert!(app.push.is_opted_in());

    let subscribe = format!("subscribe {OTHER_KEY}");
    app.transport.expect_calls(&[&subscribe]).await;
    let second = |s: f64| Duration::from_secs_f64(s);
    app.clock.finish_sleep(second(0.5)..=second(1.0)).await;
    app.transport.expect_calls(&[&subscribe]).await;
    app.clock.finish_sleep(second(1.0)..=second(2.0)).await;
    app.transport.expect_calls(&[&subscribe]).await;
    assert_eq!(
        *app.push.subscription().borrow(),
        Some(subscription_for(OTHER_KEY))
    );
}

#[tokio::test]
async fn a_subscription_from_an_interrupted_opt_in_is_dropped_at_the_next_start() {
    let transport = FakeTransport::default();
    transport
        .subscription
        .send_replace(Some(subscription_for(KEY)));
    let app = start(config(), MemoryStorage::default(), transport);
    app.transport.expect_calls(&["unsubscribe"]).await;
    soon(app.push.opt_in()).await.unwrap();
    assert!(app.push.subscription().borrow().is_some());
}

#[tokio::test]
async fn turning_push_off_goes_offline_and_turning_it_on_comes_back() {
    let app = opted_in().await;
    let mut messages = app.push.messages();
    app.core.privacy.disable([Feature::Push]).unwrap();
    app.transport.expect_calls(&["disconnect"]).await;
    assert!(app.push.is_opted_in());
    assert!(app.push.subscription().borrow().is_some());

    app.transport.push("while-off", payload("while-off"));
    // An unrelated change must not reconnect.
    app.core.privacy.disable([Feature::Contacts]).unwrap();
    tokio::task::yield_now().await;
    app.core.privacy.enable([Feature::Push]).unwrap();
    app.transport
        .expect_calls(&[&format!("subscribe {KEY}")])
        .await;
    app.transport.push("back-on", payload("back-on"));
    assert_eq!(next(&mut messages).await.push_id, "back-on");
}

#[tokio::test]
async fn stays_offline_after_a_restart_while_push_is_off() {
    let app = opted_in().await;
    app.core.privacy.disable([Feature::Push]).unwrap();
    let app = start(config(), app.storage.clone(), FakeTransport::default());
    app.transport.expect_calls(&["disconnect"]).await;
    soon(app.push.opt_out()).await.unwrap();
    app.transport.expect_calls(&["unsubscribe"]).await;
}

#[tokio::test]
async fn emits_each_push_once_across_restarts() {
    let app = opted_in().await;
    let mut messages = app.push.messages();
    let mut events = app.core.app_events.subscribe();
    app.transport.push("1", payload("a"));
    app.transport.push("1", payload("a"));
    app.transport.push("2", payload("b"));
    assert_eq!(next(&mut messages).await.push_id, "a");
    assert_eq!(next(&mut messages).await.push_id, "b");
    for send_id in ["a", "b"] {
        assert_eq!(
            next(&mut events).await,
            AppEvent::PushReceived {
                body: payload(send_id)
            }
        );
    }

    let app = start(config(), app.storage.clone(), FakeTransport::default());
    let mut messages = app.push.messages();
    app.transport.push("2", payload("b"));
    app.transport.push("3", payload("c"));
    assert_eq!(next(&mut messages).await.push_id, "c");
}

#[tokio::test]
async fn acknowledges_every_push_once_it_is_dealt_with() {
    let app = opted_in().await;
    let mut messages = app.push.messages();
    app.transport.push("1", payload("a"));
    app.transport.push("1", payload("a"));
    app.transport.push("2", json!({"body": "not Airship"}));
    let mut acknowledged = app.transport.acknowledged.subscribe();
    let ids = soon(acknowledged.wait_for(|ids| ids.len() == 3)).await;
    assert_eq!(*ids.unwrap(), ["1", "1", "2"]);
    let stored = app.storage.get("push.state").unwrap().unwrap();
    assert_eq!(stored["seen"], json!(["1"]));
    assert_eq!(next(&mut messages).await.push_id, "a");
}

#[tokio::test]
async fn subscribes_anew_after_the_push_service_refused_to_renew() {
    let server = FakeAutopush::start().await;
    let (core, clock) = core_with(config(), &MemoryStorage::default());
    let transport = AutopushTransport::new(&core, server.url.clone()).unwrap();
    let push = PushManager::new(&core, Arc::new(transport)).unwrap();
    let opting_in = push.opt_in();
    let mut peer = server.greet(None, "uaid-1").await;
    peer.register(KEY, "https://push.test/1").await;
    soon(opting_in).await.unwrap();

    let first_pause = Duration::from_millis(500)..=Duration::from_secs(1);
    let second_pause = Duration::from_secs(1)..=Duration::from_secs(2);
    peer.hang_up().await;
    clock.finish_sleep(first_pause.clone()).await;
    let mut peer = server.greet(Some("uaid-1"), "uaid-2").await;
    let refused = peer.refuse_registration(400).await;
    assert_eq!(peer.try_receive().await, None);

    clock.finish_sleep(first_pause).await;
    let mut peer = server.greet(Some("uaid-2"), "uaid-2").await;
    assert_ne!(peer.refuse_registration(400).await, refused);

    clock.finish_sleep(second_pause).await;
    let mut peer = server.greet(Some("uaid-2"), "uaid-2").await;
    peer.register(KEY, "https://push.test/2").await;
    let mut subscription = push.subscription();
    let renewed = soon(subscription.wait_for(Option::is_some)).await.unwrap();
    assert_eq!(renewed.as_ref().unwrap().endpoint, "https://push.test/2");
}

#[test]
fn debug_output_keeps_the_subscription_and_the_message_private() {
    let subscription = PushSubscription {
        endpoint: "https://push.test/wpush/capability".into(),
        p256dh: "public-point".into(),
        auth: "auth-secret".into(),
    };
    let push = RawPush {
        id: "1".into(),
        data: Some(b"hello".to_vec()),
    };
    let shown = format!("{subscription:?} {push:?}");
    for private in ["capability", "public-point", "auth-secret", "104, 101"] {
        assert!(!shown.contains(private), "{shown}");
    }
    assert!(shown.contains("https://push.test"), "{shown}");
}

#[tokio::test]
async fn remembers_a_bounded_number_of_pushes() {
    let app = opted_in().await;
    let mut messages = app.push.messages();
    for id in 0..250 {
        app.transport
            .push(&id.to_string(), payload(&id.to_string()));
        next(&mut messages).await;
    }
    let stored = app.storage.get("push.state").unwrap().unwrap();
    let seen = stored["seen"].as_array().unwrap();
    assert_eq!(seen.len(), 200);
    assert_eq!(seen.last().unwrap(), "249");
}

#[tokio::test]
async fn skips_foreign_payloads_and_applies_the_configured_defaults() {
    let config = config().notification_defaults(NotificationDefaults {
        title: Some("Example Shop".into()),
        ..Default::default()
    });
    let app = start(config, MemoryStorage::default(), FakeTransport::default());
    let mut messages = app.push.messages();
    soon(app.push.opt_in()).await.unwrap();
    app.transport.push("1", json!({"body": "not Airship"}));
    app.transport.messages.emit(RawPush {
        id: "2".into(),
        data: None,
    });
    app.transport.messages.emit(RawPush {
        id: "3".into(),
        data: Some(vec![0xff]),
    });
    app.transport.push("4", payload("real"));
    let message = next(&mut messages).await;
    assert_eq!(message.push_id, "real");
    assert_eq!(message.title.as_deref(), Some("Example Shop"));
}

#[test]
fn can_be_awaited_outside_tokio() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let app = {
        let _inside = runtime.enter();
        start(config(), MemoryStorage::default(), FakeTransport::default())
    };
    let mut messages = app.push.messages();
    futures::executor::block_on(app.push.opt_in()).unwrap();
    app.transport.push("1", payload("a"));
    let message = futures::executor::block_on(messages.recv()).unwrap();
    assert_eq!(message.push_id, "a");
    futures::executor::block_on(app.push.opt_out()).unwrap();
}

#[tokio::test]
async fn works_end_to_end_over_autopush() {
    let server = FakeAutopush::start().await;
    let storage = MemoryStorage::default();
    let connect = || {
        let (core, _) = core_with(config(), &storage);
        let transport = AutopushTransport::new(&core, server.url.clone()).unwrap();
        PushManager::new(&core, Arc::new(transport)).unwrap()
    };

    let push = connect();
    let mut messages = push.messages();
    let opting_in = tokio::spawn(push.opt_in());
    let mut peer = server.greet(None, "uaid-1").await;
    let channel_id = peer.register(KEY, "https://push.test/1").await;
    let subscription = soon(opting_in).await.unwrap().unwrap();
    let text = payload("a").to_string();
    peer.notify(&channel_id, "v1", &subscription, text.as_bytes())
        .await;
    assert_eq!(next(&mut messages).await.alert.as_deref(), Some("Hi"));
    peer.expect_ack(&channel_id, "v1", 100).await;
    drop((push, messages));
    assert_eq!(peer.try_receive().await, None, "the last handle is gone");

    // The server never saw the acknowledgement, so it delivers the message again.
    let push = connect();
    let mut messages = push.messages();
    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.notify(&channel_id, "v1", &subscription, text.as_bytes())
        .await;
    peer.expect_ack(&channel_id, "v1", 100).await;
    let text = payload("b").to_string();
    peer.notify(&channel_id, "v2", &subscription, text.as_bytes())
        .await;
    assert_eq!(next(&mut messages).await.push_id, "b");
}

#[tokio::test]
async fn a_push_that_arrives_after_the_close_stays_with_the_push_service() {
    let app = opted_in().await;
    let mut messages = app.push.messages();
    app.push.close();
    app.transport.push("late", payload("late"));
    app.transport.expect_calls(&["disconnect"]).await;
    assert!(app.transport.acknowledged.borrow().is_empty());
    assert_eq!(soon(app.push.opt_in()).await, Err(Error::Shutdown));
    assert!(app.push.is_opted_in(), "the choice stands");

    let next_run = start(config(), app.storage.clone(), FakeTransport::default());
    let mut next_messages = next_run.push.messages();
    next_run.transport.push("late", payload("late"));
    assert_eq!(next(&mut next_messages).await.push_id, "late");
    assert_eq!(messages.recv().now_or_never(), None);
}
