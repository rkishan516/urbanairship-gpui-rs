//! What the lanes do with answers that are neither a success nor a plain refusal.
#![allow(clippy::unwrap_used)]

mod support;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use airship_core::{
    CoreContext, Error, Feature, HttpRequest, HttpResponse, MemoryStorage, Result, Runtime,
    Transport,
    seams::Identity,
    testing::{MockTransport, harness_with, json_response, test_config},
};
use async_trait::async_trait;
use futures::FutureExt;
use serde_json::json;
use support::*;
use tokio::sync::watch;

const UPDATE: &str = "/api/web-channels/channel-1";

fn busy(retry_after: &str) -> Result<HttpResponse> {
    let mut response = json_response(503, json!({}))?;
    let header = ("Retry-After".into(), retry_after.into());
    response.headers.push(header);
    Ok(response)
}

fn tag_channel(session: &Session) {
    let editor = session.identity.channel.edit_tags();
    editor.add("plan", ["gold"]).apply().unwrap();
}

#[tokio::test]
async fn an_opt_in_that_is_refused_is_undone_although_nobody_waits() {
    let session = Session::with_channel().await;
    session.answer(UPDATE, 400, json!({}));
    let channel = &session.identity.channel;
    {
        let mut opt_in = Box::pin(channel.opt_in(subscription()));
        assert!((&mut opt_in).now_or_never().is_none());
    }
    settle().await;
    assert!(!channel.is_opted_in());
    assert_eq!(session.stored("channel.registration")["push"], json!(null));
}

async fn session_with_a_deleted_channel() -> Session {
    let session = Session::with_channel().await;
    let editor = session.identity.channel.edit_tags();
    editor.add("device", ["vip"]).apply().unwrap();
    session.pass(1).await;
    session.harness.transport.clear();
    delete_channel(&session);
    session
}

/// From now on the server has no `channel-1` and hands out `channel-2`.
fn delete_channel(session: &Session) {
    session.answer_with(CREATE, |request| {
        if request.url.ends_with(CREATE) {
            json_response(200, json!({ "ok": true, "channel_id": "channel-2" }))
        } else if request.url.ends_with("channel-1") {
            json_response(409, json!({}))
        } else {
            json_response(200, json!({ "ok": true }))
        }
    });
}

#[tokio::test]
async fn a_channel_in_conflict_is_replaced_by_a_new_one() {
    let session = session_with_a_deleted_channel().await;
    let channel = &session.identity.channel;
    let mut created = channel.created();
    channel.opt_in(subscription()).await.unwrap();
    assert_eq!(channel.id(), Some("channel-2".into()));
    assert_eq!(created.recv().await, Some("channel-2".into()));

    tag_channel(&session);
    session.pass(1).await;
    let trace = session.trace();
    let conflict = ["PUT /api/web-channels/channel-1", "POST /api/web-channels"];
    assert_eq!(trace[..2], conflict);
    assert!(trace.contains(&"resolve".to_owned()), "{trace:?}");
    assert!(trace.contains(&format!("PUT {CHANNEL_EDITS}channel-2")));
    let bodies = session.bodies("/api/web-channels");
    assert_eq!(bodies[1]["channel"]["opt_in"], true);
    assert_eq!(bodies[1]["channel"].get("channel_id"), None);
    let restored = session.bodies("/api/web-channels/channel-2");
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0]["channel"]["tags"], json!(["vip"]));
}

/// Keeps contact requests on their way while `is_held`.
struct SlowContacts {
    inner: Arc<MockTransport>,
    is_held: watch::Sender<bool>,
}

#[async_trait]
impl Transport for SlowContacts {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        let answer = self.inner.send(request.clone()).await;
        if request.url.ends_with(IDENTIFY) {
            let mut is_held = self.is_held.subscribe();
            let _ = is_held.wait_for(|is_held| !is_held).await;
        }
        answer
    }
}

