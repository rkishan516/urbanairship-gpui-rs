//! Analytics, web events and metered usage.

use crate::client::{AT, EVENT_ID, TestClient, answer, event};
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn analytics_events_are_kept_in_order_and_by_type() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let screen = json!({
        "screen": "home", "entered_time": "1767323000.000",
        "exited_time": "1767323045.123", "duration": "45.123"
    });
    let purchase =
        json!({ "event_name": "purchase", "event_value": 12.5, "properties": { "items": [1, 2] } });
    let batch = json!([
        event("screen_tracking", &channel, screen),
        event("enhanced_custom_event", &channel, purchase)
    ]);

    assert_eq!(client.report(&channel, batch.clone()).await.0, 200);

    assert_eq!(json!(client.server.events()), batch);
    let custom = client.server.events_of_type("enhanced_custom_event");
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0]["data"]["event_value"], 12.5);
    client.assert_no_violations();
}

#[tokio::test]
async fn an_in_app_event_carries_its_message_and_context() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let resolved = event(
        "in_app_resolution",
        &channel,
        json!({
            "id": { "message_id": "m-1" },
            "context": { "reporting_context": { "content_types": ["scene"] } },
            "resolution": { "type": "user_dismissed", "display_time": "2.500" }
        }),
    );

    let (status, body) = client.report(&channel, json!([resolved])).await;

    assert_eq!(status, 200, "{body}");
    client.assert_no_violations();
}

#[tokio::test]
async fn one_bad_event_refuses_the_batch_and_names_the_place() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let good = event(
        "enhanced_custom_event",
        &channel,
        json!({ "event_name": "ok" }),
    );
    let bad = event(
        "enhanced_custom_event",
        &channel,
        json!({ "event_name": 7, "colour": "red" }),
    );

    let (status, body) = client.report(&channel, json!([good, bad])).await;

    assert_eq!(status, 400);
    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            "[1].data.event_name: expected a string, got 7",
            "[1].data: unknown member \"colour\""
        ]
    );
    assert!(body.to_string().contains("colour"));
    assert!(client.server.events().is_empty());
}

#[tokio::test]
async fn web_events_and_metered_usage_are_kept_apart() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let click = json!([{
        "event_type": "click", "event_id": EVENT_ID, "occurred": AT, "send_id": "send-1",
        "channel": {
            "channel_id": channel, "device_type": "web", "timezone": "Europe/Berlin",
            "locale_country": "DE", "locale_language": "de", "web": { "web_sdk_version": "2.25.2" }
        }
    }]);
    let usage = json!([{
        "event_id": EVENT_ID, "usage_type": "web_impression", "product": "in_app_message",
        "occurred": AT, "entity_id": "m-1"
    }]);

    assert_eq!(client.post("/api/web-events", click.clone()).await.0, 200);
    let request = client
        .request(Method::POST, "/api/metered-usage")
        .header("X-UA-Channel-ID", &channel)
        .header("X-UA-Device-Family", "web")
        .json(&json!({ "usage": usage }));
    assert_eq!(answer(request).await.0, 200);

    assert_eq!(json!(client.server.web_events()), click);
    assert_eq!(json!(client.server.metered_usage()), usage);
    assert!(client.server.events().is_empty());
    client.assert_no_violations();
}
