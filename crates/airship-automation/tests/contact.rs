//! What a change of user does to messages that were on their way to the one before.

#![allow(clippy::unwrap_used)]

mod common;

use std::{sync::Arc, time::Duration};

use airship_automation::{DisplayOutcome, ScheduleState::*};
use airship_core::{
    Feature, MemoryStorage,
    seams::AppEvent,
    testing::{json_body, json_response},
};
use common::*;
use serde_json::{Value, json};

/// Asks the server for its message.
fn personal(mut schedule: Value) -> Value {
    let content = json!({
        "type": "deferred",
        "message": null,
        "deferred": {"type": "in_app_message", "url": "https://aswpapius.com/api/deferred"},
    });
    merge(&mut schedule, content);
    schedule
}

/// A server that puts the contact's id into the name of the message.
fn greets_by_name(device: &Device, display: Value) {
    device.harness.transport.set_handler(move |request| {
        let mut message = display.clone();
        merge(
            &mut message,
            json!({"name": json_body(request)["contact_id"]}),
        );
        json_response(200, json!({"audience_match": true, "message": message}))
    });
}

fn a_modal() -> Value {
    json!({"display_type": "modal", "display": {}})
}

fn in_a_view() -> Value {
    embedded("e", json!({}))["message"].clone()
}

fn names_in_view(device: &Device) -> Vec<String> {
    let messages = device.automation.embedded_messages("home");
    let messages = messages.borrow();
    let names = messages.iter().map(|it| it.message.message.name.clone());
    names.collect()
}

async fn paused_device(schedules: Value) -> Device {
    let device = Device::new(MemoryStorage::default());
    greets_by_name(&device, a_modal());
    device.automation.pause();
    device.server.list(schedules);
    device.start().await;
    device
}

#[tokio::test]
async fn a_waiting_message_is_prepared_again_for_the_next_user() {
    let device = paused_device(json!([personal(modal("m", json!({})))])).await;
    device.identity.enter("ada");
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Prepared));

    device.identity.leave();
    device.automation.resume();
    settle().await;
    assert!(device.screen.shown().is_empty(), "nobody knows who is next");
    device.identity.enter("bob");
    settle().await;
    assert_eq!(device.screen.last().message.name, "bob");
    assert_eq!(device.executions("m").await, 0, "ada's was never shown");
}

#[tokio::test]
async fn a_message_about_to_show_does_not_show_to_the_next_user() {
    let device = paused_device(json!([personal(modal("m", json!({})))])).await;
    device.identity.enter("ada");
    device.custom_event("go").await;
    let ada = device.identity.clone();
    device.server.when_asked(move || ada.enter("bob"));
    device.automation.resume();
    settle().await;
    let shown = device.screen.last();
    assert_eq!(shown.message.name, "bob");
    assert_eq!(device.screen.shown().len(), 1);
}

#[tokio::test]
async fn a_miss_of_one_user_does_not_end_the_schedule_for_the_next() {
    let schedule = personal(modal("m", json!({})));
    let device = Device::with(json!([schedule])).await;
    device.identity.enter("ada");
    let identity = device.identity.clone();
    device.harness.transport.set_handler(move |request| {
        if json_body(request)["contact_id"] == "ada" {
            identity.enter("bob");
            let answer = json!({"audience_match": false, "miss_behavior": "cancel"});
            return json_response(200, answer);
        }
        let message = json!({"name": "m", "display_type": "modal", "display": {}});
        json_response(200, json!({"audience_match": true, "message": message}))
    });
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m"]);
    assert_eq!(device.executions("m").await, 0);
}

#[tokio::test]
async fn an_embedded_message_is_replaced_when_the_user_changes() {
    for was_seen in [false, true] {
        let device = Device::with(json!([personal(modal("m", json!({})))])).await;
        greets_by_name(&device, in_a_view());
        device.identity.enter("ada");
        device.custom_event("go").await;
        assert_eq!(names_in_view(&device), ["ada"]);
        if was_seen {
            device.automation.embedded_messages("home").borrow()[0].displayed();
            settle().await;
        }

        device.identity.leave();
        device.pass(1).await;
        assert_eq!(names_in_view(&device), [""; 0], "seen: {was_seen}");
        device.identity.enter("bob");
        device.pass(1).await;
        assert_eq!(names_in_view(&device), ["bob"], "seen: {was_seen}");
    }
}

