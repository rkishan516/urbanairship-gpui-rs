//! Which message is on screen, and when the next one may follow.

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use airship_automation::{
    CustomMessageDelegate, DisplayDelegate, DisplayOutcome, MessageDetails, PreparedMessage,
    ScheduleState::*,
};
use airship_core::{MemoryStorage, seams::AppEvent, testing::test_config};
use async_trait::async_trait;
use common::*;
use parking_lot::Mutex;
use serde_json::json;

#[tokio::test]
async fn one_at_a_time_by_priority_with_a_break_in_between() {
    let device = Device::with(json!([
        modal("last", json!({"priority": 2})),
        modal("first", json!({"priority": -1})),
        modal("second", json!({"priority": 0})),
    ]))
    .await;
    device
        .automation
        .set_display_interval(Duration::from_secs(30));
    assert_eq!(
        device.automation.display_interval(),
        Duration::from_secs(30)
    );
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["first"]);
    device.pass(600).await;
    assert_eq!(device.screen.shown(), ["first"]);
    device.screen.finish().await;
    device.pass(29).await;
    assert_eq!(device.screen.shown(), ["first"]);
    device.pass(1).await;
    assert_eq!(device.screen.shown(), ["first", "second"]);
    device.screen.finish().await;
    device.automation.set_display_interval(Duration::ZERO);
    settle().await;
    assert_eq!(device.screen.shown(), ["first", "second", "last"]);
}

/// The guide on message priority: "If a user receives two messages with the same priority, the
/// more recently updated message appears first." The Web SDK was measured to do something else. It
/// goes by the order of the listing at the first visit and by the ids at the next. The rule of the
/// guide gives one order at every start.
#[tokio::test]
async fn of_messages_with_one_priority_the_one_edited_last_shows_first() {
    let edited = |day: u8| json!({"last_updated": format!("2026-01-{day:02}T00:00:00")});
    let device = Device::with(json!([
        modal("a", edited(5)),
        modal("b", edited(20)),
        modal("c", edited(10)),
    ]))
    .await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["b"]);
    device.screen.finish().await;
    device.screen.finish().await;
    assert_eq!(device.screen.shown(), ["b", "c", "a"]);
}

/// The guide does not say whether a later edit also outranks an earlier trigger. The Web SDK was
/// measured to go by the trigger, and so does the Android SDK.
#[tokio::test]
async fn an_earlier_trigger_outranks_a_later_edit() {
    let on_return = json!([{"type": "custom_event_count", "goal": 1, "id": "b-return",
        "predicate": {"scope": ["event_name"], "value": {"equals": "return"}}}]);
    let device = Device::with(json!([
        modal(
            "a",
            json!({"last_updated": "2026-01-20T00:00:00", "triggers": on_return})
        ),
        modal("b", json!({"last_updated": "2026-01-05T00:00:00"})),
    ]))
    .await;
    device.automation.pause();
    device.custom_event("go").await;
    device.pass(1).await;
    device.custom_event("return").await;
    device.automation.resume();
    settle().await;
    assert_eq!(device.screen.shown(), ["b"]);
}

#[tokio::test]
async fn an_immediate_message_does_not_queue_but_respects_a_pause() {
    let immediate = json!({"priority": 9, "message": {
        "display_type": "banner", "display_behavior": "immediate"}});
    let device = Device::with(json!([modal("m", json!({})), modal("now", immediate)])).await;
    device.automation.pause();
    assert!(device.automation.is_paused());
    device.custom_event("go").await;
    assert!(device.screen.shown().is_empty());
    device.automation.resume();
    settle().await;
    assert_eq!(device.screen.shown(), ["m", "now"]);
}

#[tokio::test]
async fn the_config_can_start_paused() {
    let config = test_config().start_in_paused_state(true);
    let device = Device::configured(config, MemoryStorage::default());
    device.server.list(json!([modal("m", json!({}))]));
    device.start().await;
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Prepared));
    device.automation.resume();
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_pause_right_after_a_resume_holds() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.automation.pause();
    device.automation.resume();
    device.automation.pause();
    device.custom_event("go").await;
    assert!(device.screen.shown().is_empty());
    device.automation.resume();
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

/// The Web SDK shows one of them. The others wait until something else triggers.
#[tokio::test]
async fn after_a_pause_all_that_waited_shows_one_after_the_other() {
    for starts_paused in [false, true] {
        let config = test_config().start_in_paused_state(starts_paused);
        let device = Device::configured(config, MemoryStorage::default());
        let (a, b, c) = (
            modal("a", json!({"priority": 1})),
            modal("b", json!({"priority": 2})),
            modal("c", json!({"priority": 3})),
        );
        device.server.list(json!([c, a, b]));
        device.start().await;
        if !starts_paused {
            device.automation.pause();
        }
        device.custom_event("go").await;
        device.pass(600).await;
        assert!(device.screen.shown().is_empty());
        device.automation.resume();
        settle().await;
        assert_eq!(device.screen.shown(), ["a"]);
        device.screen.finish().await;
        assert_eq!(device.screen.shown(), ["a", "b"]);
        device.screen.finish().await;
        assert_eq!(device.screen.shown(), ["a", "b", "c"]);
    }
}

