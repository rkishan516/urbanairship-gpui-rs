//! What is asked between a trigger and a display, and what each answer leads to.

mod common;

use std::{sync::atomic::Ordering, time::Duration};

use airship_automation::{DisplayType, ScheduleState::*};
use airship_core::{
    Error, MemoryStorage, Result,
    testing::{json_body, json_response, test_config},
};
use common::*;
use serde_json::{Value, json};

fn nobody() -> Value {
    json!({"tags": {"tag": "nobody"}})
}

fn deferred(extra: Value) -> Value {
    let mut deferred =
        json!({"type": "in_app_message", "url": "https://aswpapius.com/api/deferred"});
    merge(&mut deferred, extra);
    modal(
        "m",
        json!({"type": "deferred", "message": null, "deferred": deferred}),
    )
}

/// Triggers a deferred schedule whose server gives this answer.
async fn answered(
    schedule: Value,
    answer: impl Fn() -> Result<airship_core::HttpResponse> + Send + Sync + 'static,
) -> Device {
    let device = Device::with(json!([schedule])).await;
    device.harness.transport.set_handler(move |_| answer());
    device.custom_event("go").await;
    device
}

#[tokio::test]
async fn a_deferred_message_is_fetched_for_the_event_that_fired() {
    let device = answered(deferred(json!({})), || {
        json_response(
            200,
            json!({"audience_match": true, "message": {
            "name": "fresh", "display_type": "html", "display": {"url": "https://x.test"}}}),
        )
    })
    .await;
    let requests = device.harness.transport.requests_to("/api/deferred");
    assert_eq!(requests.len(), 1);
    let body = json_body(&requests[0]);
    assert_eq!(body["platform"], "web");
    assert_eq!(body["channel_id"], "a channel");
    assert_eq!(body["contact_id"], "a contact");
    assert_eq!(
        body["trigger"].to_string(),
        r#"{"event":{"event_name":"go"},"goal":1,"type":"custom_event_count"}"#
    );
    let shown = device.screen.last();
    assert_eq!(shown.message.name, "fresh");
    assert_eq!(shown.message.display_type, DisplayType::Html);
    assert_eq!(shown.message.display["url"], "https://x.test");
}

#[tokio::test]
async fn deferred_actions() {
    let schedule = deferred(json!({"type": "actions"}));
    let device = answered(schedule, || {
        json_response(
            200,
            json!({"audience_match": true, "actions": {"add_tags_action": "x"}}),
        )
    })
    .await;
    assert_eq!(
        *device.screen.actions.lock(),
        [json!({"add_tags_action": "x"})]
    );
}

#[tokio::test]
async fn a_deferred_miss_names_its_own_behaviour() {
    for (answer, state, executions) in [
        (json!({"audience_match": false}), Idle, 1),
        (
            json!({"audience_match": false, "miss_behavior": "skip"}),
            Idle,
            0,
        ),
        (
            json!({"audience_match": false, "miss_behavior": "cancel"}),
            Finished,
            1,
        ),
    ] {
        let given = answer.clone();
        let device = answered(deferred(json!({})), move || {
            json_response(200, given.clone())
        })
        .await;
        assert_eq!(device.state("m").await, Some(state), "{answer}");
        assert_eq!(device.executions("m").await, executions, "{answer}");
        assert!(device.screen.shown().is_empty());
    }
}

#[tokio::test]
async fn a_deferred_timeout_counts_as_a_miss_unless_told_to_retry() {
    let device = answered(deferred(json!({})), || Err(Error::Timeout)).await;
    assert_eq!(device.state("m").await, Some(Idle));
    let device = answered(deferred(json!({"retry_on_timeout": true})), || {
        Err(Error::Timeout)
    })
    .await;
    assert_eq!(device.state("m").await, Some(Triggered));
}

