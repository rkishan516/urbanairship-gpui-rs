//! A clock that was set back must not keep old state alive until it has caught up.
#![allow(clippy::unwrap_used)]

mod support;

use airship_core::{
    seams::Identity,
    testing::{harness_with, json_response, test_config},
};
use serde_json::json;
use support::*;

const DAY: u64 = 24 * 3600;

/// Runs `earlier` on a clock `ahead` seconds ahead, then starts over with its storage.
async fn after_clock_was_ahead(ahead: u64, earlier: impl AsyncFnOnce(&Session)) -> Session {
    let session = Session::new();
    session.pass(ahead).await;
    session.identity.channel.create().await.unwrap();
    earlier(&session).await;
    settle().await;
    let storage = session.harness.storage.clone();
    drop(session);
    settle().await;
    Session::from_harness(harness_with(test_config(), storage))
}

#[tokio::test]
async fn the_registration_is_repeated() {
    let session = after_clock_was_ahead(30 * DAY, async |_| {}).await;
    session.pass(DAY).await;
    let updates = session.sent("/api/web-channels/channel-1").len();
    assert_eq!(updates, 2, "at once and a day later");
}

#[tokio::test]
async fn an_old_token_is_replaced() {
    let session = after_clock_was_ahead(DAY, async |_| {}).await;
    session.identity.contact_token().await.unwrap();
    assert!(session.trace().contains(&"resolve".to_owned()));
}

#[tokio::test]
async fn old_edits_are_no_longer_mentioned() {
    let session = after_clock_was_ahead(DAY, async |session| {
        let editor = session.identity.channel.edit_tags();
        editor.add("plan", ["gold"]).apply().unwrap();
        session.pass(1).await;
    })
    .await;
    assert_eq!(session.identity.audience_overrides(), Default::default());
}

#[tokio::test]
async fn cached_lists_are_fetched_again() {
    let session = after_clock_was_ahead(DAY, async |session| {
        session.answer(
            "/api/subscription_lists",
            200,
            json!({ "list_ids": ["old"] }),
        );
        session
            .identity
            .channel
            .subscriptions()
            .list()
            .await
            .unwrap();
    })
    .await;
    session.answer_with("/api/subscription_lists", |_| {
        json_response(200, json!({ "list_ids": ["new"] }))
    });
    let lists = session.identity.channel.subscriptions().list().await;
    assert_eq!(lists.unwrap(), ["new"]);
}

#[tokio::test]
async fn a_named_user_from_a_wrong_clock_is_sent_again() {
    let session = after_clock_was_ahead(365 * DAY, async |session| {
        session.identity.contact.identify("ann").await.unwrap();
    })
    .await;
    session.identity.contact.identify("ann").await.unwrap();
    assert!(session.trace().contains(&"identify".to_owned()));
}

#[tokio::test]
async fn a_small_correction_loses_nothing() {
    let session = after_clock_was_ahead(60, async |session| {
        session.identity.contact.identify("ann").await.unwrap();
        let editor = session.identity.channel.edit_tags();
        editor.add("plan", ["gold"]).apply().unwrap();
        session.pass(1).await;
    })
    .await;
    assert_eq!(session.identity.contact.named_user_id(), Some("ann".into()));
    let overrides = session.identity.audience_overrides();
    assert_eq!(overrides.tags["add"], json!({ "plan": ["gold"] }));
}