/// Writes down what it is told.
#[derive(Default)]
struct Host {
    is_ready: AtomicBool,
    calls: Mutex<Vec<String>>,
}

impl Host {
    fn note(&self, call: &str, message: &MessageDetails) {
        self.calls.lock().push(format!("{call} {}", message.id));
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.lock())
    }
}

#[async_trait]
impl DisplayDelegate for Host {
    async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
        self.note("ready?", message);
        self.is_ready.load(Ordering::Relaxed)
    }

    async fn will_display(&self, message: &MessageDetails) {
        self.note("will", message);
    }

    async fn finished_display(&self, message: &MessageDetails) {
        self.note("finished", message);
    }
}

#[tokio::test]
async fn the_host_decides_when() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let host = Arc::new(Host::default());
    device.automation.set_display_delegate(Some(host.clone()));
    device.custom_event("go").await;
    assert_eq!(host.calls(), ["ready? m"]);
    device.pass(15).await;
    assert_eq!(host.calls(), ["ready? m"]);
    device.emit(AppEvent::ScreenView { name: None }).await;
    assert_eq!(host.calls(), ["ready? m"]);
    host.is_ready.store(true, Ordering::Relaxed);
    device.automation.notify_display_conditions_changed();
    settle().await;
    assert_eq!(host.calls(), ["ready? m", "will m"]);
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    assert_eq!(host.calls(), ["finished m"]);
}

#[tokio::test]
async fn a_message_the_host_held_back_is_offered_again_after_a_pause() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let host = Arc::new(Host::default());
    device.automation.set_display_delegate(Some(host.clone()));
    device.custom_event("go").await;
    assert_eq!(host.calls(), ["ready? m"]);
    device.automation.pause();
    settle().await;
    host.is_ready.store(true, Ordering::Relaxed);
    device.automation.resume();
    settle().await;
    assert_eq!(host.calls(), ["ready? m", "will m"]);
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_host_that_refuses_is_asked_once_for_each_resume() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let host = Arc::new(Host::default());
    device.automation.set_display_delegate(Some(host.clone()));
    device.custom_event("go").await;
    assert_eq!(host.calls(), ["ready? m"]);
    for seconds in [0, 1, 14, 15, 16, 600] {
        device.automation.pause();
        device.pass(seconds).await;
        device.automation.resume();
        settle().await;
        assert_eq!(host.calls(), ["ready? m"], "a pause of {seconds} seconds");
        device.automation.resume();
        settle().await;
        assert!(host.calls().is_empty(), "nothing was paused");
    }
}

/// The engine may get to the event before it learns that the pause is over.
#[tokio::test]
async fn an_event_right_before_a_resume_does_not_make_it_ask_twice() {
    for _ in 0..50 {
        let device = Device::with(json!([modal("m", json!({}))])).await;
        let host = Arc::new(Host::default());
        device.automation.set_display_delegate(Some(host.clone()));
        device.automation.pause();
        device.custom_event("go").await;
        let other = json!({"event_name": "other"});
        device
            .harness
            .context
            .app_events
            .emit(AppEvent::CustomEvent {
                name: "other".into(),
                value: None,
                body: other,
            });
        device.automation.resume();
        settle().await;
        assert_eq!(host.calls(), ["ready? m"]);
    }
}

#[tokio::test]
async fn a_message_held_back_while_the_user_was_away_is_offered_on_the_return() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let host = Arc::new(Host::default());
    device.automation.set_display_delegate(Some(host.clone()));
    device.emit(AppEvent::Background).await;
    device.custom_event("go").await;
    assert_eq!(host.calls(), ["ready? m"]);
    host.is_ready.store(true, Ordering::Relaxed);
    device.emit(AppEvent::Foreground).await;
    assert_eq!(host.calls(), ["ready? m", "will m"]);
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_message_the_host_held_back_is_offered_again_when_another_closes() {
    /// Has no time for message a until it says so.
    #[derive(Default)]
    struct Busy {
        has_time: AtomicBool,
    }
    #[async_trait]
    impl DisplayDelegate for Busy {
        async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
            message.name != "message a" || self.has_time.load(Ordering::Relaxed)
        }
    }
    let device = Device::with(json!([modal("a", json!({})), modal("b", json!({}))])).await;
    let host = Arc::new(Busy::default());
    device.automation.set_display_delegate(Some(host.clone()));
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["b"]);
    host.has_time.store(true, Ordering::Relaxed);
    device.screen.finish().await;
    assert_eq!(device.screen.shown(), ["b", "a"]);
}

