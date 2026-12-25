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

/// A pager whose pages branch cannot say how many pages a visitor will see. Web SDK 2.25.2
/// reports -1 pages for it.
#[tokio::test]
async fn a_branching_pager_reports_minus_one_pages() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let viewed = event(
        "in_app_page_view",
        &channel,
        json!({
            "id": { "message_id": "m-1" },
            "context": {
                "reporting_context": { "content_types": ["scene"] },
                "pager": {
                    "identifier": "feedback_pages", "completed": false, "count": 1,
                    "page_identifier": "feedback", "page_index": 0, "page_history": []
                }
            },
            "pager_identifier": "feedback_pages", "page_identifier": "feedback", "page_index": 0,
            "page_count": -1, "viewed_count": 1, "completed": false, "page_history": []
        }),
    );
    let completed = event(
        "in_app_pager_completed",
        &channel,
        json!({
            "id": { "message_id": "m-1" },
            "context": {},
            "pager_identifier": "feedback_pages", "page_identifier": "feedback", "page_index": 0,
            "page_count": -1
        }),
    );

    let (status, body) = client.report(&channel, json!([viewed, completed])).await;

    assert_eq!(status, 200, "{body}");
    client.assert_no_violations();
}

#[tokio::test]
async fn a_page_count_below_minus_one_is_refused() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let viewed = event(
        "in_app_page_view",
        &channel,
        json!({
            "id": { "message_id": "m-1" },
            "context": {},
            "pager_identifier": "feedback_pages", "page_identifier": "feedback", "page_index": 0,
            "page_count": -2, "viewed_count": 1, "completed": false, "page_history": []
        }),
    );

    assert_eq!(client.report(&channel, json!([viewed])).await.0, 400);

    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.reason)
        .collect();
    assert_eq!(
        reasons,
        ["[0].data.page_count: expected a count of pages, or -1 for a pager that branches, got -2"]
    );
}

/// What a form shows of itself when it comes on screen.
fn form_display(channel: &str, response_type: Option<serde_json::Value>) -> serde_json::Value {
    let mut form = json!({ "identifier": "signup", "type": "form", "submitted": false });
    let mut data = json!({
        "id": { "message_id": "m-1" },
        "form_identifier": "signup", "form_type": "form"
    });
    if let Some(response_type) = response_type {
        form["response_type"] = response_type.clone();
        data["form_response_type"] = response_type;
    }
    data["context"] = json!({ "form": form });
    event("in_app_form_display", channel, data)
}

/// Web SDK 2.25.2 passes the response type of the layout on as it stands. The layout of a
/// scene may say anything there.
#[tokio::test]
async fn a_form_reports_the_response_type_its_layout_gives() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let shown = form_display(&channel, Some(json!("feedback")));

    let (status, body) = client.report(&channel, json!([shown])).await;

    assert_eq!(status, 200, "{body}");
    client.assert_no_violations();
}

/// Web SDK 2.25.2 leaves both members out for a form whose layout names no response type.
#[tokio::test]
async fn a_form_without_a_response_type_reports_none() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let shown = form_display(&channel, None);

    let (status, body) = client.report(&channel, json!([shown])).await;

    assert_eq!(status, 200, "{body}");
    client.assert_no_violations();
}

#[tokio::test]
async fn a_response_type_that_is_not_a_name_is_refused() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let shown = form_display(&channel, Some(json!(7)));

    assert_eq!(client.report(&channel, json!([shown])).await.0, 400);

    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            "[0].data.form_response_type: expected a string, got 7",
            "[0].data.context.form.response_type: expected a string, got 7"
        ]
    );
}

/// The result of a form says `user_feedback` whatever its layout says. Measured with a layout
/// that says `feedback` and with one that says nothing.
#[tokio::test]
async fn a_submitted_form_says_user_feedback_whatever_its_layout_says() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let result = |context_type: &str, result_type: &str| {
        event(
            "in_app_form_result",
            &channel,
            json!({
                "id": { "message_id": "m-1" },
                "context": { "form": {
                    "identifier": "signup", "type": "form", "submitted": true,
                    "response_type": context_type
                } },
                "forms": { "signup": {
                    "type": "form", "response_type": result_type,
                    "children": { "email": { "type": "email_input", "value": "someone@example.com" } }
                } }
            }),
        )
    };

    let (status, body) = client
        .report(&channel, json!([result("feedback", "user_feedback")]))
        .await;
    assert_eq!(status, 200, "{body}");
    client.assert_no_violations();

    let refused = client
        .report(&channel, json!([result("feedback", "feedback")]))
        .await;
    assert_eq!(refused.0, 400);
    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.reason)
        .collect();
    assert_eq!(
        reasons,
        ["[0].data.forms[\"signup\"].response_type: expected \"user_feedback\", got \"feedback\""]
    );
}
