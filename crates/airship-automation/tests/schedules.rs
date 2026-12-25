//! From trigger to display and back.

mod common;

use std::time::Duration;

use airship_automation::{
    DisplayOutcome::{Cancelled, NotDisplayable},
    ScheduleState::*,
};
use airship_core::{
    Feature, MemoryStorage,
    seams::AppEvent,
    testing::{harness_with, test_config},
};
use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn a_message_shows_when_triggered_until_its_limit() {
    let device = Device::with(json!([modal("m", json!({"limit": 2, "group": "g"}))])).await;
    assert_eq!(device.state("m").await, Some(Idle));
    device.custom_event("other").await;
    assert!(device.screen.shown().is_empty());

    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m"]);
    assert_eq!(device.state("m").await, Some(Executing));
    assert_eq!(device.executions("m").await, 0);
    device.screen.finish().await;
    assert_eq!(device.state("m").await, Some(Idle));

    device.custom_event("go").await;
    device.screen.finish().await;
    assert_eq!(device.executions("m").await, 2);
    assert_eq!(device.state("m").await, Some(Finished));
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m", "m"]);
}

#[tokio::test]
async fn a_malformed_schedule_leaves_its_neighbours_alone() {
    let device = Device::with(json!([
        {"id": "no triggers"},
        "not even an object",
        modal("future", json!({"type": "hologram"})),
        modal("m", json!({})),
        modal("m", json!({"priority": 5})),
    ]))
    .await;
    let schedules = device.automation.schedules().await.unwrap();
    assert_eq!(schedules.len(), 1);
    assert_eq!(schedules[0].priority, 0);
    assert_eq!(schedules[0].name.as_deref(), Some("message m"));
}

#[tokio::test]
async fn do_not_show_again_outlives_edits() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.custom_event("go").await;
    device.screen.close(Cancelled).await;
    assert_eq!(device.state("m").await, Some(Finished));
    device
        .server
        .list(json!([modal("m", json!({"priority": 1}))]));
    settle().await;
    assert_eq!(device.state("m").await, Some(Finished));
}

#[tokio::test]
async fn what_cannot_be_displayed_is_given_up_until_it_is_edited() {
    let device = Device::with(json!([modal(
        "m",
        json!({"message": {
        "name": "m", "display_type": "modal", "actions": {"a": 1}}})
    )]))
    .await;
    device.custom_event("go").await;
    device
        .screen
        .close(NotDisplayable("no such view".into()))
        .await;
    assert_eq!(device.state("m").await, Some(Finished));
    assert_eq!(device.executions("m").await, 0);
    assert!(device.screen.actions.lock().is_empty());
    device.server.list(json!([modal("m", json!({}))]));
    settle().await;
    assert_eq!(device.state("m").await, Some(Idle));
}

#[tokio::test]
async fn actions_run_on_their_own_and_after_a_message() {
    let device = Device::with(json!([
        modal(
            "a",
            json!({"type": "actions", "actions": {
            "add_tags_action": "x", "share_action": "y",
            "platform_action_overrides": {"web": {"share_action": null}}}})
        ),
        modal(
            "m",
            json!({"message": {
            "name": "m", "display_type": "modal", "actions": {"add_tags_action": "z"}}})
        ),
    ]))
    .await;
    device.automation.pause();
    device.custom_event("go").await;
    assert_eq!(
        *device.screen.actions.lock(),
        [json!({"add_tags_action": "x"})]
    );
    assert_eq!(device.executions("a").await, 1);
    device.automation.resume();
    settle().await;
    device.screen.finish().await;
    assert_eq!(
        device.screen.actions.lock()[1],
        json!({"add_tags_action": "z"})
    );
}

#[tokio::test]
async fn an_interval_rests_between_executions() {
    let device = Device::with(json!([modal("m", json!({"interval": 60}))])).await;
    device.custom_event("go").await;
    device.screen.finish().await;
    assert_eq!(device.state("m").await, Some(Paused));
    device.custom_event("go").await;
    device.pass(59).await;
    assert_eq!(device.state("m").await, Some(Paused));
    device.pass(1).await;
    assert_eq!(device.state("m").await, Some(Idle));
    device.custom_event("go").await;
    assert_eq!(device.screen.shown().len(), 2);
}

