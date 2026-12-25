#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use airship_core::{Feature, seams::Identity};
use futures::{FutureExt, StreamExt};
use serde_json::{Value, json};
use support::{Session, settle};

const LAG: Duration = Duration::from_secs(10 * 60);

fn tags(session: &Session) -> Value {
    session.identity.audience_overrides().tags.into()
}

fn tag(session: &Session, tag: &str) {
    let editor = session.identity.contact.edit_tags();
    editor.add("crm", [tag]).apply().unwrap();
}

#[tokio::test]
async fn edits_count_as_recent_until_the_server_has_had_time_to_apply_them() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    channel.edit_tags().add("plan", ["pro"]).apply().unwrap();
    channel.edit_attributes().remove("city").apply().unwrap();
    tag(&session, "gold");
    let expected = json!({ "add": { "plan": ["pro"], "crm": ["gold"] } });
    assert_eq!(tags(&session), expected, "queued");

    session.pass(1).await;
    let session = session.restart().await;
    assert_eq!(tags(&session), expected, "delivered, after a restart");
    let attributes = session.identity.audience_overrides().attributes;
    assert_eq!(attributes[0]["key"], "city");
    assert_eq!(attributes[0]["action"], "remove");

    session.harness.clock.advance(LAG);
    assert_eq!(session.identity.audience_overrides(), Default::default());
}

#[tokio::test]
async fn the_edits_of_another_contact_are_not_mentioned() {
    let session = Session::with_channel().await;
    tag(&session, "gold");
    session.pass(1).await;
    session.identity.contact.reset().await.unwrap();
    assert_eq!(tags(&session), json!({}));
}

#[tokio::test]
async fn turning_tags_off_forgets_recent_edits() {
    let session = Session::with_channel().await;
    tag(&session, "gold");
    session.pass(1).await;
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::TagsAndAttributes]).unwrap();
    settle().await;
    assert_eq!(tags(&session), json!({}));
}

#[tokio::test]
async fn contact_changes_are_announced_once_each() {
    let session = Session::with_channel().await;
    let contact = &session.identity.contact;
    let mut changes = contact.changes();
    contact.identify("ann").await.unwrap();
    contact.identify("ann").await.unwrap();
    contact.reset().await.unwrap();

    let ann = changes.next().await.unwrap();
    assert_eq!(ann.contact_id.as_str(), "contact-ann");
    assert_eq!(ann.named_user_id.unwrap().as_str(), "ann");
    let fresh = changes.next().await.unwrap();
    assert_eq!(fresh.contact_id.as_str(), "fresh");
    assert_eq!(changes.next().now_or_never(), None);
}

#[tokio::test]
async fn the_edits_of_a_contact_that_is_being_replaced_are_not_mentioned() {
    let session = Session::with_channel().await;
    tag(&session, "gold");
    session.pass(1).await;
    session.answer("/api/contacts/identify", 503, json!({}));
    let _ = session.identity.contact.identify("ann").await;
    tag(&session, "silver");
    assert_eq!(tags(&session), json!({ "add": { "crm": ["silver"] } }));
}
