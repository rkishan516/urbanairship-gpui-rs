//! Hosts that hang, clocks that jump, and listings that change at a bad moment.

mod common;

use std::{
    future::pending,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use airship_automation::{DisplayDelegate, MessageDetails, ScheduleState::*};
use airship_core::{
    Clock, CoreContext, MemoryStorage, Result, Runtime, Storage,
    seams::AppEvent,
    testing::{MockTransport, TEST_EPOCH_MS, TestClock, TestHarness, json_response, test_config},
};
use async_trait::async_trait;
use common::*;
use parking_lot::Mutex;
use serde_json::{Value, json};

const DAY: u64 = 24 * 60 * 60;

/// A device whose clock and storage are replaced.
fn device_with(
    wrap_clock: impl FnOnce(TestClock) -> Arc<dyn Clock>,
    wrap_storage: impl FnOnce(MemoryStorage, TestClock) -> Arc<dyn Storage>,
) -> Device {
    let clock = TestClock::new(TEST_EPOCH_MS);
    let storage = MemoryStorage::default();
    let transport = MockTransport::new(|_| json_response(404, Value::Null));
    let context = CoreContext::with_services(
        test_config().build().expect("config is valid"),
        Runtime::current(),
        wrap_clock(clock.clone()),
        wrap_storage(storage.clone(), clock.clone()),
        transport.clone(),
        "en-US".parse().expect("a locale"),
    )
    .expect("a context");
    Device::on(TestHarness {
        context,
        transport,
        clock,
        storage,
    })
}

/// Storage that calls a function before each write.
struct WatchedStorage<F>(MemoryStorage, F);

impl<F: Fn() + Send + Sync + 'static> Storage for WatchedStorage<F> {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        self.0.get(key)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        self.1();
        self.0.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.0.remove(key)
    }

    fn clear(&self) -> Result<()> {
        self.0.clear()
    }
}