#[tokio::test]
async fn only_between_start_and_end() {
    let device = Device::with(json!([modal(
        "m",
        json!({
        "start": "2026-01-01T00:01:00Z", "end": "2026-01-01T00:02:00Z",
        "triggers": [{"type": "active_session", "goal": 1}]})
    )]))
    .await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.state("m").await, Some(Idle));
    // The session is still under way when the schedule starts.
    device.pass(60).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    assert_eq!(device.state("m").await, Some(Idle));
    device.pass(60).await;
    assert_eq!(device.state("m").await, Some(Finished));
}

/// A message for each session.
fn each_session() -> Value {
    json!([modal(
        "m",
        json!({"triggers": [{"type": "active_session", "goal": 1}]})
    )])
}

/// Time passes in single minutes, so the engine wakes in between as it does in an app.
async fn stay_for(device: &Device, minutes: u64) {
    for _ in 0..minutes {
        device.pass(60).await;
    }
}

#[tokio::test]
async fn a_session_lasts_until_the_user_is_away_for_half_an_hour() {
    let device = Device::with(each_session()).await;
    device.emit(AppEvent::AppInit).await;
    device.emit(AppEvent::Foreground).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;

    device.emit(AppEvent::Background).await;
    device.pass(29 * 60).await;
    device.emit(AppEvent::Foreground).await;
    assert_eq!(
        device.screen.shown(),
        ["m"],
        "a short break began a session"
    );

    device.emit(AppEvent::Background).await;
    device.pass(31 * 60).await;
    device.emit(AppEvent::Foreground).await;
    assert_eq!(device.screen.shown(), ["m", "m"]);
}

