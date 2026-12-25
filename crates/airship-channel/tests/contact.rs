//! Identify, reset, tokens, conflicts, and which contact an edit reaches.

#![allow(clippy::unwrap_used)]

mod support;

use airship_channel::{AudienceEdits, ChannelPlatform};
use airship_core::{
    ContactId, Error, Feature, NamedUserId, seams::Identity, testing::json_response,
};
use futures::FutureExt;
use serde_json::json;
use support::{IDENTIFY, Session, contact, settle};

const ANON: &str = "/api/contacts/anon";
const DAY: u64 = 24 * 3600;

fn add_tag(session: &Session, tag: &str) {
    let editor = session.identity.contact.edit_tags();
    editor.add("g", [tag]).apply().unwrap();
}

fn tagged(tag: &str) -> serde_json::Value {
    json!({ "tags": { "add": { "g": [tag] } } })
}

fn only_tag(edits: &AudienceEdits) -> Vec<&str> {
    let added = &edits.tags.0["g"].change.add;
    added.iter().map(String::as_str).collect()
}

#[tokio::test]
async fn a_new_channel_resolves_its_contact() {
    let session = Session::new();
    let local = session.identity.contact.id().unwrap();
    assert_eq!(session.identity.contact.id(), Some(local.clone()));
    session.identity.channel.create().await.unwrap();

    let info = session.identity.contact().await.unwrap();
    assert_eq!(info.contact_id.as_str(), "anon");
    assert_eq!(info.named_user_id, None);
    assert!(info.is_anonymous);
    let request = &session.sent(IDENTIFY)[0];
    assert_eq!(
        request
            .headers
            .iter()
            .find(|(name, _)| name == "X-UA-Channel-ID"),
        Some(&("X-UA-Channel-ID".to_owned(), "channel-1".to_owned()))
    );
    assert_eq!(
        session.bodies(IDENTIFY),
        [json!({
            "device_info": { "device_type": "web" },
            "action": { "type": "resolve", "contact_id": local },
        })]
    );
}

#[tokio::test]
async fn identifying_an_anonymous_contact_offers_it_the_name() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    assert_eq!(
        session.bodies(IDENTIFY),
        [json!({
            "device_info": { "device_type": "web" },
            "action": { "type": "identify", "contact_id": "anon", "named_user_id": "ann" },
        })]
    );
    let info = session.identity.contact().await.unwrap();
    assert_eq!(info.contact_id.as_str(), "contact-ann");
    assert_eq!(info.named_user_id, Some("ann".into()));
    assert!(!info.is_anonymous);
}

#[tokio::test]
async fn identifying_the_same_user_again_sends_nothing_until_30_days_have_passed() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    contact.identify("ann").await.unwrap();
    contact.identify("ann").await.unwrap();
    assert_eq!(session.trace(), ["identify"]);
    session.pass(30 * DAY).await;
    assert_eq!(contact.named_user_id(), None);
    session.harness.transport.clear();
    contact.identify("ann").await.unwrap();
    assert_eq!(session.sent(IDENTIFY).len(), 1);
}

#[tokio::test]
async fn switching_users_never_offers_the_old_contact() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    let mut conflicts = contact.conflicts();
    contact.identify("ann").await.unwrap();
    contact.identify("bob").await.unwrap();
    let action = session.bodies(IDENTIFY)[1]["action"].clone();
    assert_eq!(action["named_user_id"], "bob");
    assert_ne!(action["contact_id"], "contact-ann");
    assert_ne!(action["contact_id"], "anon");
    assert_eq!(contact.named_user_id(), Some("bob".into()));
    assert!(conflicts.recv().now_or_never().is_none());
}

#[tokio::test]
async fn a_blank_named_user_is_rejected() {
    let session = Session::with_channel().await;
    let outcome = session.identity.contact.identify(" ").await;
    assert!(matches!(outcome, Err(Error::Validation(_))));
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn operations_queued_offline_reach_the_contact_they_were_made_for() {
    let session = Session::new();
    let contact = &session.identity.contact;
    add_tag(&session, "anonymous");
    contact.identify("ann").await.unwrap();
    add_tag(&session, "for-ann");
    contact.reset().await.unwrap();
    add_tag(&session, "after-reset");
    contact.identify("bob").await.unwrap();
    add_tag(&session, "for-bob");

    let session = session.restart().await;
    session.identity.channel.create().await.unwrap();
    settle().await;
    assert_eq!(
        session.trace(),
        [
            "POST /api/web-channels",
            "resolve",
            "POST /api/contacts/anon",
            "identify",
            "POST /api/contacts/contact-ann",
            "reset",
            "POST /api/contacts/fresh",
            "identify",
            "POST /api/contacts/contact-bob",
        ]
    );
    let tags = [
        ("anon", "anonymous"),
        ("contact-ann", "for-ann"),
        ("fresh", "after-reset"),
        ("contact-bob", "for-bob"),
    ];
    for (id, tag) in tags {
        assert_eq!(
            session.bodies(&format!("/api/contacts/{id}")),
            [tagged(tag)]
        );
    }
}

#[tokio::test]
async fn edits_that_failed_are_not_sent_to_the_next_user() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    contact.identify("ann").await.unwrap();
    session.answer("/api/contacts/contact-ann", 503, json!({}));
    add_tag(&session, "for-ann");
    settle().await;
    let outcome = contact.identify("bob").await;
    assert_eq!(outcome.unwrap_err().status(), Some(503));
    session.recover();
    session.pass(600).await;
    assert_eq!(contact.named_user_id(), Some("bob".into()));
    let to_ann = session.bodies("/api/contacts/contact-ann");
    assert_eq!(to_ann.last(), Some(&tagged("for-ann")));
    assert_eq!(session.sent("/api/contacts/contact-bob").len(), 0);
}

