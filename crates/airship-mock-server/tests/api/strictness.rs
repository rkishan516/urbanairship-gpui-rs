//! Every way of being wrong gets its own status and reason.

use crate::client::{ACCEPT, AT, TestClient, answer, event, registration};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};

/// Sends the request and checks that it was refused with `status` for exactly `reason`.
async fn refused(client: &TestClient, request: RequestBuilder, status: u16, reason: &str) {
    let (got, body) = answer(request).await;
    let violations = client.server.violations();
    let reasons: Vec<&str> = violations.iter().map(|v| v.reason.as_str()).collect();
    assert_eq!((got, reasons), (status, vec![reason]), "{body}");
    assert_eq!(violations[0].status, status);
    assert!(client.server.channels().is_empty(), "{reason}");
    client.server.clear_violations();
}

#[tokio::test]
async fn unknown_places_and_methods() {
    let client = TestClient::start().await;
    let post = |path: &str| client.request(Method::POST, path).json(&json!({}));

    refused(&client, post("/api/nothing"), 404, "unknown endpoint").await;
    let reason = "unknown endpoint, did you mean /warp9/";
    refused(&client, post("/warp9"), 404, reason).await;
    let reason = "wrong method GET, this endpoint takes POST";
    let get = client.request(Method::GET, "/api/web-channels");
    refused(&client, get, 405, reason).await;
}

#[tokio::test]
async fn credentials() {
    let client = TestClient::start().await;
    let register = || {
        client
            .bare(Method::POST, "/api/web-channels")
            .header("Accept", ACCEPT)
            .json(&registration(json!({})))
    };
    let (key, token) = (client.server.app_key(), client.server.token());

    let reason = "missing \"Authorization: Bearer\" header";
    refused(&client, register(), 401, reason).await;
    let wrong = register().bearer_auth("nope").header("X-UA-Appkey", key);
    refused(&client, wrong, 401, "the bearer token is not the app token").await;
    let reason = "bearer auth needs an X-UA-Appkey header";
    refused(&client, register().bearer_auth(token), 401, reason).await;
    let wrong = register().basic_auth(key, Some("nope"));
    refused(&client, wrong, 401, "wrong app key or secret").await;
    let wrong = register().bearer_auth(token).header("X-UA-Appkey", "other");
    let reason = "header x-ua-appkey: \"other\" is not this app's key";
    refused(&client, wrong, 400, reason).await;

    let basic = register().basic_auth(key, Some(client.server.secret()));
    assert_eq!(answer(basic).await.0, 201);
    client.assert_no_violations();
}

#[tokio::test]
async fn headers_and_content_type() {
    let client = TestClient::start().await;
    let register = || {
        client
            .bare(Method::POST, "/api/web-channels")
            .bearer_auth(client.server.token())
            .header("X-UA-Appkey", client.server.app_key())
    };
    let body = registration(json!({}));

    let reason = "expected \"Accept: application/vnd.urbanairship+json; version=3\", got \"*/*\"";
    refused(&client, register().json(&body), 406, reason).await;
    let text = register().header("Accept", ACCEPT).body(body.to_string());
    let reason = "expected Content-Type application/json, got \"\"";
    refused(&client, text, 415, reason).await;
    let extra = register()
        .header("Accept", ACCEPT)
        .header("X-UA-Mood", "sunny")
        .json(&body);
    let reason = "header x-ua-mood: \"sunny\" is not a header this API knows";
    refused(&client, extra, 400, reason).await;
    let twice = register()
        .header("Accept", ACCEPT)
        .header("Accept", "text/html")
        .json(&body);
    refused(&client, twice, 400, "header accept is sent twice").await;
    let broken = register()
        .header("Accept", ACCEPT)
        .header("Content-Type", "application/json")
        .body("{");
    let (status, _) = answer(broken).await;
    assert_eq!(status, 400);
    assert!(
        client.server.violations()[0]
            .reason
            .starts_with("body is not JSON")
    );
    client.server.clear_violations();

    let identify = client
        .request(Method::POST, "/api/contacts/identify/v2_web")
        .json(&json!({}));
    refused(&client, identify, 400, "missing header x-ua-channel-id").await;
}

#[tokio::test]
async fn remote_data_queries() {
    let client = TestClient::start().await;
    let fetch = |key: &str, query: &str| {
        let path = format!("/api/remote-data/app/{key}/web/?{query}");
        client.request(Method::GET, &path)
    };
    let key = client.server.app_key();

    let wrong_app = fetch("other", "sdk_version=2.25.2&random_value=7");
    let reason = "unknown app key \"other\" in the path";
    refused(&client, wrong_app, 404, reason).await;
    let reason = "missing query parameter \"sdk_version\"";
    refused(&client, fetch(key, "random_value=7"), 400, reason).await;
    let half = fetch(key, "sdk_version=2.25.2&random_value=7&language=de");
    let reason = "\"language\" and \"country\" are only sent together";
    refused(&client, half, 400, reason).await;
    let dated = fetch(key, "sdk_version=2.25.2&random_value=7").header("If-Modified-Since", AT);
    let reason = format!("if-modified-since: \"{AT}\" is not an HTTP date");
    refused(&client, dated, 400, &reason).await;
}

#[tokio::test]
async fn registration_members() {
    let client = TestClient::start().await;
    let cases = [
        (
            registration(json!({ "nickname": "x" })),
            "channel: unknown member \"nickname\"",
        ),
        (
            registration(json!({ "opt_in": "yes" })),
            "channel.opt_in: expected a boolean, got \"yes\"",
        ),
        (
            registration(json!({ "opt_in": true })),
            "channel: \"opt_in\" is true but there is no push_address to reach",
        ),
        (
            registration(json!({ "channel_id": "mine" })),
            "channel: \"channel_id\" is assigned by the server on create",
        ),
        (
            registration(json!({ "device_type": "ios" })),
            "channel.device_type: expected \"web\", got \"ios\"",
        ),
        (json!([]), "body: expected an object, got an array of 0"),
    ];
    for (body, reason) in cases {
        let request = client
            .request(Method::POST, "/api/web-channels")
            .json(&body);
        refused(&client, request, 400, reason).await;
    }
}

#[tokio::test]
async fn limits() {
    let client = TestClient::start().await;
    client.server.add_channel("channel-1");
    let too_many: Vec<Value> = (0..101)
        .map(|n| {
            let mut event = event(
                "enhanced_custom_event",
                "channel-1",
                json!({ "event_name": "e" }),
            );
            event["event_id"] = format!("00000000-0000-4000-8000-{n:012}").into();
            event
        })
        .collect();
    let long_name = event(
        "enhanced_custom_event",
        "channel-1",
        json!({ "event_name": "x".repeat(256) }),
    );

    assert_eq!(client.report("channel-1", json!(too_many)).await.0, 400);
    assert_eq!(
        client.report("channel-1", json!(too_many[..100])).await.0,
        200
    );
    assert_eq!(client.report("channel-1", json!([long_name])).await.0, 400);
    assert_eq!(client.report("channel-1", json!([])).await.0, 400);

    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.to_string())
        .collect();
    assert_eq!(reasons.len(), 3, "{reasons:?}");
    assert!(reasons[0].contains("100"), "{}", reasons[0]);
    assert!(reasons[1].contains("255"), "{}", reasons[1]);
}