#[tokio::test]
async fn a_break_counts_from_the_moment_the_user_leaves() {
    let device = Device::with(each_session()).await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    stay_for(&device, 49).await;
    device.emit(AppEvent::Background).await;
    device.pass(28 * 60).await;
    device.emit(AppEvent::Foreground).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_session_goes_on_after_a_quick_restart() {
    let device = Device::with(each_session()).await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;

    let device = device.restart(Duration::from_secs(10 * 60)).await;
    device.emit(AppEvent::AppInit).await;
    assert!(
        device.screen.shown().is_empty(),
        "a restart began a session"
    );

    let device = device.restart(Duration::from_secs(31 * 60)).await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_session_goes_on_after_long_use_and_a_crash() {
    let device = Device::with(each_session()).await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    stay_for(&device, 49).await;

    let device = device.restart(Duration::from_secs(25 * 60)).await;
    device.emit(AppEvent::AppInit).await;
    assert!(device.screen.shown().is_empty(), "a crash began a session");
}

#[tokio::test]
async fn correcting_the_clock_is_no_break() {
    let device = Device::with(each_session()).await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    device.pass(3 * 60 * 60).await;
    device
        .harness
        .clock
        .set_back(Duration::from_secs(2 * 60 * 60));
    stay_for(&device, 5).await;

    let device = device.restart(Duration::from_secs(60)).await;
    device.emit(AppEvent::AppInit).await;
    assert!(device.screen.shown().is_empty());
}

/// Nobody can tell how long the user was away.
#[tokio::test]
async fn a_clock_set_back_while_the_app_is_closed_begins_a_session() {
    let device = Device::with(each_session()).await;
    device.pass(60 * 60).await;
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;

    let an_hour_earlier = Device::new(device.harness.storage);
    an_hour_earlier.server.list(each_session());
    an_hour_earlier.start().await;
    an_hour_earlier.emit(AppEvent::AppInit).await;
    assert_eq!(an_hour_earlier.screen.shown(), ["m"]);
}

#[tokio::test]
async fn schedules_count_what_happened_before_the_first_listing() {
    let device = Device::new(MemoryStorage::default());
    device.emit(AppEvent::AppInit).await;
    device.start().await;
    device.server.list(json!([modal(
        "m",
        json!({"triggers": [{"type": "app_init", "goal": 1}]})
    ),]));
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.pass(30).await;
    device.server.list(json!([modal(
        "late",
        json!({"triggers": [{"type": "app_init", "goal": 1}]})
    ),]));
    settle().await;
    assert_eq!(device.state("late").await, Some(Idle));
}

fn at_the_start(id: &str) -> Value {
    modal(
        id,
        json!({"triggers": [{"type": "app_init", "goal": 1, "id": id}]}),
    )
}

#[tokio::test]
async fn schedules_count_what_happened_before_the_server_confirmed_a_listing() {
    let device = Device::new(MemoryStorage::default());
    device.server.list(json!([modal("stored", json!({}))]));
    device.server.confirm(false);
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    device.pass(31).await;
    // The contact changed, for example, while the server cannot be reached.
    device
        .server
        .list(json!([modal("still stored", json!({}))]));
    device.server.confirm(false);
    device.pass(31).await;

    device.server.list(json!([at_the_start("new")]));
    settle().await;
    assert_eq!(device.screen.shown(), ["new"]);
    device.screen.finish().await;
    device
        .server
        .list(json!([at_the_start("new"), at_the_start("newer")]));
    settle().await;
    assert_eq!(device.state("newer").await, Some(Idle));
}

#[tokio::test]
async fn a_stored_listing_that_is_still_right_ends_the_wait_for_the_first_one() {
    let device = Device::new(MemoryStorage::default());
    device.server.list(json!([]));
    device.server.confirm(false);
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    device.pass(31).await;
    device.server.confirm(true);
    settle().await;
    device.server.list(json!([at_the_start("late")]));
    settle().await;
    assert_eq!(device.state("late").await, Some(Idle));
}

#[tokio::test]
async fn a_stored_schedule_counts_an_event_once() {
    let twice = json!([modal(
        "m",
        json!({"triggers": [{"type": "app_init", "goal": 2, "id": "t"}]})
    )]);
    let device = Device::new(MemoryStorage::default());
    device.server.list(twice.clone());
    device.server.confirm(false);
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    device.server.list(twice);
    settle().await;
    assert_eq!(device.state("m").await, Some(Idle));
    device.emit(AppEvent::AppInit).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn the_start_is_remembered_whatever_else_happens_before_the_first_listing() {
    let device = Device::new(MemoryStorage::default());
    device.server.list(json!([]));
    device.server.confirm(false);
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    for _ in 0..120 {
        device.custom_event("app_opened").await;
    }
    device.server.list(json!([at_the_start("m")]));
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn delays_wait_for_time_and_place() {
    let device = Device::with(json!([modal(
        "m",
        json!({"delay": {
        "seconds": 40, "screen": "home", "app_state": "foreground",
        "cancellation_triggers": [{"type": "custom_event_count", "goal": 1,
            "predicate": {"scope": ["event_name"], "value": {"equals": "stop"}}}]}})
    )]))
    .await;
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Triggered));
    device.pass(10).await;
    assert_eq!(device.state("m").await, Some(Prepared));
    device.pass(30).await;
    assert!(device.screen.shown().is_empty());
    device.emit(AppEvent::Background).await;
    device
        .emit(AppEvent::ScreenView {
            name: Some("home".into()),
        })
        .await;
    assert!(device.screen.shown().is_empty());
    device.emit(AppEvent::Foreground).await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;

    device.custom_event("go").await;
    device.custom_event("stop").await;
    assert_eq!(device.state("m").await, Some(Idle));
}

#[tokio::test]
async fn a_message_can_trigger_another_but_not_itself() {
    let on_display = json!({"triggers": [
        {"type": "in_app_display", "goal": 1}, {"type": "app_init", "goal": 1}]});
    let device = Device::with(json!([modal("m", on_display.clone())])).await;
    let display = |id: &str| AppEvent::InApp {
        event_type: "in_app_display".into(),
        body: json!({"id": {"message_id": id}}),
    };
    device.emit(display("m")).await;
    assert_eq!(device.state("m").await, Some(Idle));
    device.emit(display("other")).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn an_updated_app_is_noticed_once() {
    let on_update = json!([modal(
        "m",
        json!({"triggers": [{"type": "version", "goal": 1,
        "predicate": {"key": "version", "value": {"equals": "2.0"}}}]})
    )]);
    let run = async |storage: MemoryStorage, version: &str| {
        let device = Device::configured(test_config().app_version(version), storage);
        device.server.list(on_update.clone());
        device.start().await;
        let shown = device.screen.shown().len();
        if shown > 0 {
            device.screen.finish().await;
        }
        (shown, device.harness.storage.clone())
    };
    let (shown, storage) = run(MemoryStorage::default(), "1.0").await;
    assert_eq!(shown, 0, "a first run is not an update");
    let (shown, storage) = run(storage, "2.0").await;
    assert_eq!(shown, 1);
    let (shown, _) = run(storage, "2.0").await;
    assert_eq!(shown, 0);
}

fn whats_new(id: &str) -> Value {
    modal(
        id,
        json!({"triggers": [{"type": "version", "goal": 1,
            "predicate": {"key": "version", "value": {"equals": "2.0"}}}]}),
    )
}

/// Runs `version` on what the last run stored, with the listing that one had.
async fn run_version(version: &str, listing: Option<&Value>, last: Option<Device>) -> Device {
    let storage = last.map_or_else(MemoryStorage::default, |last| last.harness.storage.clone());
    let device = Device::configured(test_config().app_version(version), storage);
    if let Some(listing) = listing {
        device.server.list(listing.clone());
    }
    device.start().await;
    device
}

#[tokio::test]
async fn an_update_is_still_news_when_the_first_listing_arrives_in_a_later_run() {
    let device = run_version("1.0", None, None).await;
    let device = run_version("2.0", None, Some(device)).await;
    let device = run_version("2.0", None, Some(device)).await;
    device.server.list(json!([whats_new("m")]));
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn an_update_is_news_until_a_listing_came_that_can_react_to_it() {
    let old = json!([modal("old", json!({}))]);
    let device = run_version("1.0", Some(&old), None).await;
    let device = run_version("2.0", Some(&old), Some(device)).await;
    let device = run_version("2.0", Some(&old), Some(device)).await;
    let new = json!([whats_new("m")]);
    device.server.list(new.clone());
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;

    let device = run_version("2.0", Some(&new), Some(device)).await;
    device.server.list(json!([whats_new("late")]));
    settle().await;
    assert!(device.screen.shown().is_empty());
}

#[tokio::test]
async fn an_update_stays_news_when_only_the_listing_of_the_contact_changes() {
    let old = json!([modal("old", json!({}))]);
    let device = run_version("1.0", Some(&old), None).await;
    let device = run_version("2.0", Some(&old), Some(device)).await;
    device.server.list_for_contact(json!([]));
    settle().await;

    let device = run_version("2.0", Some(&old), Some(device)).await;
    device.server.list(json!([whats_new("m")]));
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn nothing_is_stored_while_the_feature_is_off() {
    let harness = harness_with(test_config().app_version("1.0"), MemoryStorage::default());
    let privacy = &harness.context.privacy;
    privacy.disable([Feature::InAppAutomation]).unwrap();
    let device = Device::on(harness);
    device.server.list(json!([whats_new("m")]));
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    let documents = device.harness.storage.documents();
    let automation = documents.keys().find(|key| key.starts_with("automation."));
    assert_eq!(automation, None);
}

#[tokio::test]
async fn places_with_urls_can_trigger() {
    let device = Device::with(json!([modal(
        "m",
        json!({"triggers": [
        {"type": "url_match", "goal": 1, "path_groups": "/shop/:item",
         "predicate": {"scope": ["path_groups", "item"], "value": {"equals": "shoes"}}}]})
    )]))
    .await;
    for (url, shown) in [("app://main/shop/hats", 0), ("app://main/shop/shoes", 1)] {
        device.automation.set_url(&url.parse().unwrap());
        settle().await;
        assert_eq!(device.screen.shown().len(), shown, "{url}");
    }
}

#[tokio::test]
async fn every_report_of_a_place_is_one_visit() {
    let twice = json!({"type": "url_match", "goal": 2, "path_groups": "/shop/*"});
    let device = Device::with(json!([modal("m", json!({"triggers": [twice]}))])).await;
    let shop = "app://main/shop/shoes".parse().unwrap();
    for shown in [0, 1] {
        device.automation.set_url(&shop);
        settle().await;
        assert_eq!(device.screen.shown().len(), shown);
    }
}

#[tokio::test]
async fn a_place_reported_before_the_first_listing_counts() {
    let device = Device::new(MemoryStorage::default());
    device.start().await;
    device
        .automation
        .set_url(&"app://main/shop/shoes".parse().unwrap());
    settle().await;
    let visit = json!({"type": "url_match", "goal": 1, "path_groups": "/shop/*"});
    device
        .server
        .list(json!([modal("m", json!({"triggers": [visit]}))]));
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

/// The path examples of the web guide for URL triggers. The two misses are not in the guide.
#[tokio::test]
async fn the_path_patterns_of_the_web_guide_match() {
    for (pattern, path, matches) in [
        ("/products*", "/products/1109/reviews", true),
        ("/products*", "/products/reviews", true),
        ("/products/reviews", "/products/reviews", true),
        ("/products/reviews", "/products/1109/reviews", false),
        ("/products/:id/reviews", "/products/1109/reviews", true),
        ("/products/:id/reviews", "/products/reviews", false),
        (
            "/cart/:cart_id/checkout/complete",
            "/cart/77/checkout/complete",
            true,
        ),
    ] {
        let trigger = json!({"type": "url_match", "goal": 1, "path_groups": pattern});
        let device = Device::with(json!([modal("m", json!({"triggers": [trigger]}))])).await;
        let url = format!("https://example.com{path}?utm_campaign=winter_clearance#my-anchor");
        device.automation.set_url(&url.parse().unwrap());
        settle().await;
        let is_shown = !device.screen.shown().is_empty();
        assert_eq!(is_shown, matches, "{pattern} for {path}");
    }
}

#[tokio::test]
async fn a_schedule_that_waits_for_a_region_is_kept_and_never_fires() {
    let regions = json!([{"type": "region_enter", "goal": 1}, {"type": "region_exit", "goal": 1}]);
    let device = Device::with(json!([
        modal("r", json!({"triggers": regions})),
        modal("m", json!({})),
    ]))
    .await;
    device.emit(AppEvent::Foreground).await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m"]);
    assert_eq!(device.state("r").await, Some(Idle));
}

#[tokio::test]
async fn schedules_related_by_the_ledger_share_a_limit() {
    let shared = json!({"limit": 1, "ledger_config": {"shared_id": "launch"},
        "limit_config": {"type": "shared"}});
    let device = Device::with(json!([modal("a", shared.clone()), modal("b", shared)])).await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["a"]);
    device.screen.finish().await;
    device.pass(60).await;
    assert_eq!(device.screen.shown(), ["a"]);
    assert_eq!(device.state("b").await, Some(Finished));
}

#[tokio::test]
async fn nothing_runs_while_the_feature_is_off() {
    let device = Device::with(json!([
        modal("m", json!({"priority": 1})),
        embedded("e", json!({})),
    ]))
    .await;
    let privacy = &device.harness.context.privacy;
    privacy.disable([Feature::InAppAutomation]).unwrap();
    settle().await;
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Idle));

    privacy.enable([Feature::InAppAutomation]).unwrap();
    settle().await;
    let messages = device.automation.embedded_messages("home");
    device.automation.pause();
    device.custom_event("go").await;
    assert_eq!(messages.borrow().len(), 1);
    assert_eq!(device.state("m").await, Some(Prepared));
    privacy.disable([Feature::InAppAutomation]).unwrap();
    device.automation.resume();
    settle().await;
    assert_eq!(messages.borrow().len(), 0);

    privacy.enable([Feature::InAppAutomation]).unwrap();
    settle().await;
    assert_eq!(messages.borrow().len(), 0);
    assert!(device.screen.shown().is_empty());
    assert_eq!(device.state("m").await, Some(Idle));
}

fn purchase() -> AppEvent {
    AppEvent::CustomEvent {
        name: "go".into(),
        value: None,
        body: json!({"event_name": "go", "item": "a secret gift"}),
    }
}

/// Whether anything stored tells what the user bought.
fn remembers_the_purchase(device: &Device) -> bool {
    let documents = device.harness.storage.documents();
    documents
        .values()
        .any(|document| document.to_string().contains("a secret gift"))
}

#[tokio::test]
async fn the_event_behind_a_message_is_forgotten_when_the_feature_is_switched_off() {
    let device = Device::with(json!([
        modal("shown", json!({"priority": -1})),
        modal("waiting", json!({})),
        embedded("offered", json!({})),
    ]))
    .await;
    device.emit(purchase()).await;
    assert_eq!(device.screen.shown(), ["shown"]);
    assert!(remembers_the_purchase(&device));

    let privacy = &device.harness.context.privacy;
    privacy.disable([Feature::InAppAutomation]).unwrap();
    settle().await;
    assert!(!remembers_the_purchase(&device));
    assert_eq!(device.state("shown").await, Some(Executing));
    device.screen.finish().await;
    assert_eq!(device.executions("shown").await, 1);
}

#[tokio::test]
async fn a_remote_switch_off_holds_messages_back_and_keeps_what_fired() {
    let device = Device::with(json!([
        modal("m", json!({"delay": {"seconds": 60}})),
        embedded("e", json!({})),
    ]))
    .await;
    device.emit(purchase()).await;
    let messages = device.automation.embedded_messages("home");
    assert_eq!(messages.borrow().len(), 1);

    let privacy = &device.harness.context.privacy;
    privacy.set_remotely_disabled([Feature::InAppAutomation].into());
    device.pass(90).await;
    device.custom_event("other").await;
    assert_eq!(messages.borrow().len(), 0);
    assert!(device.screen.shown().is_empty());
    assert!(remembers_the_purchase(&device));

    privacy.set_remotely_disabled([].into());
    settle().await;
    assert_eq!(messages.borrow().len(), 1);
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn an_opt_out_during_a_remote_switch_off_forgets_what_fired() {
    let device = Device::with(json!([modal("m", json!({"delay": {"seconds": 60}}))])).await;
    device.emit(purchase()).await;
    let privacy = &device.harness.context.privacy;
    privacy.set_remotely_disabled([Feature::InAppAutomation].into());
    settle().await;
    privacy.disable([Feature::InAppAutomation]).unwrap();
    privacy.enable([Feature::InAppAutomation]).unwrap();
    settle().await;
    assert!(!remembers_the_purchase(&device));

    privacy.set_remotely_disabled([].into());
    device.pass(90).await;
    assert!(device.screen.shown().is_empty());
}

#[tokio::test]
async fn an_event_is_forgotten_when_the_app_starts_with_the_feature_off() {
    let device = Device::with(json!([modal("m", json!({"delay": {"seconds": 60}}))])).await;
    device.emit(purchase()).await;
    assert!(remembers_the_purchase(&device));
    let harness = harness_with(test_config(), device.harness.storage.clone());
    drop(device);
    settle().await;
    let privacy = &harness.context.privacy;
    privacy.disable([Feature::InAppAutomation]).unwrap();
    let device = Device::on(harness);
    device.start().await;
    assert!(!remembers_the_purchase(&device));
}

#[tokio::test]
async fn the_config_can_switch_it_off() {
    let config = test_config().in_app_automation_enabled(false);
    let device = Device::configured(config, MemoryStorage::default());
    device.server.list(json!([modal("m", json!({}))]));
    device.start().await;
    device.custom_event("go").await;
    assert_eq!(device.automation.schedules().await.unwrap(), []);
    assert!(device.screen.shown().is_empty());
}

#[tokio::test]
async fn everything_stops_with_the_last_handle() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    let Device {
        automation, server, ..
    } = device;
    let messages = automation.embedded_messages("home");
    assert_eq!(server.snapshot.receiver_count(), 1);
    drop(automation);
    settle().await;
    assert_eq!(server.snapshot.receiver_count(), 0);
    assert!(messages.has_changed().is_err());
}