#[tokio::test]
async fn a_failed_identify_is_retried_and_blocks_what_follows() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    session.answer(IDENTIFY, 503, json!({}));
    let outcome = contact.identify("ann").await;
    assert_eq!(outcome.unwrap_err().status(), Some(503));
    add_tag(&session, "for-ann");
    session.pass(1).await;
    assert_eq!(session.sent("/api/contacts/contact-ann").len(), 0);
    assert_eq!(
        session.identity.contact().await.unwrap_err().status(),
        Some(503)
    );

    session.recover();
    session.pass(10).await;
    assert_eq!(contact.named_user_id(), Some("ann".into()));
    assert_eq!(
        session.bodies("/api/contacts/contact-ann"),
        [tagged("for-ann")]
    );
}

#[tokio::test]
async fn a_refused_identify_is_dropped_with_the_edits_that_depended_on_it() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    session.answer_with(IDENTIFY, |_| {
        std::thread::yield_now();
        json_response(400, json!({}))
    });
    let identify = contact.identify("ann");
    let outcome = {
        let mut identify = Box::pin(identify);
        assert!((&mut identify).now_or_never().is_none());
        add_tag(&session, "for-ann");
        identify.await
    };
    assert_eq!(outcome.unwrap_err().status(), Some(400));
    session.recover();
    add_tag(&session, "for-anon");
    session.pass(1).await;
    assert_eq!(contact.named_user_id(), None);
    assert_eq!(session.bodies(ANON), [tagged("for-anon")]);
    assert_eq!(session.trace(), ["identify", "POST /api/contacts/anon"]);
}

#[tokio::test]
async fn giving_up_the_wait_does_not_cancel_the_identify() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    assert!(contact.identify("ann").now_or_never().is_none());
    settle().await;
    assert_eq!(contact.named_user_id(), Some("ann".into()));
}

#[tokio::test]
async fn reset_without_a_channel_starts_a_new_local_contact() {
    let session = Session::new();
    let contact = &session.identity.contact;
    let before = contact.id();
    contact.reset().await.unwrap();
    assert_ne!(contact.id(), before);
    session.identity.channel.create().await.unwrap();
    settle().await;
    assert_eq!(session.trace(), ["POST /api/web-channels", "resolve"]);
}

#[tokio::test]
async fn reset_leaves_the_named_user_and_reports_what_was_known() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    let mut conflicts = contact.conflicts();
    contact.identify("ann").await.unwrap();
    add_tag(&session, "vip");
    settle().await;
    contact
        .associate_channel(ChannelPlatform::Ios, "ios-1")
        .await
        .unwrap();
    contact.reset().await.unwrap();

    let last = session.bodies(IDENTIFY).pop().unwrap();
    assert_eq!(last["action"], json!({ "type": "reset" }));
    let info = session.identity.contact().await.unwrap();
    assert_eq!(info.contact_id.as_str(), "fresh");
    assert_eq!(info.named_user_id, None);

    let conflict = conflicts.recv().await.unwrap();
    assert_eq!(conflict.named_user_id, Some(NamedUserId::from("ann")));
    assert_eq!(only_tag(&conflict.edits), ["vip"]);
    assert_eq!(conflict.associated_channels[0].channel_id, "ios-1");
}

#[tokio::test]
async fn losing_anonymous_data_to_an_existing_user_is_a_conflict() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    let mut conflicts = contact.conflicts();
    add_tag(&session, "cart");
    settle().await;
    contact.identify("ann").await.unwrap();
    let conflict = conflicts.recv().await.unwrap();
    assert_eq!(conflict.named_user_id, None);
    assert_eq!(only_tag(&conflict.edits), ["cart"]);
}

