use crate::client::{TestClient, registration};
use airship_mock_server::MockServer;
use reqwest::Method;
use serde_json::json;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

fn port_of(server: &MockServer) -> u16 {
    server.url().rsplit(':').next().unwrap().parse().unwrap()
}

#[tokio::test]
async fn the_server_stops_when_its_last_handle_is_dropped() {
    let server = MockServer::start().await.unwrap();
    let (port, other_handle) = (port_of(&server), server.clone());

    drop(server);
    assert!(TcpListener::bind(("127.0.0.1", port)).is_err());
    drop(other_handle);
    TcpListener::bind(("127.0.0.1", port)).unwrap();
}

#[test]
fn it_works_without_a_tokio_runtime() {
    futures::executor::block_on(async {
        let server = MockServer::start().await.unwrap();
        let refused = server.send_push("nobody", json!({})).await;
        assert_eq!(
            refused.unwrap_err().to_string(),
            "unknown channel \"nobody\""
        );
    });
}

#[tokio::test]
async fn ids_from_an_earlier_run_are_adopted_only_on_request() {
    let update = async |client: &TestClient| {
        client
            .put("/api/web-channels/old-channel", registration(json!({})))
            .await
            .0
    };

    let strict = TestClient::start().await;
    assert_eq!(update(&strict).await, 404);
    assert_eq!(strict.server.violations().len(), 1);
    strict.server.add_channel("old-channel");
    assert_eq!(update(&strict).await, 200);

    let lenient = MockServer::builder().adopt_unknown_ids(true);
    let lenient = TestClient::with(lenient.start().await.unwrap());
    assert_eq!(update(&lenient).await, 200);
    assert!(lenient.server.channel("old-channel").is_some());
    lenient.assert_no_violations();
}

#[tokio::test]
async fn an_observer_sees_every_request_and_the_state_can_be_downloaded() {
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = seen.clone();
    let server = MockServer::builder()
        .app_key("another-key")
        .on_request(move |_| {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .start()
        .await
        .unwrap();
    let client = TestClient::with(server);

    let id = client.register().await;
    let state = client
        .http
        .get(format!("{}/_mock/state", client.server.url()));
    let (_, state) = crate::client::answer(state).await;

    assert_eq!(state["channels"][&id]["id"], id.as_str());
    assert_eq!(seen.load(Ordering::Relaxed), 1);
    let logged = &client.server.requests()[0];
    assert_eq!(logged.header("X-UA-Appkey"), Some("another-key"));
    assert_eq!(logged.method, Method::POST.as_str());
    assert_eq!(logged.body, registration(json!({})));
}