#[tokio::test]
async fn a_contact_token_for_a_channel_replaced_meanwhile_is_not_used() {
    let mut harness = harness_with(test_config(), MemoryStorage::default());
    let transport = Arc::new(SlowContacts {
        inner: harness.transport.clone(),
        is_held: watch::Sender::new(false),
    });
    harness.context = CoreContext::with_services(
        test_config().build().unwrap(),
        Runtime::current(),
        Arc::new(harness.clock.clone()),
        Arc::new(harness.storage.clone()),
        transport.clone(),
        "en-US".parse().unwrap(),
    )
    .unwrap();
    let session = Session::from_harness(harness);
    let identity = session.identity.clone();
    identity.channel.create().await.unwrap();
    settle().await;
    session.answer_with(IDENTIFY, |request| {
        let mut answer = contact("anon", true);
        answer["token"] = json!(request.header("X-UA-Channel-ID"));
        json_response(200, answer)
    });
    delete_channel(&session);
    session.harness.transport.clear();

    transport.is_held.send_replace(true);
    identity.expire_contact_token("token-of-anon").await;
    let waiting = identity.clone();
    let token = tokio::spawn(async move { waiting.contact_token().await });
    settle().await;
    assert_eq!(session.trace(), ["resolve"]);
    identity.channel.opt_in(subscription()).await.unwrap();
    assert_eq!(identity.channel.id(), Some("channel-2".into()));
    assert_eq!(session.sent(IDENTIFY).len(), 1);

    transport.is_held.send_replace(false);
    let of_new_channel = ("anon".into(), "channel-2".to_owned());
    assert_eq!(token.await.unwrap(), Ok(of_new_channel));
    assert_eq!(session.sent(IDENTIFY).len(), 2);
}

#[tokio::test]
async fn a_channel_in_conflict_counts_until_the_server_refuses_another() {
    let session = Session::with_channel().await;
    session.answer(CREATE, 500, json!({}));
    session.answer(UPDATE, 409, json!({}));
    let opted_in = session.identity.channel.opt_in(subscription()).await;
    assert_eq!(opted_in.unwrap_err().status(), Some(500));
    assert_eq!(session.identity.current_channel_id(), None);
    assert!(session.identity.has_channel());

    let session = session.restart().await;
    session.answer(CREATE, 403, json!({}));
    assert_eq!(session.identity.current_channel_id(), None);
    assert!(session.identity.has_channel(), "after a restart");
    session.pass(1).await;
    assert_eq!(session.sent(CREATE).len(), 1);
    assert!(!session.identity.has_channel(), "after the refusal");
}

#[tokio::test]
async fn no_channel_replaces_one_in_conflict_while_data_collection_is_off() {
    let session = Session::with_channel().await;
    session
        .identity
        .channel
        .opt_in(subscription())
        .await
        .unwrap();
    session.answer(UPDATE, 409, json!({}));
    session.harness.transport.clear();
    let privacy = &session.harness.context.privacy;
    privacy.set_data_collection_enabled(false).unwrap();
    session.pass(3600).await;
    let created = session.trace().contains(&format!("POST {CREATE}"));
    assert!(!created, "{:?}", session.trace());
}

#[tokio::test]
async fn a_server_that_never_confirms_a_channel_is_not_asked_forever() {
    let session = Session::new();
    session.answer(CREATE, 200, json!({ "ok": false }));
    let outcome = session.identity.channel.create().await;
    assert!(matches!(outcome, Err(Error::InvalidResponse(_))));
    for _ in 0..20 {
        session.pass(700).await;
    }
    assert_eq!(session.sent(CREATE).len(), 3);

    session.recover();
    session.identity.channel.create().await.unwrap();
}

#[tokio::test]
async fn a_request_timeout_is_repeated() {
    let session = Session::with_channel().await;
    session.answer(CHANNEL_EDITS, 408, json!({}));
    session.answer(IDENTIFY, 408, json!({}));
    tag_channel(&session);
    session.pass(1).await;
    session.identity.contact.identify("ann").await.unwrap_err();
    session.recover();
    session.pass(5).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 2);
    assert_eq!(session.identity.contact.named_user_id(), Some("ann".into()));
}

#[tokio::test]
async fn the_server_decides_how_long_a_lane_pauses() {
    let session = Session::with_channel().await;
    session.answer_with(CHANNEL_EDITS, |_| busy("120"));
    session.answer_with(IDENTIFY, |_| busy("2026-01-01T00:02:00Z"));
    tag_channel(&session);
    session.pass_ms(500).await;
    session.identity.contact.identify("ann").await.unwrap_err();
    session.pass(119).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 1);
    assert_eq!(session.sent(IDENTIFY).len(), 1);
    session.pass(1).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 2);
    assert_eq!(session.sent(IDENTIFY).len(), 2);
}

