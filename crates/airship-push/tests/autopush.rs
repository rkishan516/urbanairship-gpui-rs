#![allow(clippy::unwrap_used)]

mod support;

use std::{sync::Arc, time::Duration};

use airship_core::{
    CoreContext, Error, EventStream, MemoryStorage, Storage,
    testing::{harness, harness_with, test_config},
};
use airship_push::{AutopushTransport, ConnectionState, PushSubscription, PushTransport, RawPush};
use serde_json::json;
use support::{
    clock::StepClock,
    next,
    server::{FakeAutopush, Peer},
    soon,
};

const KEY: &str = "vapid-key";
const PING_AFTER: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(30);

fn backoff(ceiling_secs: u64) -> std::ops::RangeInclusive<Duration> {
    Duration::from_millis(ceiling_secs * 500)..=Duration::from_secs(ceiling_secs)
}

struct Client {
    transport: AutopushTransport,
    clock: StepClock,
    storage: MemoryStorage,
}

impl Client {
    fn start(server: &FakeAutopush) -> Self {
        Self::restart(server, MemoryStorage::default())
    }

    fn restart(server: &FakeAutopush, storage: MemoryStorage) -> Self {
        let clock = StepClock::new();
        let core = CoreContext {
            clock: Arc::new(clock.clone()),
            ..harness_with(test_config(), storage.clone()).context
        };
        Self {
            transport: AutopushTransport::new(&core, server.url.clone()).unwrap(),
            clock,
            storage,
        }
    }

    fn subscribe(
        &self,
        key: &'static str,
    ) -> tokio::task::JoinHandle<Result<PushSubscription, Error>> {
        let transport = self.transport.clone();
        tokio::spawn(async move { transport.subscribe(key).await })
    }

    /// Takes the next message and acknowledges it.
    async fn accept(&self, messages: &mut EventStream<RawPush>) -> RawPush {
        let message = next(messages).await;
        self.transport.acknowledge(&message.id);
        message
    }

    async fn reaches(&self, state: ConnectionState) {
        let mut connection = self.transport.connection();
        soon(connection.wait_for(|now| *now == state))
            .await
            .unwrap();
    }
}

/// A client with one registered channel.
async fn subscribed(server: &FakeAutopush) -> (Client, Peer, String, PushSubscription) {
    let client = Client::start(server);
    let pending = client.subscribe(KEY);
    let mut peer = server.greet(None, "uaid-1").await;
    let channel_id = peer.register(KEY, "https://push.test/1").await;
    let subscription = soon(pending).await.unwrap().unwrap();
    (client, peer, channel_id, subscription)
}

#[tokio::test]
async fn subscribing_registers_a_channel_and_delivers_its_messages() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, channel_id, subscription) = subscribed(&server).await;
    assert_eq!(subscription.endpoint, "https://push.test/1");
    assert_eq!(
        uuid::Uuid::parse_str(&channel_id).unwrap().to_string(),
        channel_id,
        "the server insists on a lowercase dashed uuid"
    );
    assert_eq!(
        *client.transport.connection().borrow(),
        ConnectionState::Connected
    );

    let mut messages = client.transport.messages();
    peer.notify(&channel_id, "v1", &subscription, b"hello")
        .await;
    peer.notify_aesgcm(&channel_id, "v2", &subscription, b"older")
        .await;
    peer.send(json!({"messageType": "notification", "channelID": channel_id, "version": "v3"}))
        .await;

    for (id, data) in [
        ("v1", Some(&b"hello"[..])),
        ("v2", Some(b"older")),
        ("v3", None),
    ] {
        let expected = RawPush {
            id: id.into(),
            data: data.map(<[u8]>::to_vec),
        };
        assert_eq!(client.accept(&mut messages).await, expected);
        peer.expect_ack(&channel_id, id, 100).await;
    }
}