#[tokio::test]
async fn keeping_the_contact_or_having_no_data_is_not_a_conflict() {
    let session = Session::with_channel().await;
    let mut conflicts = session.identity.contact.conflicts();
    session.identity.contact.identify("ann").await.unwrap();
    assert!(conflicts.recv().now_or_never().is_none());

    let session = Session::with_channel().await;
    let mut conflicts = session.identity.contact.conflicts();
    add_tag(&session, "cart");
    settle().await;
    session.answer(IDENTIFY, 200, contact("anon", false));
    session.identity.contact.identify("ann").await.unwrap();
    assert!(conflicts.recv().now_or_never().is_none());
}

#[tokio::test]
async fn a_contact_replaced_by_the_server_is_a_conflict_and_old_edits_stay_with_it() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    session.pass(2 * 3600).await;
    let mut conflicts = session.identity.contact.conflicts();
    session.answer("/api/contacts/contact-ann", 503, json!({}));
    add_tag(&session, "late");
    settle().await;
    session.answer(IDENTIFY, 200, contact("other", true));
    session.identity.contact_token().await.unwrap();

    let conflict = conflicts.recv().await.unwrap();
    assert_eq!(conflict.named_user_id, Some("ann".into()));
    assert_eq!(only_tag(&conflict.edits), ["late"]);
    assert_eq!(session.identity.contact.id(), Some("other".into()));
    assert_eq!(session.identity.contact.named_user_id(), None);
    session.pass(600).await;
    assert_eq!(session.sent("/api/contacts/other").len(), 0);
}

#[tokio::test]
async fn an_edit_does_not_join_one_that_waits_for_the_contact_before() {
    let session = Session::with_channel().await;
    let identity = &session.identity;
    identity.contact.identify("ann").await.unwrap();
    session.pass(2 * 3600).await;
    session.answer("/api/contacts/contact-ann", 503, json!({}));
    add_tag(&session, "for-ann");
    settle().await;
    session.answer(IDENTIFY, 200, contact("other", true));
    identity.contact_token().await.unwrap();
    assert_eq!(identity.contact.id(), Some("other".into()));
    add_tag(&session, "for-other");

    session.recover();
    session.harness.transport.clear();
    session.pass(600).await;
    assert_eq!(
        session.bodies("/api/contacts/contact-ann"),
        [tagged("for-ann")]
    );
    assert_eq!(session.bodies("/api/contacts/other"), [tagged("for-other")]);
}

#[tokio::test]
async fn the_token_is_reused_until_it_is_about_to_expire() {
    let session = Session::with_channel().await;
    let identity = &session.identity;
    let anonymous = ("anon".into(), "token-of-anon".to_owned());
    assert_eq!(identity.contact_token().await, Ok(anonymous));
    session.pass(3600 - 31).await;
    identity.contact_token().await.unwrap();
    assert_eq!(session.trace(), Vec::<String>::new());
    session.pass(1).await;
    identity.contact_token().await.unwrap();
    assert_eq!(session.trace(), ["resolve"]);
}

#[tokio::test]
async fn a_rejected_token_is_replaced_and_others_are_left_alone() {
    let session = Session::with_channel().await;
    let identity = &session.identity;
    identity.expire_contact_token("some older token").await;
    identity.contact_token().await.unwrap();
    assert_eq!(session.trace(), Vec::<String>::new());
    identity.expire_contact_token("token-of-anon").await;
    let (first, second) = futures::join!(identity.contact_token(), identity.contact_token());
    assert_eq!(first, second);
    assert_eq!(session.trace(), ["resolve"]);
}

#[tokio::test]
async fn a_token_that_lives_shorter_than_the_margin_is_still_handed_out() {
    let session = Session::with_channel().await;
    session.identity.expire_contact_token("token-of-anon").await;
    let mut answer = contact("anon", true);
    answer["token_expires_in"] = json!(1000);
    session.answer(IDENTIFY, 200, answer);
    assert!(session.identity.contact_token().await.is_ok());
    assert_eq!(session.trace(), ["resolve"]);
}

#[tokio::test]
async fn token_failures_reach_the_caller() {
    let session = Session::with_channel().await;
    session.identity.expire_contact_token("token-of-anon").await;
    for status in [503, 403] {
        session.answer(IDENTIFY, status, json!({}));
        let error = session.identity.contact_token().await.unwrap_err();
        assert_eq!(error.status(), Some(status));
    }
    session.answer(IDENTIFY, 200, json!({ "ok": true }));
    let error = session.identity.contact_token().await.unwrap_err();
    assert!(matches!(error, Error::InvalidResponse(_)));
}

