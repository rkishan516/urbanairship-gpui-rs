//! Reading subscription lists: caching, local edits on top, and privacy.

#![allow(clippy::unwrap_used)]

mod support;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use airship_channel::Scope;
use airship_core::{
    Error, Feature, MemoryStorage, Result, Storage,
    testing::{harness_with, json_response, test_config},
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use support::Session;

const CHANNEL: &str = "/api/subscription_lists/channels/channel-1";
const CONTACT: &str = "/api/subscription_lists/contacts/anon";

async fn session() -> Session {
    let session = Session::with_channel().await;
    session.answer(
        CHANNEL,
        200,
        json!({ "ok": true, "list_ids": ["news", 7, "offers"] }),
    );
    session.answer(
        CONTACT,
        200,
        json!({ "ok": true, "subscription_lists": [
            { "scope": "app", "list_ids": ["news", "offers"] },
            { "scope": "carrier_pigeon", "list_ids": ["news"] },
            { "scope": "sms", "list_ids": "broken" },
            null,
            { "scope": "email", "list_ids": ["news"] },
        ]}),
    );
    session
}

async fn channel_lists(session: &Session) -> Vec<String> {
    session
        .identity
        .channel
        .subscriptions()
        .list()
        .await
        .unwrap()
}

fn scoped(lists: Value) -> BTreeMap<String, BTreeSet<Scope>> {
    serde_json::from_value(lists).unwrap()
}

#[tokio::test]
async fn channel_lists_are_cached_for_five_minutes() {
    let session = session().await;
    assert_eq!(channel_lists(&session).await, ["news", "offers"]);
    session.pass(299).await;
    channel_lists(&session).await;
    assert_eq!(session.sent(CHANNEL).len(), 1);
    session.pass(1).await;
    channel_lists(&session).await;
    assert_eq!(session.sent(CHANNEL).len(), 2);
}

#[tokio::test]
async fn concurrent_readers_share_one_request() {
    let session = session().await;
    futures::join!(channel_lists(&session), channel_lists(&session));
    assert_eq!(session.sent(CHANNEL).len(), 1);
}

#[tokio::test]
async fn cached_lists_outlive_a_failed_refresh_for_thirty_seconds() {
    let session = session().await;
    channel_lists(&session).await;
    session.pass(300).await;
    session.answer(CHANNEL, 500, json!({}));
    assert_eq!(channel_lists(&session).await, ["news", "offers"]);
    session.pass(29).await;
    channel_lists(&session).await;
    assert_eq!(session.sent(CHANNEL).len(), 2);
    session.pass(1).await;
    channel_lists(&session).await;
    assert_eq!(session.sent(CHANNEL).len(), 3);
}

#[tokio::test]
async fn a_failure_without_cached_lists_is_an_error() {
    let session = session().await;
    session.answer(CHANNEL, 500, json!({}));
    let lists = session.identity.channel.subscriptions();
    assert_eq!(lists.list().await.unwrap_err().status(), Some(500));
}

#[tokio::test]
async fn local_edits_show_at_once_and_for_ten_minutes_after_delivery() {
    let session = session().await;
    let subscriptions = session.identity.channel.subscriptions();
    let editor = subscriptions.edit().subscribe("local").unsubscribe("news");
    editor.apply().unwrap();
    assert_eq!(channel_lists(&session).await, ["local", "offers"]);
    session.pass(1).await;
    session.pass(599).await;
    assert_eq!(channel_lists(&session).await, ["local", "offers"]);
    session.pass(1).await;
    assert_eq!(channel_lists(&session).await, ["news", "offers"]);
}

#[tokio::test]
async fn refused_edits_stop_showing() {
    let session = session().await;
    session.answer("/api/channels/sdk/batch/", 400, json!({}));
    let editor = session.identity.channel.subscriptions().edit();
    editor.subscribe("local").apply().unwrap();
    session.pass(1).await;
    assert_eq!(channel_lists(&session).await, ["news", "offers"]);
}

#[tokio::test]
async fn contact_lists_are_grouped_by_scope() {
    let session = session().await;
    let subscriptions = session.identity.contact.subscriptions();
    assert_eq!(
        subscriptions.list().await.unwrap(),
        scoped(json!({ "news": ["app", "email"], "offers": ["app"] }))
    );
    let editor = subscriptions.edit().subscribe("news", Scope::Web);
    editor.unsubscribe("offers", Scope::App).apply().unwrap();
    assert_eq!(
        subscriptions.list().await.unwrap(),
        scoped(json!({ "news": ["app", "email", "web"] }))
    );
    assert_eq!(session.sent(CONTACT).len(), 1);
}

#[tokio::test]
async fn lists_of_one_contact_are_not_shown_for_the_next() {
    let session = session().await;
    let contact = &session.identity.contact;
    let editor = contact.subscriptions().edit();
    editor.subscribe("private", Scope::App).apply().unwrap();
    contact.subscriptions().list().await.unwrap();
    let next = "/api/subscription_lists/contacts/contact-ann";
    session.answer(next, 200, json!({ "ok": true, "subscription_lists": [] }));
    contact.identify("ann").await.unwrap();
    assert_eq!(
        contact.subscriptions().list().await.unwrap(),
        scoped(json!({}))
    );
    assert_eq!(session.sent(next).len(), 1);
}

#[tokio::test]
async fn without_a_channel_only_local_edits_are_known() {
    let session = Session::new();
    let contact = session.identity.contact.subscriptions();
    contact.edit().subscribe("a", Scope::Sms).apply().unwrap();
    let editor = session.identity.channel.subscriptions().edit();
    editor.subscribe("b").apply().unwrap();
    assert_eq!(
        contact.list().await.unwrap(),
        scoped(json!({ "a": ["sms"] }))
    );
    assert_eq!(channel_lists(&session).await, ["b"]);
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn lists_need_the_tags_feature() {
    let session = session().await;
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::TagsAndAttributes]).unwrap();
    let off = Error::FeatureDisabled(Feature::TagsAndAttributes);
    let identity = &session.identity;
    assert_eq!(
        identity.channel.subscriptions().list().await,
        Err(off.clone())
    );
    assert_eq!(identity.contact.subscriptions().list().await, Err(off));
}