#[tokio::test]
async fn only_accepted_messages_are_acknowledged_and_only_where_they_arrived() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, channel_id, subscription) = subscribed(&server).await;
    let mut messages = client.transport.messages();
    for version in ["v1", "v2"] {
        peer.notify(&channel_id, version, &subscription, b"hello")
            .await;
        assert_eq!(next(&mut messages).await.id, version);
    }
    client.transport.acknowledge("v2");
    peer.expect_ack(&channel_id, "v2", 100).await;

    peer.hang_up().await;
    client.clock.finish_sleep(backoff(1)).await;
    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    client.reaches(ConnectionState::Connected).await;
    client.transport.acknowledge("v1");
    peer.notify(
        "7d5bd7b9-0000-4000-8000-000000000000",
        "marker",
        &subscription,
        b"x",
    )
    .await;
    peer.expect_ack("7d5bd7b9-0000-4000-8000-000000000000", "marker", 102)
        .await;
    peer.notify(&channel_id, "v1", &subscription, b"hello")
        .await;
    assert_eq!(client.accept(&mut messages).await.id, "v1");
    peer.expect_ack(&channel_id, "v1", 100).await;
}

#[tokio::test]
async fn unreadable_messages_are_acknowledged_and_do_not_block_the_next_one() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, channel_id, subscription) = subscribed(&server).await;
    let mut messages = client.transport.messages();

    for (version, data, headers) in [
        ("garbage", json!("AAAA"), json!({"encoding": "aes128gcm"})),
        ("not-base64", json!("%%"), json!({"encoding": "aes128gcm"})),
        ("not-text", json!(5), json!({"encoding": "aes128gcm"})),
        ("no-headers", json!("AAAA"), json!(null)),
        ("no-salt", json!("AAAA"), json!({"encoding": "aesgcm"})),
        (
            "unknown-encoding",
            json!("AAAA"),
            json!({"encoding": "rot13"}),
        ),
    ] {
        peer.send(json!({
            "messageType": "notification", "channelID": channel_id,
            "version": version, "data": data, "headers": headers,
        }))
        .await;
        peer.expect_ack(&channel_id, version, 101).await;
    }

    let stranger = "7d5bd7b9-0000-4000-8000-000000000000";
    peer.notify(stranger, "elsewhere", &subscription, b"x")
        .await;
    peer.expect_ack(stranger, "elsewhere", 102).await;

    peer.send_text("not json").await;
    peer.send(json!({"messageType": "notification", "channelID": 7}))
        .await;
    peer.send(json!({"messageType": "broadcast", "broadcasts": {"a": "b"}}))
        .await;
    peer.send(json!({"messageType": "from_the_future"})).await;

    peer.notify(&channel_id, "good", &subscription, b"still here")
        .await;
    assert_eq!(client.accept(&mut messages).await.id, "good");
    peer.expect_ack(&channel_id, "good", 100).await;
}

#[tokio::test]
async fn reconnects_with_growing_pauses_and_the_same_identity() {
    let server = FakeAutopush::start().await;
    let (client, peer, channel_id, subscription) = subscribed(&server).await;
    let mut messages = client.transport.messages();

    peer.hang_up().await;
    client.clock.finish_sleep(backoff(1)).await;
    server.accept().await.hang_up().await;
    client.clock.finish_sleep(backoff(2)).await;
    server.accept().await.hang_up().await;
    client.clock.finish_sleep(backoff(4)).await;

    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.notify(&channel_id, "v1", &subscription, b"stored meanwhile")
        .await;
    assert_eq!(client.accept(&mut messages).await.id, "v1");
    peer.expect_ack(&channel_id, "v1", 100).await;
}

#[tokio::test]
async fn backoff_starts_over_after_a_stable_connection() {
    let server = FakeAutopush::start().await;
    let (client, peer, ..) = subscribed(&server).await;
    peer.hang_up().await;
    client.clock.finish_sleep(backoff(1)).await;
    server.accept().await.hang_up().await;
    client.clock.finish_sleep(backoff(2)).await;

    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    client.clock.finish_sleep(PING_AFTER..=PING_AFTER).await;
    assert_eq!(peer.receive().await, json!({}));
    peer.hang_up().await;
    client.clock.finish_sleep(backoff(1)).await;
    server.greet(Some("uaid-1"), "uaid-1").await;
}

