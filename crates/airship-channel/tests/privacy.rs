//! Work accepted after a feature came back on is kept, and nothing from before it went off is.
#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use airship_core::{
    CoreContext, Error, Feature, MemoryStorage, Result, Storage,
    runtime::Runtime,
    seams::Identity,
    testing::{harness_with, test_config},
};
use serde_json::{Value, json};
use support::*;

const UPDATE: &str = "/api/web-channels/channel-1";

fn off_and_on(session: &Session, feature: Feature) {
    let privacy = &session.harness.context.privacy;
    privacy.disable([feature]).unwrap();
    privacy.enable([feature]).unwrap();
}

fn tag(session: &Session, group: &str, tag: &str) {
    let editor = session.identity.channel.edit_tags();
    editor.add(group, [tag]).apply().unwrap();
}

#[tokio::test]
async fn edits_made_right_after_tags_came_back_are_sent() {
    let session = Session::with_channel().await;
    tag(&session, "plan", "before");
    off_and_on(&session, Feature::TagsAndAttributes);
    tag(&session, "plan", "after");
    session.pass(600).await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS),
        [json!({ "tags": { "add": { "plan": ["after"] } } })]
    );
}

#[tokio::test]
async fn an_identify_made_right_after_contacts_came_back_is_sent() {
    let session = Session::with_channel().await;
    off_and_on(&session, Feature::Contacts);
    session.identity.contact.identify("ann").await.unwrap();
    session.pass(600).await;
    assert_eq!(session.identity.contact.named_user_id(), Some("ann".into()));
    assert_eq!(session.trace(), ["reset", "identify"]);
}

#[tokio::test]
async fn opting_out_after_a_lost_answer_unties_the_channel_from_the_user() {
    for restarts in [false, true] {
        let session = Session::new();
        session.answer_with(IDENTIFY, |_| {
            Err(Error::Network("the answer is lost".into()))
        });
        session.identity.contact.identify("ann").await.unwrap();
        session.identity.channel.create().await.unwrap();
        settle().await;
        assert_eq!(session.trace().last().unwrap(), "identify");

        let session = match restarts {
            true => session.restart().await,
            false => session,
        };
        let privacy = &session.harness.context.privacy;
        privacy.disable([Feature::Contacts]).unwrap();
        session.recover();
        session.pass(3600).await;
        assert_eq!(session.trace().last().unwrap(), "reset");
        let asked = session.trace().len();
        session.pass(3600).await;
        assert_eq!(session.trace().len(), asked);
    }
}

#[tokio::test]
async fn features_turned_off_without_a_background_task_running_are_forgotten_at_once() {
    let session = Session::with_channel().await;
    tag(&session, "device", "vip");
    off_and_on(&session, Feature::TagsAndAttributes);
    assert!(session.identity.device_tags().is_empty());
    assert_eq!(session.stored("channel.registration")["edits"], json!([]));
}

#[tokio::test]
async fn a_device_tag_whose_removal_was_not_delivered_is_cleared_on_the_server() {
    let session = Session::with_channel().await;
    tag(&session, "device", "vip");
    settle().await;
    session.answer(CHANNEL_EDITS, 503, json!({}));
    let editor = session.identity.channel.edit_tags();
    editor.remove("device", ["vip"]).apply().unwrap();
    settle().await;
    session
        .harness
        .context
        .privacy
        .disable([Feature::TagsAndAttributes])
        .unwrap();
    session.pass(600).await;
    let updates = session.bodies(UPDATE);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["channel"]["set_tags"], true);
    assert_eq!(updates[0]["channel"]["tags"], json!([]));
}

#[tokio::test]
async fn clearing_device_tags_late_keeps_those_added_since() {
    let session = Session::with_channel().await;
    tag(&session, "device", "old");
    settle().await;
    session.answer(UPDATE, 400, json!({}));
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::TagsAndAttributes]).unwrap();
    settle().await;
    privacy.enable([Feature::TagsAndAttributes]).unwrap();
    settle().await;
    tag(&session, "device", "new");
    settle().await;
    session.recover();
    session.pass(24 * 3600).await;
    let updates = session.bodies(UPDATE);
    let accepted = &updates.last().unwrap()["channel"];
    assert_eq!(accepted["tags"], json!(["new"]));
}

/// Fails to write one document.
struct BrokenStorage {
    inner: MemoryStorage,
    broken_key: &'static str,
}

impl Storage for BrokenStorage {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        self.inner.get(key)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        if key == self.broken_key && self.inner.get(key)?.is_some() {
            return Err(Error::Storage("disk full".into()));
        }
        self.inner.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.inner.remove(key)
    }

    fn clear(&self) -> Result<()> {
        self.inner.clear()
    }
}

#[tokio::test]
async fn a_failed_write_does_not_keep_the_other_documents() {
    let mut harness = harness_with(test_config(), MemoryStorage::default());
    harness.context = CoreContext::with_services(
        test_config().build().unwrap(),
        Runtime::current(),
        Arc::new(harness.clock.clone()),
        Arc::new(BrokenStorage {
            inner: harness.storage.clone(),
            broken_key: "channel.registration",
        }),
        harness.transport.clone(),
        "en-US".parse().unwrap(),
    )
    .unwrap();
    let session = Session::from_harness(harness);
    let editor = session.identity.contact.edit_tags();
    editor.add("plan", ["gold"]).apply().unwrap();
    assert_ne!(session.stored("channel.contact")["ops"], json!([]));

    session
        .harness
        .context
        .privacy
        .disable([Feature::TagsAndAttributes])
        .unwrap();
    assert_eq!(session.stored("channel.contact")["ops"], json!([]));
}
