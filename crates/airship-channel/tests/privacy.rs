//! Work accepted after a feature came back on is kept, and nothing from before it went off is.
#![allow(clippy::unwrap_used)]

mod support;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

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
    session.pass(1).await;
    session.answer(CHANNEL_EDITS, 503, json!({}));
    let editor = session.identity.channel.edit_tags();
    editor.remove("device", ["vip"]).apply().unwrap();
    session.pass(1).await;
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
    session.pass(1).await;
    session.answer(UPDATE, 400, json!({}));
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::TagsAndAttributes]).unwrap();
    settle().await;
    privacy.enable([Feature::TagsAndAttributes]).unwrap();
    settle().await;
    tag(&session, "device", "new");
    session.pass(1).await;
    session.recover();
    session.pass(24 * 3600).await;
    let updates = session.bodies(UPDATE);
    let accepted = &updates.last().unwrap()["channel"];
    assert_eq!(accepted["tags"], json!(["new"]));
}

#[tokio::test]
async fn a_remote_switch_off_holds_the_user_and_the_edits_back_and_keeps_them() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    session.pass(600).await;
    session.answer("/api/contacts", 503, json!({}));
    session.answer(CHANNEL_EDITS, 503, json!({}));
    tag(&session, "plan", "gold");
    let contact_tags = session.identity.contact.edit_tags();
    contact_tags.add("crm", ["vip"]).apply().unwrap();
    session.pass(1).await;
    session.recover();
    session.harness.transport.clear();

    let privacy = session.harness.context.privacy.clone();
    let paused = [Feature::Contacts, Feature::TagsAndAttributes];
    privacy.set_remotely_disabled(paused.into());
    assert_eq!(session.identity.contact.named_user_id(), None);
    assert!(session.identity.audience_overrides().tags.is_empty());
    session.pass(3600).await;
    assert_eq!(session.trace(), Vec::<String>::new());

    let session = session.restart().await;
    let privacy = session.harness.context.privacy.clone();
    privacy.set_remotely_disabled(paused.into());
    session.pass(3600).await;
    privacy.set_remotely_disabled(Default::default());
    assert_eq!(session.identity.contact.named_user_id(), Some("ann".into()));
    session.pass(600).await;
    let trace = session.trace();
    assert!(!trace.iter().any(|request| request == "reset"), "{trace:?}");
    let sent = |path: &str, group: &str| {
        let bodies = session.bodies(path);
        bodies.iter().any(|it| it["tags"]["add"][group].is_array())
    };
    assert!(sent(CHANNEL_EDITS, "plan"));
    assert!(sent("/api/contacts/contact-ann", "crm"));
}

#[tokio::test]
async fn an_opt_out_during_a_remote_switch_off_still_signs_the_user_out() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    session.pass(600).await;
    let privacy = session.harness.context.privacy.clone();
    privacy.set_remotely_disabled([Feature::Contacts].into());
    privacy.disable([Feature::Contacts]).unwrap();
    session.pass(600).await;
    assert_eq!(session.trace().last().unwrap(), "reset");
    assert_eq!(session.stored("channel.contact")["named_user"], Value::Null);
}

#[tokio::test]
async fn a_reset_by_the_app_waits_for_a_remote_switch_off_to_end() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    settle().await;
    session.answer_with(IDENTIFY, |_| Err(Error::Network("offline".into())));
    tokio::select! { _ = session.identity.contact.reset() => {}, () = settle() => {} }
    let privacy = session.harness.context.privacy.clone();
    privacy.set_remotely_disabled([Feature::Contacts].into());
    session.recover();
    session.harness.transport.clear();
    session.pass(3600).await;
    assert_eq!(session.trace(), Vec::<String>::new());

    privacy.set_remotely_disabled(Default::default());
    session.pass(600).await;
    assert_eq!(session.trace(), ["reset"]);
}

#[tokio::test]
async fn a_withdrawal_forgets_the_user_before_the_server_can_be_told() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    session.pass(600).await;
    session.answer_with(IDENTIFY, |_| Err(Error::Network("offline".into())));
    let names_ann = |session: &Session| {
        let stored = session.stored("channel.contact").to_string();
        ["\"ann\"", "contact-ann"]
            .iter()
            .any(|it| stored.contains(it))
    };
    assert!(names_ann(&session));
    let privacy = session.harness.context.privacy.clone();
    privacy.set_data_collection_enabled(false).unwrap();
    assert!(!names_ann(&session));

    let session = session.restart().await;
    session.pass(3600).await;
    assert_eq!(session.trace().last().unwrap(), "reset");
    let asked = session.trace().len();
    session.pass(3600).await;
    assert_eq!(session.trace().len(), asked);
    assert!(!names_ann(&session));
}

#[tokio::test]
async fn device_tags_owed_to_a_new_channel_wait_for_a_remote_switch_off_to_end() {
    let session = Session::with_channel().await;
    tag(&session, "device", "vip");
    session.pass(1).await;
    let privacy = session.harness.context.privacy.clone();
    privacy.set_remotely_disabled([Feature::TagsAndAttributes].into());
    session.answer(UPDATE, 409, json!({}));
    let _ = session.identity.channel.opt_in(subscription()).await;
    session.recover();
    session.pass(600).await;
    let tagged = |session: &Session| {
        let updates = session.bodies("/api/web-channels");
        let tagged = updates.iter().filter(|it| !it["channel"]["tags"].is_null());
        tagged.count()
    };
    assert_eq!(tagged(&session), 0);
    privacy.set_remotely_disabled(Default::default());
    session.pass(600).await;
    assert_eq!(tagged(&session), 1);
}

/// Fails to write one document until it is mended.
struct BrokenStorage {
    inner: MemoryStorage,
    broken_key: &'static str,
    is_mended: Arc<AtomicBool>,
}

impl Storage for BrokenStorage {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        self.inner.get(key)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        let is_broken = key == self.broken_key && !self.is_mended.load(Ordering::Relaxed);
        if is_broken && self.inner.get(key)?.is_some() {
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

fn with_broken_storage(broken_key: &'static str) -> (Session, Arc<AtomicBool>) {
    let is_mended = Arc::new(AtomicBool::new(false));
    let mut harness = harness_with(test_config(), MemoryStorage::default());
    harness.context = CoreContext::with_services(
        test_config().build().unwrap(),
        Runtime::current(),
        Arc::new(harness.clock.clone()),
        Arc::new(BrokenStorage {
            inner: harness.storage.clone(),
            broken_key,
            is_mended: is_mended.clone(),
        }),
        harness.transport.clone(),
        "en-US".parse().unwrap(),
    )
    .unwrap();
    (Session::from_harness(harness), is_mended)
}

#[tokio::test]
async fn a_failed_write_is_made_up_for_without_another_change() {
    let (session, is_mended) = with_broken_storage("channel.contact");
    is_mended.store(true, Ordering::Relaxed);
    let editor = session.identity.contact.edit_tags();
    editor.add("plan", ["gold"]).apply().unwrap();
    is_mended.store(false, Ordering::Relaxed);
    let privacy = session.harness.context.privacy.clone();
    privacy.disable([Feature::Contacts]).unwrap();
    let stored = || session.stored("channel.contact").to_string();
    assert!(stored().contains("gold"));

    is_mended.store(true, Ordering::Relaxed);
    let _ = session.identity.flush().await;
    assert!(!stored().contains("gold"));
}

#[tokio::test]
async fn a_failed_write_does_not_keep_the_other_documents() {
    let (session, _) = with_broken_storage("channel.registration");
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