#[tokio::test]
async fn lists_fetched_for_a_contact_that_was_replaced_meanwhile_are_dropped() {
    let session = session().await;
    let next = "/api/subscription_lists/contacts/contact-ann";
    let lists = json!([{ "scope": "app", "list_ids": ["hers"] }]);
    session.answer(
        next,
        200,
        json!({ "ok": true, "subscription_lists": lists }),
    );
    let identity = session.identity.clone();
    session.answer_with(CONTACT, move |_| {
        // The identify is delivered while the answer for the old contact is on its way.
        futures::executor::block_on(async {
            let mut identify = Box::pin(identity.contact.identify("ann"));
            let _ = futures::poll!(&mut identify);
        });
        json_response(503, json!({}))
    });
    let shown = session.identity.contact.subscriptions().list().await;
    assert_eq!(shown.unwrap(), scoped(json!({ "hers": ["app"] })));
}

/// Refuses to write one document, once told which.
struct Full(MemoryStorage, Mutex<&'static str>);

impl Storage for Full {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        self.0.get(key)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        if key == *self.1.lock() {
            return Err(Error::Storage("the disk is full".into()));
        }
        self.0.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.0.remove(key)
    }

    fn clear(&self) -> Result<()> {
        self.0.clear()
    }
}

#[tokio::test]
async fn edits_that_belong_together_are_kept_together_or_not_at_all() {
    for full in ["channel.registration", "channel.contact"] {
        let storage = MemoryStorage::default();
        let storage_full = Arc::new(Full(storage.clone(), Mutex::default()));
        let mut harness = harness_with(test_config(), storage.clone());
        harness.context.storage = storage_full.clone();
        let session = Session::from_harness(harness);
        let (channel, contact) = (&session.identity.channel, &session.identity.contact);
        *storage_full.1.lock() = full;
        let edit = channel.subscriptions().edit().subscribe("news");
        let scoped = contact.subscriptions().edit().subscribe("news", Scope::App);
        assert!(matches!(
            edit.apply_together(scoped),
            Err(Error::Storage(_))
        ));
        let stored = format!("{:?}", storage.documents());
        assert!(!stored.contains("news"), "{full}: {stored}");
    }
}