#[tokio::test]
async fn unusable_deferred_answers_are_fetched_again_ever_more_slowly() {
    let device = answered(deferred(json!({})), || {
        json_response(200, json!({"audience_match": true}))
    })
    .await;
    let fetches = || device.harness.transport.requests_to("/api/deferred").len();
    assert_eq!(fetches(), 1);
    for (wait, expected) in [(14, 1), (1, 2), (29, 2), (1, 3), (59, 3), (1, 4)] {
        device.pass(wait).await;
        assert_eq!(fetches(), expected);
    }
    device.harness.transport.set_handler(|_| {
        json_response(
            200,
            json!({"audience_match": true, "message": {"display_type": "modal"}}),
        )
    });
    device.pass(120).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_replaced_deferred_message_waits_for_the_new_listing() {
    let device = answered(deferred(json!({})), || json_response(409, json!({}))).await;
    assert_eq!(device.state("m").await, Some(Triggered));
    assert_eq!(device.server.outdated.lock().len(), 1);
    let messages = json!({"in_app_messages": [modal("m", json!({}))]});
    device.server.publish("v2", messages, json!([]), json!({}));
    settle().await;
    assert_eq!(device.screen.last().message.name, "message m");
}

#[tokio::test]
async fn audience_misses() {
    for (behaviour, state, executions) in [
        (json!(null), Idle, 1),
        (json!("penalize"), Idle, 1),
        (json!("skip"), Idle, 0),
        (json!("cancel"), Finished, 1),
    ] {
        let mut audience = nobody();
        audience["miss_behavior"] = behaviour.clone();
        let device = Device::with(json!([modal("m", json!({"audience": audience}))])).await;
        device.custom_event("go").await;
        assert_eq!(device.state("m").await, Some(state), "{behaviour}");
        assert_eq!(device.executions("m").await, executions, "{behaviour}");
        assert!(device.screen.shown().is_empty());
    }
}

#[tokio::test]
async fn a_stale_listing_shows_nothing() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device.server.is_stale.store(true, Ordering::Relaxed);
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Triggered));
    assert_eq!(device.server.outdated.lock().len(), 1);
    device.server.is_stale.store(false, Ordering::Relaxed);
    device.pass(15).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn a_listing_that_changes_while_a_message_waits_replaces_it() {
    let listing = |name: &str| {
        json!({"in_app_messages": [modal("m", json!({
            "message": {"name": name, "display_type": "banner", "display": {}}}))]})
    };
    let device = Device::with(json!([])).await;
    device
        .server
        .publish("v1", listing("old"), json!([]), json!({}));
    device.automation.pause();
    settle().await;
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Prepared));
    device
        .server
        .publish("v2", listing("new"), json!([]), json!({}));
    device.automation.resume();
    settle().await;
    assert_eq!(device.screen.last().message.name, "new");

    device.screen.finish().await;
    device.custom_event("go").await;
    device
        .server
        .publish("v3", json!({"in_app_messages": []}), json!([]), json!({}));
    settle().await;
    assert_eq!(
        device.state("m").await,
        Some(Executing),
        "it stays on screen"
    );
    device.screen.finish().await;
    assert_eq!(device.state("m").await, Some(Finished));
    device
        .server
        .publish("v4", listing("back"), json!([]), json!({}));
    settle().await;
    assert_eq!(device.state("m").await, Some(Idle));
    assert_eq!(device.executions("m").await, 2);
}

#[tokio::test]
async fn frequency_limits_hold_across_schedules_and_restarts() {
    let limited = json!({"frequency_constraint_ids": ["daily"]});
    let device = Device::with(json!([])).await;
    let messages = json!({
        "in_app_messages": [modal("a", limited.clone()), modal("b", limited)],
        "frequency_constraints": [
            {"id": "broken"},
            {"id": "daily", "boundary": 1, "range": 1, "period": "days"},
        ],
    });
    device.server.publish("v1", messages, json!([]), json!({}));
    settle().await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["a"]);
    device.screen.finish().await;
    device.pass(30).await;
    assert_eq!(device.screen.shown(), ["a"]);
    assert_eq!(device.state("b").await, Some(Idle));
    assert_eq!(device.executions("b").await, 0);

    let device = device.restart(Duration::from_secs(60)).await;
    device.custom_event("go").await;
    assert!(device.screen.shown().is_empty());
    device.pass(24 * 60 * 60).await;
    device.custom_event("go").await;
    assert_eq!(device.screen.shown(), ["a"]);
}

#[tokio::test]
async fn an_undefined_frequency_limit_means_a_stale_listing() {
    let schedule = modal("m", json!({"frequency_constraint_ids": ["unknown"]}));
    let device = Device::with(json!([schedule])).await;
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Triggered));
    assert_eq!(device.server.outdated.lock().len(), 1);
}

#[tokio::test]
async fn content_that_cannot_be_loaded_is_tried_again() {
    let device = Device::with(json!([modal("m", json!({}))])).await;
    device
        .screen
        .is_out_of_images
        .store(true, Ordering::Relaxed);
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Triggered));
    device
        .screen
        .is_out_of_images
        .store(false, Ordering::Relaxed);
    device.pass(15).await;
    assert_eq!(device.screen.shown(), ["m"]);
}

#[tokio::test]
async fn an_additional_check_can_veto() {
    let device = Device::configured(test_config(), MemoryStorage::default());
    let messages = json!({"in_app_messages": [
        modal("m", json!({})),
        modal("free", json!({"priority": 1,
            "additional_audience_check_overrides": {"bypass": true}})),
    ]});
    let check = json!({"additional_audience_check": {
        "enabled": true, "bypass": false, "url": "https://aswpapius.com/api/check"}});
    device.server.publish("v1", messages, json!([]), check);
    device.harness.transport.set_handler(|request| {
        assert!(request.url.as_str().contains("/api/check"));
        json_response(200, json!({"allowed": false}))
    });
    device.start().await;
    device.custom_event("go").await;
    assert_eq!(device.state("m").await, Some(Finished));
    assert_eq!(device.screen.shown(), ["free"]);
}