#[tokio::test]
async fn a_message_on_screen_stays_when_the_user_changes() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.custom_event("go").await;
    device.identity.enter("bob");
    device.pass(5).await;
    assert_eq!(device.state("m").await, Some(Executing));
    device.screen.close(DisplayOutcome::Finished).await;
    assert_eq!(device.executions("m").await, 1);
}

#[tokio::test]
async fn a_message_on_screen_does_not_keep_the_contact_after_an_opt_out() {
    // The random ids in the storage can contain a name like "ada".
    let user = "user-1";
    let storage_names_user = |device: &Device| {
        let documents = device.harness.storage.documents();
        let mut documents = documents.values();
        documents.any(|document| document.to_string().contains(user))
    };
    for feature in [Feature::InAppAutomation, Feature::Contacts] {
        let device = Device::new(MemoryStorage::default());
        device.identity.enter(user);
        device.server.list(json!([modal("m", json!({}))]));
        device.start().await;
        device.custom_event("go").await;
        assert!(storage_names_user(&device));

        let privacy = &device.harness.context.privacy;
        privacy.disable([feature]).unwrap();
        settle().await;
        assert_eq!(device.state("m").await, Some(Executing));
        assert!(!storage_names_user(&device), "{feature:?}");
        device.screen.close(DisplayOutcome::Finished).await;
        assert_eq!(device.executions("m").await, 1);
    }
}

async fn state_after_listing(device: &Device, name: &str) -> airship_automation::ScheduleState {
    let trigger = json!({"triggers": [{"type": "custom_event_count", "goal": 1,
        "predicate": {"scope": ["event_name"], "value": {"equals": name}}}]});
    device.server.list(json!([modal(name, trigger)]));
    settle().await;
    device.state(name).await.unwrap()
}

#[tokio::test]
async fn a_new_schedule_does_not_count_what_the_user_before_did() {
    let device = Device::with(json!([])).await;
    device.identity.enter("ada");
    device.custom_event("ada_paid").await;
    device.identity.leave();
    device.custom_event("bob_signed_in").await;
    device.identity.enter("bob");
    device.custom_event("bob_paid").await;
    assert_eq!(state_after_listing(&device, "ada_paid").await, Idle);
    for name in ["bob_signed_in", "bob_paid"] {
        assert_eq!(state_after_listing(&device, name).await, Executing);
        device.screen.finish().await;
        device.pass(1).await;
    }
}

#[tokio::test]
async fn the_first_listing_counts_the_start_although_the_server_names_the_user_later() {
    let device = Device::new(MemoryStorage::default());
    device.identity.enter_unconfirmed("local");
    device.start().await;
    device.emit(AppEvent::AppInit).await;
    device.identity.enter("ada");
    device.pass(60).await;
    let on_start = json!({"triggers": [{"type": "app_init", "goal": 1}]});
    device.server.list(json!([modal("m", on_start)]));
    settle().await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn the_first_listing_does_not_count_what_another_user_did_before_the_server_named_anyone() {
    for (next, state) in [("ada", Idle), ("someone", Executing)] {
        let device = Device::new(MemoryStorage::default());
        device.identity.enter_unconfirmed("someone");
        device.start().await;
        device.custom_event("paid").await;
        device.pass(60).await;
        device.identity.enter(next);
        assert_eq!(state_after_listing(&device, "paid").await, state, "{next}");
    }
}

/// Not what [`Identity`](airship_core::seams::Identity) promises, but no reason to spin.
#[tokio::test]
async fn an_identity_that_contradicts_itself_is_asked_ever_more_slowly() {
    let device = Device::with(json!([personal(modal("m", json!({})))])).await;
    let identity: Arc<FakeIdentity> = device.identity.clone();
    device.harness.transport.set_handler(move |_| {
        identity.enter(&uuid::Uuid::new_v4().to_string());
        json_response(200, json!({"audience_match": true, "message": in_a_view()}))
    });
    device.custom_event("go").await;
    let asked = || device.harness.transport.requests_to("/api/deferred").len();
    let before = asked();
    assert!(before <= 3, "asked {before} times");
    device.harness.clock.advance(Duration::from_secs(5 * 60));
    settle().await;
    assert!(asked() > before);
}