#[tokio::test]
async fn registers_again_when_the_server_has_forgotten_the_client() {
    let server = FakeAutopush::start().await;
    let (client, peer, old_channel, subscription) = subscribed(&server).await;
    let mut published = client.transport.subscription();
    assert_eq!(published.borrow_and_update().as_ref(), Some(&subscription));

    peer.hang_up().await;
    client.clock.finish_sleep(backoff(1)).await;
    let mut peer = server.greet(Some("uaid-1"), "uaid-2").await;
    let channel_id = peer.register(KEY, "https://push.test/2").await;
    assert_eq!(channel_id, old_channel);

    soon(published.changed()).await.unwrap();
    let renewed = published.borrow().clone().unwrap();
    assert_eq!(renewed.endpoint, "https://push.test/2");
    let mut messages = client.transport.messages();
    peer.notify(&channel_id, "v1", &renewed, b"hi").await;
    assert_eq!(client.accept(&mut messages).await.id, "v1");
    peer.expect_ack(&channel_id, "v1", 100).await;
}

#[tokio::test]
async fn a_reset_interrupted_before_the_new_endpoint_is_finished_after_a_restart() {
    let server = FakeAutopush::start().await;
    let (client, peer, ..) = subscribed(&server).await;
    peer.hang_up().await;
    client.clock.finish_sleep(backoff(1)).await;
    let mut peer = server.greet(Some("uaid-1"), "uaid-2").await;
    peer.receive().await;
    let storage = client.storage.clone();
    drop(client);

    let client = Client::restart(&server, storage);
    let pending = client.subscribe(KEY);
    let mut peer = server.greet(Some("uaid-2"), "uaid-2").await;
    peer.register(KEY, "https://push.test/2").await;
    assert_eq!(
        soon(pending).await.unwrap().unwrap().endpoint,
        "https://push.test/2"
    );
}

#[tokio::test]
async fn a_restart_keeps_the_subscription_and_can_still_decrypt() {
    let server = FakeAutopush::start().await;
    let (client, _peer, channel_id, subscription) = subscribed(&server).await;
    let storage = client.storage.clone();
    drop(client);

    let client = Client::restart(&server, storage);
    assert_eq!(
        client.transport.subscription().borrow().as_ref(),
        Some(&subscription)
    );
    let mut messages = client.transport.messages();
    assert_eq!(
        soon(client.transport.subscribe(KEY)).await.unwrap(),
        subscription
    );
    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.notify(&channel_id, "v1", &subscription, b"hi").await;
    assert_eq!(client.accept(&mut messages).await.data.unwrap(), b"hi");
    peer.expect_ack(&channel_id, "v1", 100).await;
}

#[tokio::test]
async fn state_from_another_server_is_not_reused() {
    let first = FakeAutopush::start().await;
    let (client, ..) = subscribed(&first).await;
    let second = FakeAutopush::start().await;
    let client = Client::restart(&second, client.storage.clone());
    assert_eq!(*client.transport.subscription().borrow(), None);
    client.subscribe(KEY);
    second.greet(None, "other").await;
}

#[tokio::test]
async fn a_new_vapid_key_replaces_the_channel() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, old_channel, old) = subscribed(&server).await;
    let pending = client.subscribe("other-key");
    assert_eq!(
        peer.receive().await,
        json!({"messageType": "unregister", "channelID": old_channel, "code": 200})
    );
    let channel_id = peer.register("other-key", "https://push.test/2").await;
    let new = soon(pending).await.unwrap().unwrap();
    assert_ne!(channel_id, old_channel);
    assert_ne!(new.p256dh, old.p256dh);
    assert_ne!(new.auth, old.auth);

    peer.notify(&old_channel, "late", &old, b"x").await;
    peer.expect_ack(&old_channel, "late", 102).await;
}