#[tokio::test]
async fn the_host_is_told_what_the_schedule_says_about_its_message() {
    #[derive(Default)]
    struct Listener(Mutex<Vec<MessageDetails>>);
    #[async_trait]
    impl DisplayDelegate for Listener {
        async fn will_display(&self, message: &MessageDetails) {
            self.0.lock().push(message.clone());
        }
    }
    let labelled = json!({
        "message_type": "commercial",
        "campaigns": {"categories": ["fares"]},
        "message": {"name": "Deals", "display_type": "modal", "display": {},
            "extra": {"deck": "upper"}},
    });
    let plain = json!({"priority": 1});
    let device = Device::with(json!([modal("a", labelled), modal("b", plain)])).await;
    let listener = Arc::new(Listener::default());
    device
        .automation
        .set_display_delegate(Some(listener.clone()));
    device.custom_event("go").await;
    device.screen.finish().await;

    let heard = listener.0.lock().clone();
    let ids: Vec<_> = heard.iter().map(|it| it.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    let names: Vec<_> = heard.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["Deals", "message b"]);
    let types: Vec<_> = heard.iter().map(|it| it.message_type.as_deref()).collect();
    assert_eq!(types, [Some("commercial"), None]);
    assert_eq!(heard[0].campaigns, Some(json!({"categories": ["fares"]})));
    assert_eq!(heard[0].extras, Some(json!({"deck": "upper"})));
    assert_eq!((&heard[1].campaigns, &heard[1].extras), (&None, &None));
}

#[tokio::test]
async fn a_refused_message_lets_others_pass() {
    struct Picky;
    #[async_trait]
    impl DisplayDelegate for Picky {
        async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
            message.name != "message a"
        }
    }
    let device = Device::with(json!([modal("a", json!({})), modal("b", json!({}))])).await;
    device
        .automation
        .set_display_delegate(Some(Arc::new(Picky)));
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["b"]);
    assert_eq!(device.state("a").await, Some(Prepared));
}

#[tokio::test]
async fn a_host_that_panics_harms_only_its_message() {
    struct Broken;
    #[async_trait]
    impl CustomMessageDelegate for Broken {
        async fn display(&self, _: PreparedMessage) -> DisplayOutcome {
            panic!("on purpose")
        }
    }
    let custom = json!({"message": {"display_type": "custom", "display": {"custom": 1}}});
    let device = Device::with(json!([
        modal("c", custom),
        modal("m", json!({"priority": 1})),
    ]))
    .await;
    device
        .automation
        .set_custom_message_delegate(Some(Arc::new(Broken)));
    device.custom_event("go").await;
    assert_eq!(device.state("c").await, Some(Finished));
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn embedded_messages_wait_in_their_view() {
    let device = Device::with(json!([
        embedded("b", json!({"priority": 2})),
        embedded("a", json!({"priority": 1})),
        modal("m", json!({})),
    ]))
    .await;
    let host = Arc::new(Host::default());
    host.is_ready.store(true, Ordering::Relaxed);
    device.automation.set_display_delegate(Some(host.clone()));
    device.automation.pause();
    let mut messages = device.automation.embedded_messages("home");
    let ids = |messages: &tokio::sync::watch::Receiver<Arc<[_]>>| -> Vec<String> {
        let messages = messages.borrow();
        let ids = messages
            .iter()
            .map(|m: &airship_automation::EmbeddedMessage| m.message.details.id.clone());
        ids.collect()
    };
    device.custom_event("go").await;
    assert!(messages.has_changed().unwrap());
    assert_eq!(ids(&messages), ["a", "b"]);
    assert!(
        device
            .automation
            .embedded_messages("elsewhere")
            .borrow()
            .is_empty()
    );
    assert!(device.screen.shown().is_empty());
    host.calls();

    // Once in view, it stays there until it is dismissed.
    let b = messages.borrow_and_update()[1].clone();
    b.displayed();
    b.displayed();
    settle().await;
    assert_eq!(ids(&messages), ["b", "a"]);
    assert_eq!(host.calls(), ["will b"]);
    assert_eq!(device.reports.take().len(), 2);
    assert_eq!(device.executions("b").await, 0);

    b.dismiss(DisplayOutcome::Finished);
    b.dismiss(DisplayOutcome::Finished);
    settle().await;
    assert_eq!(ids(&messages), ["a"]);
    assert_eq!(host.calls(), ["finished b"]);
    assert_eq!(device.executions("b").await, 1);
    assert_eq!(device.state("b").await, Some(Idle));
}

#[tokio::test]
async fn an_embedded_message_that_leaves_the_listing_goes_unless_in_view() {
    let device = Device::with(json!([
        embedded("a", json!({})),
        embedded("b", json!({})),
        embedded("c", json!({})),
    ]))
    .await;
    let messages = device.automation.embedded_messages("home");
    device.custom_event("go").await;
    messages.borrow()[0].displayed();
    settle().await;
    device
        .server
        .list(json!([embedded("c", json!({"priority": 3}))]));
    settle().await;
    let ids: Vec<_> = {
        let messages = messages.borrow();
        messages
            .iter()
            .map(|m| (m.message.details.id.clone(), m.message.priority))
            .collect()
    };
    assert_eq!(ids, [("a".to_owned(), 0), ("c".to_owned(), 3)]);
    assert_eq!(device.state("b").await, Some(Finished));
}