#[tokio::test]
async fn a_login_does_not_end_the_pause_the_server_asked_for() {
    let session = Session::with_channel().await;
    session.answer_with(IDENTIFY, |_| busy("Thu, 01 Jan 2026 00:10:00 GMT"));
    session.identity.contact.identify("ann").await.unwrap_err();
    for name in ["bob", "cid", "dan"] {
        let error = session.identity.contact.identify(name).await.unwrap_err();
        assert_eq!(error.status(), Some(503));
    }
    let token = session.identity.contact_token().await;
    assert_eq!(token.unwrap_err().status(), Some(503));
    session.pass(599).await;
    assert_eq!(session.sent(IDENTIFY).len(), 1);

    session.recover();
    session.pass(1).await;
    let dan = session.identity.contact.settled().await.unwrap();
    assert_eq!(dan.contact_id.as_str(), "contact-dan");
}

#[tokio::test]
async fn registering_again_does_not_end_the_pause_the_server_asked_for() {
    let session = Session::new();
    session.answer_with(CREATE, |_| busy("600"));
    for _ in 0..3 {
        let error = session.identity.channel.create().await.unwrap_err();
        assert_eq!(error.status(), Some(503));
        settle().await;
    }
    assert_eq!(session.sent(CREATE).len(), 1);
    session.recover();
    session.pass(600).await;
    assert!(session.identity.channel.id().is_some());
}

#[tokio::test]
async fn a_flush_and_an_opt_out_end_the_pause_the_server_asked_for() {
    let session = Session::with_channel().await;
    session.answer_with(IDENTIFY, |_| busy("600"));
    session.identity.contact.identify("ann").await.unwrap_err();
    let error = session.identity.flush().await.unwrap_err();
    assert_eq!(error.status(), Some(503));
    assert_eq!(session.sent(IDENTIFY).len(), 2);

    session.recover();
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    settle().await;
    assert_eq!(session.trace().last().unwrap(), "reset");
}

#[tokio::test]
async fn an_absurd_pause_is_cut_to_a_day() {
    let session = Session::with_channel().await;
    session.answer_with(CHANNEL_EDITS, |_| busy("18446744073709551615"));
    tag_channel(&session);
    session.pass(1).await;
    session.pass(24 * 3600 - 1).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 1);
    session.pass(1).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 2);
}

#[tokio::test]
async fn asking_for_the_contact_does_not_shorten_a_pause() {
    for (status, pause) in [(503, 5), (403, 600)] {
        let session = Session::new();
        session.answer(IDENTIFY, status, json!({}));
        session.identity.channel.create().await.unwrap();
        settle().await;
        for _ in 0..10 {
            let error = session.identity.contact().await.unwrap_err();
            assert_eq!(error.status(), Some(status));
            settle().await;
        }
        assert_eq!(session.sent(IDENTIFY).len(), 1);

        session.recover();
        session.pass(pause).await;
        session.identity.contact().await.unwrap();
    }
}

#[tokio::test]
async fn a_caller_that_needs_a_token_still_gets_an_attempt() {
    let session = Session::new();
    session.answer(IDENTIFY, 503, json!({}));
    session.identity.channel.create().await.unwrap();
    settle().await;
    session.recover();
    assert_eq!(
        session.identity.contact_token().await.unwrap().1,
        "token-of-anon"
    );
}

#[tokio::test]
async fn contacts_turned_off_while_the_contact_is_resolved_are_reset() {
    let session = Session::new();
    let privacy = session.harness.context.privacy.clone();
    let once = Arc::new(AtomicBool::new(true));
    session.answer_with(IDENTIFY, move |request| {
        if once.swap(false, Ordering::Relaxed) {
            privacy.disable([Feature::Contacts]).unwrap();
        }
        let action = airship_core::testing::json_body(request)["action"]["type"].clone();
        let id = if action == "reset" { "fresh" } else { "anon" };
        json_response(200, contact(id, true))
    });
    session.identity.channel.create().await.unwrap();
    settle().await;
    assert_eq!(
        session.trace(),
        ["POST /api/web-channels", "resolve", "reset"]
    );
    assert_eq!(session.stored("channel.contact")["id"], "fresh");
}