#[tokio::test]
async fn unsubscribing_tells_the_server_forgets_the_key_and_disconnects() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, channel_id, _) = subscribed(&server).await;
    soon(client.transport.unsubscribe()).await.unwrap();
    assert_eq!(*client.transport.subscription().borrow(), None);
    let stored = client.storage.get("push.autopush").unwrap().unwrap();
    assert!(!stored.to_string().contains("private_key"), "{stored}");

    assert_eq!(
        peer.receive().await,
        json!({"messageType": "unregister", "channelID": channel_id, "code": 200})
    );
    peer.send(json!({"messageType": "unregister", "channelID": channel_id, "status": 200}))
        .await;
    assert_eq!(peer.try_receive().await, None);
    client.reaches(ConnectionState::Disconnected).await;
    soon(client.transport.unsubscribe()).await.unwrap();
}

#[tokio::test]
async fn unsubscribing_offline_reaches_the_server_at_the_next_connection() {
    let server = FakeAutopush::start().await;
    let (client, _peer, channel_id, _) = subscribed(&server).await;
    soon(client.transport.unsubscribe()).await.unwrap();
    let storage = client.storage.clone();
    drop(client);

    let client = Client::restart(&server, storage);
    client.subscribe(KEY);
    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    assert_eq!(
        peer.receive().await,
        json!({"messageType": "unregister", "channelID": channel_id, "code": 200})
    );
    peer.register(KEY, "https://push.test/2").await;
}

#[tokio::test]
async fn unsubscribing_after_a_disconnect_connects_once_more_to_tell_the_server() {
    let server = FakeAutopush::start().await;
    let (client, _peer, channel_id, _) = subscribed(&server).await;
    soon(client.transport.disconnect()).await;
    client.reaches(ConnectionState::Disconnected).await;
    soon(client.transport.unsubscribe()).await.unwrap();

    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.expect_unregister(&channel_id).await;
    assert_eq!(peer.try_receive().await, None);
    client.reaches(ConnectionState::Disconnected).await;
}

#[tokio::test]
async fn an_unsubscribe_cut_short_by_the_end_of_a_run_is_finished_by_the_next() {
    let server = FakeAutopush::start().await;
    let (client, _peer, channel_id, _) = subscribed(&server).await;
    // Dropped before the server could answer.
    soon(client.transport.unsubscribe()).await.unwrap();
    let storage = client.storage.clone();
    drop(client);

    let client = Client::restart(&server, storage.clone());
    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.expect_unregister(&channel_id).await;
    assert_eq!(peer.try_receive().await, None);
    client.reaches(ConnectionState::Disconnected).await;

    // Once told, the server is left alone.
    let stored = storage.get("push.autopush").unwrap().unwrap();
    assert!(!stored.to_string().contains(&channel_id), "{stored}");
}

#[tokio::test]
async fn a_failed_attempt_is_reported_and_retried_in_the_background() {
    let server = FakeAutopush::start().await;
    let client = Client::start(&server);
    let pending = client.subscribe(KEY);
    server.accept().await.hang_up().await;
    let error = soon(pending).await.unwrap().unwrap_err();
    assert!(error.is_retryable(), "{error}");

    let mut published = client.transport.subscription();
    client.clock.finish_sleep(backoff(1)).await;
    let mut peer = server.greet(None, "uaid-1").await;
    peer.register(KEY, "https://push.test/1").await;
    soon(published.wait_for(Option::is_some)).await.unwrap();
}

#[tokio::test]
async fn a_server_error_is_retried_but_a_rejection_is_final() {
    let server = FakeAutopush::start().await;
    let client = Client::start(&server);
    let pending = client.subscribe(KEY);
    let mut peer = server.greet(None, "uaid-1").await;
    peer.refuse_registration(500).await;
    assert_eq!(
        soon(pending).await.unwrap().unwrap_err().status(),
        Some(500)
    );

    let pending = client.subscribe(KEY);
    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.refuse_registration(400).await;
    assert_eq!(
        soon(pending).await.unwrap().unwrap_err().status(),
        Some(400)
    );
    assert_eq!(
        peer.try_receive().await,
        None,
        "nothing is left to stay online for"
    );
}