#[tokio::test]
async fn a_message_that_falls_due_during_a_save_is_not_forgotten() {
    let device = device_with(
        |clock| Arc::new(clock),
        |storage, clock| {
            let takes_a_moment = move || clock.advance(Duration::from_millis(3));
            Arc::new(WatchedStorage(storage, takes_a_moment))
        },
    );
    let counts_all = json!({"triggers": [{"type": "custom_event_count", "goal": 9}]});
    device.server.list(json!([
        modal("m", json!({"delay": {"seconds": 20}})),
        modal("other", counts_all),
    ]));
    device.start().await;
    device.custom_event("go").await;
    let schedules = device.automation.schedules().await.unwrap();
    let fired_ms = schedules.iter().find_map(|s| s.triggered_ms).unwrap();
    // The count of the other schedule is saved while the delay ends.
    let nearly = fired_ms + 20_000 - 1 - device.harness.context.clock.now_ms();
    device
        .harness
        .clock
        .advance(Duration::from_millis(nearly as u64));
    device.custom_event("else").await;
    device.pass(1).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn an_hour_in_front_takes_few_writes() {
    let writes = Arc::new(AtomicUsize::new(0));
    let device = device_with(
        |clock| Arc::new(clock),
        |storage, _| {
            let writes = writes.clone();
            let count = move || {
                writes.fetch_add(1, Ordering::Relaxed);
            };
            Arc::new(WatchedStorage(storage, count))
        },
    );
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    writes.store(0, Ordering::Relaxed);
    for _ in 0..60 {
        device.custom_event("else").await;
        device.pass(60).await;
    }
    let writes = writes.load(Ordering::Relaxed);
    assert!(writes <= 12, "{writes} writes");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hook {
    Ready,
    Will,
    Finished,
}

/// Never answers one hook for the message `a`, or panics in it.
struct Stuck {
    hook: Hook,
    panics: bool,
    calls: Mutex<Vec<String>>,
}

impl Stuck {
    async fn on(&self, hook: Hook, message: &MessageDetails) {
        self.calls.lock().push(format!("{hook:?} {}", message.id));
        if self.hook == hook && message.id == "a" {
            assert!(!self.panics, "on purpose");
            pending::<()>().await;
        }
    }
}

#[async_trait]
impl DisplayDelegate for Stuck {
    async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
        self.on(Hook::Ready, message).await;
        true
    }

    async fn will_display(&self, message: &MessageDetails) {
        self.on(Hook::Will, message).await;
    }

    async fn finished_display(&self, message: &MessageDetails) {
        self.on(Hook::Finished, message).await;
    }
}

async fn device_with_stuck_host(hook: Hook, panics: bool) -> (Device, Arc<Stuck>) {
    let device = Device::with(json!([
        modal("a", json!({"limit": 1})),
        modal("b", json!({"limit": 1, "priority": 1})),
    ]))
    .await;
    let host = Arc::new(Stuck {
        hook,
        panics,
        calls: Mutex::default(),
    });
    device.automation.set_display_delegate(Some(host.clone()));
    device.custom_event("go").await;
    (device, host)
}

#[tokio::test]
async fn display_hooks_cannot_hold_a_message_up() {
    for (hook, panics) in [
        (Hook::Will, false),
        (Hook::Will, true),
        (Hook::Finished, false),
        (Hook::Finished, true),
    ] {
        let (device, host) = device_with_stuck_host(hook, panics).await;
        assert_eq!(device.screen.shown(), ["a"], "{hook:?} {panics}");
        device.screen.finish().await;
        assert_eq!(device.state("a").await, Some(Finished));
        assert_eq!(device.executions("a").await, 1, "{hook:?} {panics}");
        assert_eq!(device.screen.shown(), ["a", "b"], "{hook:?} {panics}");
        device.screen.finish().await;
        // A stuck hook is given up, and the rest still arrives in order.
        device.pass(10).await;
        host.calls.lock().retain(|call| !call.starts_with("Ready"));
        assert_eq!(
            *host.calls.lock(),
            ["Will a", "Finished a", "Will b", "Finished b"],
            "{hook:?} {panics}"
        );
    }
}

#[tokio::test]
async fn a_host_that_does_not_answer_has_refused() {
    let (device, _) = device_with_stuck_host(Hook::Ready, false).await;
    assert!(device.screen.shown().is_empty());
    device.pass(10).await;
    assert_eq!(device.screen.shown(), ["b"]);
    assert_eq!(device.state("a").await, Some(Prepared));
}

#[tokio::test]
async fn a_refusal_that_was_overtaken_is_asked_again_at_once() {
    /// Decides on its first answer, but gives it only when told to.
    struct Slow {
        answer: tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    }
    #[async_trait]
    impl DisplayDelegate for Slow {
        async fn is_ready_to_display(&self, _: &MessageDetails) -> bool {
            match self.answer.lock().await.take() {
                Some(go) => {
                    let _ = go.await;
                    false
                }
                None => true,
            }
        }
    }
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let (answer, answered) = tokio::sync::oneshot::channel();
    device.automation.set_display_delegate(Some(Arc::new(Slow {
        answer: tokio::sync::Mutex::new(Some(answered)),
    })));
    device.custom_event("go").await;
    device.automation.notify_display_conditions_changed();
    settle().await;
    answer.send(()).unwrap();
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

fn capped(schedules: Value, constraint: &str) -> Value {
    json!({
        "in_app_messages": schedules,
        "frequency_constraints":
            [{"id": constraint, "boundary": 1, "range": 30, "period": "days"}],
    })
}

fn daily(id: &str, extra: Value) -> Value {
    let mut schedule = embedded(id, json!({"frequency_constraint_ids": ["daily"]}));
    merge(&mut schedule, extra);
    schedule
}

fn on_board(device: &Device) -> Vec<(String, i64)> {
    let messages = device.automation.embedded_messages("home");
    let messages = messages.borrow();
    let found = messages
        .iter()
        .map(|m| (m.message.details.id.clone(), m.message.priority));
    found.collect()
}

#[tokio::test]
async fn an_unseen_embedded_message_outlives_a_refresh_and_is_charged_once() {
    let device = Device::with(json!([])).await;
    let publish = async |version: &str, extra: Value| {
        let messages = capped(json!([daily("e", extra)]), "daily");
        device
            .server
            .publish(version, messages, json!([]), json!({}));
        settle().await;
    };
    publish("v1", json!({})).await;
    device.custom_event("go").await;
    let shelf = device.automation.embedded_messages("home");
    let ticket_holder = shelf.borrow()[0].clone();
    publish("v2", json!({})).await;
    assert_eq!(on_board(&device), [("e".into(), 0)]);
    assert!(!shelf.has_changed().unwrap() || shelf.borrow().len() == 1);

    // An edit prepares it again, on the charge it already paid.
    publish("v3", json!({"priority": 4})).await;
    assert_eq!(on_board(&device), [("e".into(), 4)]);
    ticket_holder.dismiss(airship_automation::DisplayOutcome::Finished);
    settle().await;
    assert_eq!(on_board(&device), [("e".into(), 4)], "the old copy is void");

    let device = device.restart(Duration::from_secs(5)).await;
    assert_eq!(on_board(&device), [("e".into(), 4)]);

    // The next one pays for itself again.
    let messages = device.automation.embedded_messages("home");
    messages.borrow()[0].dismiss(airship_automation::DisplayOutcome::Finished);
    settle().await;
    device.custom_event("go").await;
    assert_eq!(on_board(&device), []);
    assert_eq!(device.state("e").await, Some(Idle));
}

#[tokio::test]
async fn an_unseen_embedded_message_ends_with_its_schedule() {
    let ending = json!({"end": "2026-01-01T00:01:00Z"});
    let device = Device::with(json!([
        embedded("seen", ending.clone()),
        embedded("unseen", ending),
    ]))
    .await;
    device.custom_event("go").await;
    let messages = device.automation.embedded_messages("home");
    let seen = messages.borrow()[0].clone();
    assert_eq!(seen.message.details.id, "seen");
    seen.displayed();
    settle().await;
    device.pass(60).await;
    assert_eq!(on_board(&device), [("seen".into(), 0)]);
    assert_eq!(device.state("unseen").await, Some(Finished));
    seen.dismiss(airship_automation::DisplayOutcome::Finished);
    settle().await;
    assert_eq!(device.state("seen").await, Some(Finished));
}

#[tokio::test]
async fn an_embedded_message_uses_a_shared_limit_too() {
    let shared = json!({"limit": 1, "ledger_config": {"shared_id": "launch"},
        "limit_config": {"type": "shared"}});
    let device = Device::with(json!([
        embedded("a", shared.clone()),
        embedded("b", shared.clone()),
        modal("m", shared),
    ]))
    .await;
    device.custom_event("go").await;
    assert_eq!(on_board(&device), [("a".into(), 0)]);
    assert!(device.screen.shown().is_empty());
    let messages = device.automation.embedded_messages("home");
    messages.borrow()[0].dismiss(airship_automation::DisplayOutcome::Finished);
    settle().await;
    device.pass(60).await;
    assert_eq!(on_board(&device), []);
    assert_eq!(device.state("b").await, Some(Finished));
    assert_eq!(device.state("m").await, Some(Finished));
}

#[tokio::test]
async fn an_embedded_message_leaves_the_rest_of_a_shared_limit_to_others() {
    let shared = json!({"limit": 2, "ledger_config": {"shared_id": "launch"},
        "limit_config": {"type": "shared"}});
    let device = Device::with(json!([
        embedded("a", shared.clone()),
        modal("m", shared.clone()),
        modal("n", shared),
    ]))
    .await;
    device.custom_event("go").await;
    assert_eq!(on_board(&device), [("a".into(), 0)]);
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    device.pass(60).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_new_schedule_sees_the_events_of_the_last_moments() {
    for (seconds, state) in [(29, Executing), (30, Idle)] {
        let device = Device::with(json!([modal("old", json!({}))])).await;
        device.emit(AppEvent::AppInit).await;
        device.pass(seconds).await;
        let on_start = json!({"triggers": [{"type": "app_init", "goal": 1}]});
        device
            .server
            .list(json!([modal("old", json!({})), modal("new", on_start)]));
        settle().await;
        assert_eq!(device.state("new").await, Some(state), "{seconds}");
        assert_eq!(device.state("old").await, Some(Idle));
    }
}

/// Each look at it takes a millisecond.
struct RestlessClock(TestClock);

#[async_trait]
impl Clock for RestlessClock {
    fn now_ms(&self) -> i64 {
        self.0.advance(Duration::from_millis(1));
        self.0.now_ms()
    }

    async fn sleep(&self, duration: Duration) {
        self.0.sleep(duration).await;
    }
}

fn restless_device() -> Device {
    device_with(
        |clock| Arc::new(RestlessClock(clock)),
        |storage, _| Arc::new(storage),
    )
}

/// A message on one trigger, edited on that day of December.
fn edited(id: &str, day: usize, trigger: &str) -> Value {
    let triggers = json!([{"type": trigger, "goal": 1}]);
    let last_updated = format!("2025-12-{day:02}T00:00:00");
    modal(
        id,
        json!({"last_updated": last_updated, "triggers": triggers}),
    )
}

/// Makes a trigger of this type count.
async fn happen(device: &Device, trigger: &str) {
    match trigger {
        "app_init" => device.emit(AppEvent::AppInit).await,
        "foreground" => device.emit(AppEvent::Foreground).await,
        "screen" => {
            let name = Some("home".into());
            device.emit(AppEvent::ScreenView { name }).await;
        }
        "url_match" => {
            device
                .automation
                .set_url(&"app://main/shop".parse().expect("a URL"));
            settle().await;
        }
        _ => {
            device
                .emit(AppEvent::CustomEvent {
                    name: "go".into(),
                    value: Some(3.0),
                    body: json!({}),
                })
                .await;
        }
    }
}

/// Closes one message after the other. Returns all of them in the order they showed.
async fn show_all(device: &Device, count: usize) -> Vec<String> {
    for _ in 0..count {
        device.screen.finish().await;
    }
    device.screen.shown()
}

#[tokio::test]
async fn messages_of_one_event_keep_their_order_when_the_listing_comes_after_it() {
    for trigger in [
        "app_init",
        "foreground",
        "screen",
        "url_match",
        "custom_event_count",
        "active_session",
    ] {
        for (had_listing, count) in [(false, 2), (false, 6), (false, 20), (true, 2), (true, 6)] {
            let device = restless_device();
            if had_listing {
                device.server.list(json!([]));
            }
            device.start().await;
            let event = match trigger {
                "active_session" => "app_init",
                event => event,
            };
            happen(&device, event).await;
            let id = |day: usize| format!("m{day:02}");
            let messages = (1..=count).map(|day| edited(&id(day), day, trigger));
            device.server.list(messages.collect());
            settle().await;
            let last_edited_first: Vec<_> = (1..=count).rev().map(id).collect();
            assert_eq!(
                show_all(&device, count).await,
                last_edited_first,
                "{trigger}, had a listing: {had_listing}"
            );
        }
    }
}

#[tokio::test]
async fn what_happened_first_shows_first_when_the_listing_comes_after_both() {
    for had_listing in [false, true] {
        let device = Device::new(MemoryStorage::default());
        if had_listing {
            device.server.list(json!([]));
        }
        device.start().await;
        happen(&device, "custom_event_count").await;
        device.pass(5).await;
        happen(&device, "screen").await;
        device.server.list(json!([
            edited("second", 20, "screen"),
            edited("first", 5, "custom_event_count"),
        ]));
        settle().await;
        assert_eq!(show_all(&device, 2).await, ["first", "second"]);
    }
}

#[tokio::test]
async fn a_delay_counts_from_the_event_when_the_listing_comes_after_it() {
    let device = Device::new(MemoryStorage::default());
    device.start().await;
    device.custom_event("go").await;
    device.pass(20).await;
    device
        .server
        .list(json!([modal("m", json!({"delay": {"seconds": 60}}))]));
    device.pass(39).await;
    assert!(device.screen.shown().is_empty());
    device.pass(1).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

/// What one event does is done at one time, so the message edited last comes first.
#[tokio::test]
async fn one_event_is_one_moment_for_all_its_triggers() {
    for (event, one, other) in [
        (
            "custom_event_count",
            "custom_event_count",
            "custom_event_value",
        ),
        ("app_init", "app_init", "active_session"),
        ("foreground", "foreground", "active_session"),
    ] {
        for is_listed_before in [true, false] {
            for (older, newer) in [(one, other), (other, one)] {
                let messages = json!([edited("older", 5, older), edited("newer", 20, newer)]);
                let device = restless_device();
                if is_listed_before {
                    device.server.list(messages.clone());
                }
                device.start().await;
                happen(&device, event).await;
                device.server.list(messages);
                settle().await;
                assert_eq!(
                    show_all(&device, 2).await,
                    ["newer", "older"],
                    "{older} and {newer}, listed before: {is_listed_before}"
                );
            }
        }
    }
}

#[tokio::test]
async fn events_from_before_the_feature_was_switched_off_are_forgotten() {
    let device = Device::with(json!([])).await;
    device.custom_event("go").await;
    let privacy = &device.harness.context.privacy;
    let feature = airship_core::Feature::InAppAutomation;
    privacy.disable([feature]).unwrap();
    settle().await;
    privacy.enable([feature]).unwrap();
    settle().await;
    device.server.list(json!([modal("m", json!({}))]));
    settle().await;
    assert_eq!(device.state("m").await, Some(Idle));
}

#[tokio::test]
async fn an_unknown_limit_asks_for_one_new_listing() {
    let schedules = json!([modal("m", json!({"frequency_constraint_ids": ["daily"]}))]);
    let device = Device::with(schedules.clone()).await;
    device.custom_event("go").await;
    for _ in 0..5 {
        device.server.list(schedules.clone());
        settle().await;
    }
    device.pass(DAY).await;
    device.custom_event("go").await;
    device.pass(DAY).await;
    assert_eq!(device.server.outdated.lock().len(), 1);
    assert_eq!(device.state("m").await, Some(Idle));

    // Another listing is another chance.
    let messages = capped(schedules, "daily");
    device.server.publish("v2", messages, json!([]), json!({}));
    settle().await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m"]);
}

/// Its wall clock can be set, like that of a computer. Sleeps are not affected.
struct WallClock(TestClock, Arc<AtomicI64>);

#[async_trait]
impl Clock for WallClock {
    fn now_ms(&self) -> i64 {
        self.0.now_ms() + self.1.load(Ordering::Relaxed)
    }

    async fn sleep(&self, duration: Duration) {
        self.0.sleep(duration).await;
    }
}

#[tokio::test]
async fn a_clock_set_back_does_not_freeze_messages() {
    let offset_ms = Arc::new(AtomicI64::new(0));
    let device = device_with(
        |clock| Arc::new(WallClock(clock, offset_ms.clone())),
        |storage, _| Arc::new(storage),
    );
    device.server.list(json!([
        modal("rests", json!({"interval": 60})),
        modal("next", json!({"priority": 1})),
        modal("delayed", json!({"priority": 2, "delay": {"seconds": 60}})),
    ]));
    device
        .automation
        .set_display_interval(Duration::from_secs(20));
    device.start().await;
    device.custom_event("go").await;
    device.screen.finish().await;
    assert_eq!(device.state("rests").await, Some(Paused));

    offset_ms.store(-10 * DAY as i64 * 1000, Ordering::Relaxed);
    device.automation.notify_display_conditions_changed();
    settle().await;
    device.pass(20).await;
    assert_eq!(device.screen.shown(), ["rests", "next"]);
    device.screen.finish().await;
    device.pass(40).await;
    assert_eq!(device.state("rests").await, Some(Idle));
    assert_eq!(device.screen.shown(), ["rests", "next", "delayed"]);
}

#[tokio::test]
async fn a_clock_set_back_between_runs_does_not_freeze_messages() {
    let device = Device::with(json!([])).await;
    let messages = capped(
        json!([modal(
            "m",
            json!({"interval": 60, "frequency_constraint_ids": ["daily"]})
        )]),
        "daily",
    );
    device
        .server
        .publish("v1", messages.clone(), json!([]), json!({}));
    device.pass(100 * DAY).await;
    device.custom_event("go").await;
    device.screen.finish().await;

    let device = Device::new(device.harness.storage.clone());
    device.server.publish("v1", messages, json!([]), json!({}));
    device.start().await;
    assert_eq!(device.state("m").await, Some(Paused));
    device.pass(60).await;
    assert_eq!(device.state("m").await, Some(Idle));
    device.pass(30 * DAY).await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_refused_deferred_request_is_not_repeated() {
    let deferred = json!({"type": "in_app_message", "url": "https://aswpapius.com/api/deferred"});
    let schedule = modal(
        "m",
        json!({"type": "deferred", "message": null, "deferred": deferred}),
    );
    let device = Device::with(json!([schedule])).await;
    let fetches = || device.harness.transport.requests_to("/api/deferred").len();
    device
        .harness
        .transport
        .set_handler(|_| json_response(403, json!({})));
    device.custom_event("go").await;
    device.pass(DAY).await;
    assert_eq!(fetches(), 1);
    assert_eq!(device.state("m").await, Some(Idle));
    assert_eq!(device.executions("m").await, 0);

    // Not for ever: the next trigger asks again.
    device.custom_event("go").await;
    assert_eq!(fetches(), 2);
}

#[tokio::test]
async fn reports_made_right_before_shutdown_arrive() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.custom_event("go").await;
    device.reports.take();
    device.screen.last().reporter.displayed();
    let Device {
        automation,
        reports,
        screen,
        ..
    } = device;
    drop((automation, screen));
    settle().await;
    let types: Vec<_> = reports.take().into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(types, ["in_app_display"]);
}

#[tokio::test]
async fn a_stuck_hook_stops_with_the_last_handle() {
    /// Tells when it is dropped.
    struct Flag(Arc<AtomicBool>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    struct Host(Arc<AtomicBool>);
    #[async_trait]
    impl DisplayDelegate for Host {
        async fn will_display(&self, _: &MessageDetails) {
            let _flag = Flag(self.0.clone());
            pending::<()>().await;
        }
    }
    let is_dropped = Arc::new(AtomicBool::new(false));
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let host = Arc::new(Host(is_dropped.clone()));
    device.automation.set_display_delegate(Some(host));
    device.custom_event("go").await;
    assert!(!is_dropped.load(Ordering::Relaxed));
    drop(device.automation);
    settle().await;
    assert!(is_dropped.load(Ordering::Relaxed));
}
