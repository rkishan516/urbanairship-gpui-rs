//! What a new process makes of what the last one left.

mod common;

use std::time::Duration;

use airship_automation::ScheduleState::*;
use airship_core::{MemoryStorage, StorageExt};
use common::*;
use serde_json::{Value, json};

const SOON: Duration = Duration::from_secs(5);

#[tokio::test]
async fn trigger_counts_and_executions_carry_over() {
    let count_to = |goal: i64| json!({"limit": 1, "triggers": [{"type": "custom_event_count", "goal": goal, "id": "t"}]});
    let device = Device::with(json!([modal("m", count_to(3))])).await;
    device.custom_event("a").await;
    device.custom_event("b").await;
    let device = device.restart(SOON).await;
    assert!(device.screen.shown().is_empty());
    device.custom_event("c").await;
    assert_eq!(device.screen.shown(), ["m"]);
    device.screen.finish().await;
    let device = device.restart(SOON).await;
    assert_eq!(device.state("m").await, Some(Finished));
    assert_eq!(device.executions("m").await, 1);
}

#[tokio::test]
async fn a_waiting_message_waits_on() {
    let device = Device::with(json!([modal("m", json!({"delay": {"seconds": 60}}))])).await;
    device.custom_event("go").await;
    let device = device.restart(Duration::from_secs(50)).await;
    assert_eq!(device.state("m").await, Some(Prepared));
    device.pass(9).await;
    assert!(device.screen.shown().is_empty());
    device.pass(1).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn an_interrupted_message_counts_and_is_reported() {
    let device = Device::with(json!([modal("m", json!({"interval": 10}))])).await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["m"]);
    let device = device.restart(SOON).await;
    assert_eq!(device.executions("m").await, 1);
    assert_eq!(device.state("m").await, Some(Paused));
    let resolution = json!({
        "id": {"message_id": "m"}, "source": "urban-airship", "context": {},
        "resolution": {"type": "interrupted", "display_time": "0.000"},
    });
    assert_eq!(
        device.reports.take(),
        [("in_app_resolution".into(), resolution)]
    );
    device.pass(10).await;
    assert_eq!(device.state("m").await, Some(Idle));
}

#[tokio::test]
async fn an_embedded_message_comes_back() {
    let device = Device::with(json!([embedded("e", json!({}))])).await;
    device.custom_event("go").await;
    device.automation.embedded_messages("home").borrow()[0].displayed();
    settle().await;
    let device = device.restart(SOON).await;
    assert_eq!(
        device.automation.embedded_messages("home").borrow().len(),
        1
    );
    assert_eq!(device.executions("e").await, 0);
    assert_eq!(device.reports.take(), []);
}

#[tokio::test]
async fn unlisted_schedules_are_remembered_for_their_grace_period() {
    let ending = json!({"end": "2026-01-02T00:00:00Z", "edit_grace_period": 2});
    let device = Device::with(json!([modal("m", ending), modal("other", json!({}))])).await;
    device.server.list(json!([modal("other", json!({}))]));
    settle().await;
    assert_eq!(device.state("m").await, Some(Finished));
    let device = device.restart(Duration::from_secs(3 * 86_400 - 1)).await;
    assert_eq!(device.state("m").await, Some(Finished));
    let device = device.restart(Duration::from_secs(1)).await;
    assert_eq!(device.state("m").await, None);
}

#[tokio::test]
async fn damaged_storage_costs_only_what_is_damaged() {
    let schedules = json!([modal("a", json!({})), modal("b", json!({}))]);
    let device = Device::with(schedules).await;
    let storage = &device.harness.storage;
    let mut records: Value = storage.read("automation.schedules").unwrap().unwrap();
    records["a"] = json!("garbage");
    storage.write("automation.schedules", &records).unwrap();
    storage
        .write("automation.ledger", &json!({"not": "a list"}))
        .unwrap();
    let device = device.restart(SOON).await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["a"]);
    assert_eq!(device.state("b").await, Some(Prepared));
}

#[test]
fn the_handle_works_from_any_executor() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let device = {
        let _inside = runtime.enter();
        Device::new(MemoryStorage::default())
    };
    device.server.list(json!([modal("m", json!({}))]));
    device.automation.start();
    let schedules = futures::executor::block_on(device.automation.schedules()).unwrap();
    assert_eq!(schedules.len(), 1);
}