#[tokio::test]
async fn an_identified_contact_survives_a_restart_without_a_request() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    let session = session.restart().await;
    let info = session.identity.contact().await.unwrap();
    assert_eq!(info.contact_id.as_str(), "contact-ann");
    assert_eq!(info.named_user_id, Some("ann".into()));
    settle().await;
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn turning_contacts_off_resets_the_contact_once() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    let mut conflicts = contact.conflicts();
    contact.identify("ann").await.unwrap();
    session.answer("/api/contacts/contact-ann", 503, json!({}));
    add_tag(&session, "late");
    settle().await;
    session.recover();
    session.harness.transport.clear();

    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    session.pass(3600).await;
    assert_eq!(session.trace(), ["reset"]);
    let off = Error::FeatureDisabled(Feature::Contacts);
    assert_eq!(contact.identify("bob").await, Err(off.clone()));
    assert_eq!(contact.reset().await, Err(off.clone()));
    assert_eq!(session.identity.contact().await, Err(off.clone()));
    assert_eq!(session.identity.contact_token().await, Err(off));
    assert_eq!(contact.id(), None);
    assert!(conflicts.recv().now_or_never().is_none());

    let session = session.restart().await;
    settle().await;
    assert_eq!(session.trace(), Vec::<String>::new());

    let privacy = &session.harness.context.privacy;
    privacy.enable([Feature::Contacts]).unwrap();
    settle().await;
    // The token of the reset ran out within the hour.
    assert_eq!(session.trace(), ["resolve"]);
    assert_eq!(session.identity.contact.named_user_id(), None);
}

#[tokio::test]
async fn contacts_that_come_back_stay_with_the_contact_of_the_reset() {
    let session = Session::with_channel().await;
    session.identity.contact.identify("ann").await.unwrap();
    let privacy = session.harness.context.privacy.clone();
    privacy.disable([Feature::Contacts]).unwrap();
    settle().await;
    session.harness.transport.clear();
    // Contacts are off already, so neither of these gives up a contact.
    privacy.set_data_collection_enabled(false).unwrap();
    settle().await;
    assert_eq!(session.trace(), Vec::<String>::new());
    let session = session.restart().await;
    settle().await;
    assert_eq!(session.identity.contact.id(), None);

    let privacy = session.harness.context.privacy.clone();
    privacy.enable([Feature::Contacts]).unwrap();
    settle().await;
    assert_eq!(session.identity.contact.id(), Some(ContactId::new("fresh")));
    let fresh = ("fresh".into(), "token-of-fresh".to_owned());
    assert_eq!(session.identity.contact_token().await, Ok(fresh));
    assert!(session.sent(IDENTIFY).is_empty(), "{:?}", session.trace());

    privacy.disable([Feature::Contacts]).unwrap();
    settle().await;
    assert_eq!(session.bodies(IDENTIFY).len(), 1, "{:?}", session.trace());
}

#[tokio::test]
async fn turning_contacts_off_during_an_identify_ends_with_a_reset() {
    let session = Session::with_channel().await;
    let privacy = session.harness.context.privacy.clone();
    session.answer_with(IDENTIFY, move |request| {
        privacy.disable([Feature::Contacts])?;
        let action = airship_core::testing::json_body(request)["action"]["type"].clone();
        json_response(200, contact("x", action == "reset"))
    });
    let _ = session.identity.contact.identify("ann").await;
    settle().await;
    assert_eq!(session.trace(), ["identify", "reset"]);
    let stored = session.stored("channel.contact");
    assert_eq!(stored["named_user"], json!(null));
    assert_eq!(stored["ops"], json!([]));
}

#[tokio::test]
async fn a_caller_waiting_for_the_contact_is_told_when_contacts_are_turned_off() {
    let session = Session::new();
    let waiting = session.identity.clone();
    let waiting = tokio::spawn(async move { waiting.contact().await });
    settle().await;
    assert!(!waiting.is_finished());
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    assert_eq!(
        waiting.await.unwrap(),
        Err(Error::FeatureDisabled(Feature::Contacts))
    );
}

#[tokio::test]
async fn the_name_of_a_user_who_moves_on_after_thirty_days_is_still_reported() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    contact.identify("ann").await.unwrap();
    add_tag(&session, "vip");
    session.pass(31 * 24 * 3600).await;
    assert_eq!(contact.named_user_id(), None);
    let mut conflicts = contact.conflicts();
    contact.identify("bob").await.unwrap();
    let conflict = conflicts.recv().await.unwrap();
    assert_eq!(conflict.named_user_id, Some("ann".into()));
    assert_eq!(only_tag(&conflict.edits), ["vip"]);
}

#[tokio::test]
async fn a_contact_that_changed_while_contacts_were_off_is_announced_when_they_are_back() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    contact.identify("ann").await.unwrap();
    let mut changes = contact.changes();
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    session.pass(600).await;
    assert!(changes.recv().now_or_never().is_none());

    privacy.enable([Feature::Contacts]).unwrap();
    let change = changes.recv().now_or_never().flatten().unwrap();
    assert_eq!(change.named_user_id, None);
    assert_ne!(change.contact_id.as_str(), "contact-ann");
}
