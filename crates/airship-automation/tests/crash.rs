//! The process dies between two writes that belong together.

#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use airship_automation::{DisplayOutcome::Cancelled, ScheduleState::*};
use airship_core::StorageExt;
use common::*;
use serde_json::{Value, json};

const SOON: Duration = Duration::from_secs(5);
const RECORDS: &str = "automation.schedules";

/// Does `work`, of which the schedule records do not reach the disk, and starts a new process.
async fn crash_during(device: Device, work: impl AsyncFnOnce(&Device)) -> Device {
    let storage = device.harness.storage.clone();
    let records: Value = storage.read(RECORDS).unwrap().unwrap();
    work(&device).await;
    storage.write(RECORDS, &records).unwrap();
    device.restart(SOON).await
}

#[tokio::test]
async fn a_message_that_ended_counts_once() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.custom_event("go").await;
    let device = crash_during(device, async |device| device.screen.finish().await).await;
    assert_eq!(device.executions("m").await, 1);
    assert_eq!(device.state("m").await, Some(Idle));
    assert_eq!(device.reports.take(), [], "nothing was interrupted");
}

#[tokio::test]
async fn a_message_the_user_ended_for_good_stays_away() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.custom_event("go").await;
    let device = crash_during(device, async |device| {
        device.screen.close(Cancelled).await;
    })
    .await;
    assert_eq!(device.executions("m").await, 1);
    assert_eq!(device.state("m").await, Some(Finished));
}

#[tokio::test]
async fn actions_do_not_run_twice() {
    let actions = json!({"type": "actions", "actions": {"add_tags_action": "a"},
        "delay": {"seconds": 60}});
    let device = Device::with(json!([modal("m", actions)])).await;
    device.custom_event("go").await;
    let device = crash_during(device, async |device| {
        device.pass(60).await;
        assert_eq!(device.screen.actions.lock().len(), 1);
    })
    .await;
    device.pass(60).await;
    assert_eq!(device.executions("m").await, 1);
    assert!(device.screen.actions.lock().is_empty());
}

#[tokio::test]
async fn an_embedded_message_that_ended_is_not_offered_again() {
    let device = Device::with(json!([embedded("e", json!({}))])).await;
    device.custom_event("go").await;
    let device = crash_during(device, async |device| {
        let messages = device.automation.embedded_messages("home");
        let message = messages.borrow()[0].clone();
        message.dismiss(airship_automation::DisplayOutcome::Finished);
        settle().await;
    })
    .await;
    let messages = device.automation.embedded_messages("home");
    assert_eq!(messages.borrow().len(), 0);
    assert_eq!(device.executions("e").await, 1);
}

#[tokio::test]
async fn a_miss_counts_once() {
    let audience = json!({"audience": {"new_user": true, "miss_behavior": "penalize"},
        "delay": {"seconds": 60}});
    let device = Device::with(json!([modal("m", audience)])).await;
    device.custom_event("go").await;
    let device = crash_during(device, async |device| device.pass(60).await).await;
    device.pass(60).await;
    assert_eq!(device.executions("m").await, 1);
    assert_eq!(device.state("m").await, Some(Idle));
}

#[tokio::test]
async fn a_frequency_limit_counts_a_display_once() {
    let message = modal(
        "m",
        json!({"frequency_constraint_ids": ["twice"], "delay": {"seconds": 60}}),
    );
    let messages = json!({"in_app_messages": [message], "frequency_constraints": [
        {"id": "twice", "boundary": 2, "range": 1, "period": "days"}]});
    let device = Device::with(json!([])).await;
    device.server.publish("v2", messages, json!([]), json!({}));
    settle().await;
    device.custom_event("go").await;

    let device = crash_during(device, async |device| {
        device.pass(60).await;
        assert_eq!(device.screen.shown(), ["m"]);
    })
    .await;
    assert_eq!(device.screen.shown(), ["m"], "it was cut short at once");
    device.screen.finish().await;
    device.custom_event("go").await;
    device.pass(60).await;
    assert_eq!(device.screen.shown(), ["m", "m"], "one of two is left");
}
