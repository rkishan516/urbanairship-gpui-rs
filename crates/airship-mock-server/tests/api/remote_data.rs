use crate::client::{AT, Answer, TestClient, answer};
use reqwest::Method;
use reqwest::header::LAST_MODIFIED;
use serde_json::{Value, json};

fn path(client: &TestClient) -> String {
    format!(
        "/api/remote-data/app/{}/web/?sdk_version=2.25.2&random_value=7&language=en&country=GB",
        client.server.app_key()
    )
}

#[tokio::test]
async fn unchanged_data_is_answered_with_304_until_it_changes() {
    let client = TestClient::start().await;
    let path = path(&client);
    let fetch = async |since: Option<&str>| {
        let mut request = client.request(Method::GET, &path);
        if let Some(since) = since {
            request = request.header("If-Modified-Since", since);
        }
        let response = request.send().await.unwrap();
        let modified = response.headers()[LAST_MODIFIED]
            .to_str()
            .unwrap()
            .to_owned();
        let status = response.status().as_u16();
        let body = response.text().await.unwrap();
        (
            status,
            modified,
            serde_json::from_str(&body).unwrap_or(Value::Null),
        )
    };

    let (status, first, body) = fetch(None).await;
    assert_eq!(status, 200);
    let kinds: Vec<_> = body["payloads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|payload| payload["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "app_config",
            "feature_flags",
            "preference_forms",
            "in_app_messages"
        ]
    );

    let (status, same, body) = fetch(Some(&first)).await;
    assert_eq!((status, &same, body), (304, &first, Value::Null));

    client
        .server
        .set_remote_data_payload("feature_flags", json!({ "feature_flags": [] }));
    let (status, second, body) = fetch(Some(&first)).await;
    assert_eq!(status, 200);
    assert_ne!(second, first);
    assert_eq!(body["payloads"][1]["data"], json!({ "feature_flags": [] }));

    // Two changes within one second must both be noticed.
    let replacement = vec![json!({ "type": "experiments", "timestamp": AT, "data": {} })];
    client.server.set_remote_data(replacement.clone());
    let (status, _, body) = fetch(Some(&second)).await;
    assert_eq!((status, &body["payloads"]), (200, &json!(replacement)));
    client.assert_no_violations();
}

#[tokio::test]
async fn the_default_data_points_at_this_server() {
    let client = TestClient::start().await;

    let (_, body) = client.get(&path(&client)).await;

    let text = body.to_string();
    assert!(!text.contains("{{base_url}}"));
    let image = format!("{}/images/harbor.png", client.server.url());
    assert!(text.contains(&image));
    let picture = client.http.get(image).send().await.unwrap();
    assert_eq!(picture.headers()["content-type"], "image/png");
    assert!(picture.bytes().await.unwrap().starts_with(b"\x89PNG"));
    client.assert_no_violations();
}

async fn evaluate(client: &TestClient, url: &str, body: Value) -> Answer {
    let path = url.strip_prefix(client.server.url()).unwrap();
    client.post(path, body).await
}

#[tokio::test]
async fn deferred_urls_answer_what_the_test_set() {
    let client = TestClient::start().await;
    let flag = json!({ "is_eligible": false, "reporting_metadata": { "id": "f" } });
    let miss = json!({ "audience_match": false });
    let flag_url = client.server.set_deferred_flag("beta", flag.clone());
    let automation_url = client
        .server
        .set_deferred_automation("welcome", miss.clone());
    let state = json!({ "notification_opt_in": false, "sdk_version": "2.25.2" });

    let flag_request = json!({
        "platform": "web", "channel_id": "channel-1", "state_overrides": state,
        "tag_overrides": { "add": { "crm": ["gold"] } },
        "attribute_overrides": [{ "action": "set", "key": "city", "value": "Lyon" }]
    });
    let automation_request = json!({
        "platform": "web", "channel_id": "channel-1", "state_overrides": state,
        "trigger": { "type": "screen", "goal": 1, "event": "home" }
    });
    assert_eq!(
        evaluate(&client, &flag_url, flag_request.clone()).await,
        (200, flag)
    );
    assert_eq!(
        evaluate(&client, &automation_url, automation_request).await,
        (200, miss)
    );
    client.assert_no_violations();

    let unset = format!("{}/deferred/flags/unset", client.server.url());
    assert_eq!(evaluate(&client, &unset, flag_request).await.0, 404);
    assert_eq!(client.server.violations().len(), 1);
}

#[tokio::test]
async fn the_audience_check_can_say_no() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let contact = client
        .identify(&channel, json!({ "type": "resolve" }))
        .await;
    let check = async || {
        let request = client
            .request(Method::POST, "/audience-check")
            .header("X-UA-Contact-ID", &contact.contact_id)
            .header("X-UA-Device-Family", "web")
            .json(&json!({
                "channel_id": channel, "contact_id": contact.contact_id,
                "url": "https://example.com/decide", "context": { "segment": "a" }
            }));
        answer(request).await
    };

    assert_eq!(check().await.1["allowed"], true);
    client
        .server
        .set_audience_check(json!({ "allowed": false, "cache_seconds": 5 }));
    assert_eq!(
        check().await,
        (200, json!({ "allowed": false, "cache_seconds": 5 }))
    );
    client.assert_no_violations();
}