fn experiment(id: &str, audience: Value, extra: Value) -> Value {
    let mut definition = json!({
        "experiment_type": "holdout", "type": "static",
        "reporting_metadata": {"experiment_id": id},
        "audience_selector": audience,
    });
    merge(&mut definition, extra);
    json!({"experiment_id": id, "created": "2025-12-01T00:00:00Z",
        "experiment_definition": definition})
}

async fn with_experiments(schedule: Value, experiments: Value) -> Device {
    let device = Device::new(MemoryStorage::default());
    let messages = json!({"in_app_messages": [schedule]});
    device
        .server
        .publish("v1", messages, experiments, json!({}));
    device.start().await;
    device.custom_event("go").await;
    device
}

#[tokio::test]
async fn a_holdout_counts_and_reports_instead_of_showing() {
    let schedule = modal(
        "m",
        json!({"reporting_context": {"r": 1}, "campaigns": {"c": 2}}),
    );
    let experiments = json!([
        experiment(
            "unknown kind",
            json!({}),
            json!({"experiment_type": "lottery"})
        ),
        experiment("other", nobody(), json!({})),
        experiment("mine", json!({"tags": {"tag": "vip"}}), json!({})),
        experiment("never reached", json!({}), json!({})),
    ]);
    let device = with_experiments(schedule, experiments).await;
    assert!(device.screen.shown().is_empty());
    assert_eq!(device.executions("m").await, 1);
    assert_eq!(device.state("m").await, Some(Idle));
    let resolution = json!({
        "id": {"message_id": "m", "campaigns": {"c": 2}},
        "source": "urban-airship",
        "context": {
            "reporting_context": {"r": 1},
            "experiments": [{"experiment_id": "other"}, {"experiment_id": "mine"}],
        },
        "resolution": {"type": "control", "display_time": "0.000"},
    });
    assert_eq!(
        device.reports.take(),
        [("in_app_resolution".into(), resolution)]
    );
}

#[tokio::test]
async fn experiments_leave_some_messages_alone() {
    let everyone = || json!({"tags": {"tag": "vip"}});
    let campaign = json!({"scope": ["categories"],
        "value": {"array_contains": {"value": {"equals": "news"}}}});
    let categories = json!({"campaigns": {"categories": ["news"]}});
    for (schedule, limits) in [
        (json!({"bypass_holdout_groups": true}), json!({})),
        (
            json!({"message_type": "receipt"}),
            json!({"message_exclusions": [{"message_type": {"value": {"equals": "receipt"}}}]}),
        ),
        // A message without a type is a transactional one.
        (
            json!({}),
            json!({"message_exclusions": [{"message_type": {"value": {"equals": "transactional"}}}]}),
        ),
        (
            categories,
            json!({"message_exclusions": [{"campaigns": campaign}]}),
        ),
        (
            json!({}),
            json!({"time_criteria": {"end_timestamp": 1_767_225_600_000_i64}}),
        ),
    ] {
        let experiments = json!([experiment("e", everyone(), limits.clone())]);
        let device = with_experiments(modal("m", schedule), experiments).await;
        assert_eq!(device.screen.shown(), ["m"], "{limits}");
    }
}

#[tokio::test]
async fn variants_are_split_by_hash() {
    let variant = |mine: i64, held: i64| {
        json!({"variant_audience": {
            "id": "v",
            "audience_hash": {"hash_prefix": "p:", "num_hash_buckets": 1,
                "hash_identifier": "contact", "hash_algorithm": "farm_hash"},
            "audience_subset": {"min_hash_bucket": mine, "max_hash_bucket": mine},
            "holdout_subset": {"min_hash_bucket": held, "max_hash_bucket": held},
            "reporting_context": {"variant": "v"},
        }})
    };
    for (split, expected) in [
        (variant(0, 1), None),
        (variant(1, 0), Some("variant_control")),
        (variant(1, 1), Some("variant_miss")),
    ] {
        let device = with_experiments(modal("m", split), json!([])).await;
        let Some(expected) = expected else {
            assert_eq!(device.screen.shown(), ["m"]);
            continue;
        };
        assert!(device.screen.shown().is_empty());
        assert_eq!(device.executions("m").await, 1);
        let (_, resolution) = device.reports.take().remove(0);
        assert_eq!(resolution["resolution"]["type"], expected);
        assert_eq!(
            resolution["context"]["experiments"],
            json!([{"variant": "v"}])
        );
    }
}