#[tokio::test]
async fn pings_an_idle_connection_and_drops_a_dead_one() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, ..) = subscribed(&server).await;
    client.clock.finish_sleep(PING_AFTER..=PING_AFTER).await;
    assert_eq!(peer.receive().await, json!({}));
    peer.send(json!({})).await;

    client.clock.finish_sleep(PING_AFTER..=PING_AFTER).await;
    assert_eq!(peer.receive().await, json!({}));
    client.clock.finish_sleep(TIMEOUT..=TIMEOUT).await;
    client.clock.finish_sleep(backoff(1)).await;
    server.greet(Some("uaid-1"), "uaid-1").await;
}

#[tokio::test]
async fn gives_up_on_a_server_that_never_answers() {
    let server = FakeAutopush::start().await;
    let client = Client::start(&server);
    let pending = client.subscribe(KEY);
    let mut silent = server.accept().await;
    silent.receive().await;
    client.clock.finish_sleep(TIMEOUT..=TIMEOUT).await;
    assert_eq!(soon(pending).await.unwrap(), Err(Error::Timeout));
}

#[tokio::test]
async fn dropping_the_last_handle_closes_the_connection() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, ..) = subscribed(&server).await;
    drop(client);
    assert_eq!(peer.try_receive().await, None);
}

#[tokio::test]
async fn only_accepts_encrypted_servers_beyond_loopback() {
    let core = harness().context;
    for (url, accepted) in [
        ("wss://push.test/", true),
        ("ws://localhost:8080/", true),
        ("ws://[::1]:8080/", true),
        ("ws://push.test/", false),
        ("https://push.test/", false),
    ] {
        let transport = AutopushTransport::new(&core, url.parse().unwrap());
        assert_eq!(transport.is_ok(), accepted, "{url}");
    }
}

#[tokio::test]
async fn an_unregister_that_met_a_server_error_is_tried_again() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, channel_id, _) = subscribed(&server).await;
    soon(client.transport.unsubscribe()).await.unwrap();
    let unregister = peer.receive().await;
    let answer =
        |status| json!({"messageType": "unregister", "channelID": channel_id, "status": status});
    peer.send(answer(503)).await;
    client.clock.finish_sleep(backoff(1)).await;

    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    assert_eq!(peer.receive().await, unregister);
    peer.send(answer(200)).await;
    assert_eq!(peer.try_receive().await, None, "nothing is left to do");
}

#[tokio::test]
async fn a_failed_unregister_leaves_time_for_the_answers_to_the_others() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, first, _) = subscribed(&server).await;
    let pending = client.subscribe("other-key");
    assert_eq!(peer.receive().await["channelID"], first);
    let second = peer.register("other-key", "https://push.test/2").await;
    soon(pending).await.unwrap().unwrap();
    soon(client.transport.unsubscribe()).await.unwrap();
    assert_eq!(peer.receive().await["channelID"], second);
    for (channel_id, status) in [(&first, 503), (&second, 200)] {
        peer.send(json!({"messageType": "unregister", "channelID": channel_id, "status": status}))
            .await;
    }
    client.clock.finish_sleep(backoff(1)).await;

    let mut peer = server.greet(Some("uaid-1"), "uaid-1").await;
    peer.expect_unregister(&first).await;
    assert_eq!(peer.try_receive().await, None, "the second is done");
}

#[tokio::test]
async fn a_server_that_never_lets_go_of_a_channel_is_left_alone_in_the_end() {
    let server = FakeAutopush::start().await;
    let (client, mut peer, channel_id, _) = subscribed(&server).await;
    soon(client.transport.unsubscribe()).await.unwrap();
    for attempt in 0..10 {
        if attempt > 0 {
            let ceiling_secs = 2u64.pow(attempt - 1).min(300);
            client.clock.finish_sleep(backoff(ceiling_secs)).await;
            peer = server.greet(Some("uaid-1"), "uaid-1").await;
        }
        assert_eq!(peer.receive().await["channelID"], channel_id);
        peer.send(json!({"messageType": "unregister", "channelID": channel_id, "status": 503}))
            .await;
        client.reaches(ConnectionState::Disconnected).await;
    }
    assert_eq!(peer.try_receive().await, None);
    let stored = client.storage.get("push.autopush").unwrap().unwrap();
    assert_eq!(
        stored["retired"],
        json!([]),
        "a later run is left alone too"
    );
}
