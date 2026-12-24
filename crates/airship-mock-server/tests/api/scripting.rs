use crate::client::{TestClient, registration};
use serde_json::json;
use std::time::{Duration, Instant};

#[tokio::test]
async fn a_scripted_failure_does_no_work_and_is_not_the_clients_fault() {
    let client = TestClient::start().await;
    client.server.fail_next("/api/web-channels", 2, 503);
    let register = async || {
        client
            .post("/api/web-channels", registration(json!({})))
            .await
            .0
    };

    assert_eq!([register().await, register().await], [503, 503]);
    assert!(client.server.channels().is_empty());
    assert_eq!(register().await, 201);
    assert_eq!(client.server.channels().len(), 1);
    client.assert_no_violations();
    let statuses: Vec<u16> = client
        .server
        .requests()
        .iter()
        .map(|request| request.status)
        .collect();
    assert_eq!(statuses, [503, 503, 201]);
}

#[tokio::test]
async fn an_invalid_request_is_caught_and_leaves_the_script_for_the_next_one() {
    let client = TestClient::start().await;
    client.server.fail_next("/api/web-channels", 1, 500);

    assert_eq!(client.post("/api/web-channels", json!({})).await.0, 400);
    assert_eq!(client.server.violations().len(), 1);
    let retried = client
        .post("/api/web-channels", registration(json!({})))
        .await;
    assert_eq!(retried.0, 500);
}

#[tokio::test]
async fn a_scripted_body_replaces_the_answer_for_a_whole_family_of_paths() {
    let client = TestClient::start().await;
    let odd = json!({ "ok": true, "list_ids": "surprise" });
    client
        .server
        .respond_next("/api/subscription_lists/channels/*", 1, 200, odd.clone());

    assert_eq!(
        client.get("/api/subscription_lists/channels/any").await,
        (200, odd)
    );
    client
        .server
        .respond_next("/api/web-channels", 1, 500, json!({}));
    client.server.clear_scripts();
    client.register().await;
}

#[tokio::test]
async fn a_delayed_request_takes_effect_before_its_answer_arrives() {
    let client = TestClient::start().await;
    let delay = Duration::from_millis(40);
    client.server.delay_next("/api/web-channels", 1, delay);

    let started = Instant::now();
    let logged = async {
        let requests = client
            .server
            .wait_for_requests("/api/web-channels", 1)
            .await;
        (
            requests.len(),
            client.server.channels().len(),
            started.elapsed(),
        )
    };
    let (_, (requests, channels, noticed)) = tokio::join!(client.register(), logged);

    assert_eq!((requests, channels), (1, 1));
    assert!(noticed < started.elapsed());
    assert!(started.elapsed() >= delay);
}
