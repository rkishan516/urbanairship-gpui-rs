//! Listing the contact's addresses, asking for confirmation again and removing them.

#![allow(clippy::unwrap_used)]

mod support;

use airship_channel::{ChannelPlatform, CommercialConsent, ContactChannel, EmailOptions};
use airship_core::{Error, Feature, testing::json_response};
use futures::{FutureExt, StreamExt};
use serde_json::{Value, json};
use support::{Session, settle};

const REGISTER: &str = "/api/channels/restricted/";
const LIST: &str = "/api/contacts/associated_types/";
const REMOVE: &str = "/api/contacts/disassociate/";
const RESEND: &str = "/api/channels/resend";

async fn session(listed: Value) -> Session {
    let session = Session::with_channel().await;
    session.answer(REGISTER, 200, json!({ "ok": true, "channel_id": "new-1" }));
    session.answer(LIST, 200, json!({ "ok": true, "channels": listed }));
    session
}

fn ann() -> Value {
    json!({
        "type": "email", "channel_id": "mail-1", "email_address": "a**@shop.example",
        "commercial_opted_in": "2026-01-01T00:00:00",
    })
}

fn channel(platform: ChannelPlatform, id: &str, address: &str, opted_in: bool) -> ContactChannel {
    ContactChannel {
        platform,
        channel_id: id.into(),
        address: address.into(),
        sender: (platform == ChannelPlatform::Sms).then(|| "54321".into()),
        is_opted_in: opted_in,
    }
}

async fn ids(session: &Session) -> Vec<String> {
    let channels = session.identity.contact.channels().await.unwrap();
    channels.into_iter().map(|c| c.channel_id).collect()
}

fn token(session: &Session, path: &str) -> Vec<String> {
    let header = |request: airship_core::HttpRequest| {
        let mut headers = request.headers.into_iter();
        let found = headers.find(|(name, _)| name.eq_ignore_ascii_case("authorization"));
        found.map(|(_, value)| value).unwrap_or_default()
    };
    session.sent(path).into_iter().map(header).collect()
}

#[tokio::test]
async fn the_addresses_of_the_contact_are_listed_with_its_own_token() {
    let session = session(json!([
        ann(),
        { "type": "email", "channel_id": "mail-2", "email_address": "b**@shop.example",
          "commercial_opted_in": "2026-01-01T00:00:00",
          "commercial_opted_out": "2026-01-02T00:00:00" },
        { "type": "email", "channel_id": "mail-3", "email_address": "c**@shop.example" },
        { "type": "sms", "channel_id": "sms-1", "msisdn": "*******0100", "opt_in": true,
          "sender": "54321" },
    ]))
    .await;
    let email = ChannelPlatform::Email;
    assert_eq!(
        session.identity.contact.channels().await.unwrap(),
        [
            channel(email, "mail-1", "a**@shop.example", true),
            channel(email, "mail-2", "b**@shop.example", false),
            channel(email, "mail-3", "c**@shop.example", false),
            channel(ChannelPlatform::Sms, "sms-1", "*******0100", true),
        ]
    );
    assert_eq!(
        session.trace(),
        ["GET /api/contacts/associated_types/anon".to_owned()]
    );
    assert_eq!(token(&session, LIST), ["Bearer token-of-anon"]);
}

#[tokio::test]
async fn an_address_that_cannot_be_read_does_not_hide_the_others() {
    let session = session(json!([
        { "type": "email", "channel_id": 7 },
        { "type": "pigeon", "channel_id": "coop-1" },
        "mail-9",
        ann(),
    ]))
    .await;
    assert_eq!(ids(&session).await, ["mail-1"]);
}

#[tokio::test]
async fn a_new_address_is_listed_before_the_server_does_so() {
    let session = session(json!([ann()])).await;
    let contact = &session.identity.contact;
    let options = EmailOptions {
        commercial: CommercialConsent::DoubleOptIn,
        ..EmailOptions::default()
    };
    contact
        .register_email("bob@shop.example", options)
        .await
        .unwrap();
    session.answer(REGISTER, 200, json!({ "ok": true, "channel_id": "new-2" }));
    contact.register_sms("15035550100", "54321").await.unwrap();
    let channels = contact.channels().await.unwrap();
    assert_eq!(
        channels[1..],
        [
            channel(ChannelPlatform::Email, "new-1", "b**@shop.example", false),
            channel(ChannelPlatform::Sms, "new-2", "*******0100", false),
        ]
    );

    // Once the server knows the address, its word counts.
    let confirmed = json!({
        "type": "email", "channel_id": "new-1", "email_address": "b**@shop.example",
        "commercial_opted_in": "2026-01-01T00:00:00",
    });
    session.answer(LIST, 200, json!({ "channels": [confirmed] }));
    let channels = contact.channels().await.unwrap();
    assert!(channels[0].is_opted_in);
    assert_eq!(ids(&session).await, ["new-1", "new-2"]);

    session.pass(600).await;
    assert_eq!(ids(&session).await, ["new-1"]);
}

#[tokio::test]
async fn an_address_registered_before_the_app_has_a_channel_stays_listed() {
    let session = Session::new();
    session.answer(REGISTER, 200, json!({ "ok": true, "channel_id": "new-1" }));
    session.answer(LIST, 200, json!({ "channels": [] }));
    let contact = &session.identity.contact;
    contact.register_sms("1503", "54321").await.unwrap();
    assert_eq!(ids(&session).await, ["new-1"]);
    assert_eq!(session.sent(LIST).len(), 0);

    session.identity.channel.create().await.unwrap();
    assert_eq!(ids(&session).await, ["new-1"]);
    assert_eq!(session.sent(LIST).len(), 1);
}

#[tokio::test]
async fn a_removed_address_is_gone_until_it_is_added_again() {
    let session = session(json!([ann()])).await;
    let contact = &session.identity.contact;
    let email = ChannelPlatform::Email;
    contact.disassociate_channel(email, "mail-1").await.unwrap();
    assert_eq!(
        session.bodies(&format!("{REMOVE}anon")),
        [json!({ "channel_id": "mail-1", "channel_type": "email", "opt_out": true })]
    );
    assert_eq!(token(&session, REMOVE), ["Bearer token-of-anon"]);
    assert_eq!(ids(&session).await, Vec::<String>::new());

    contact.associate_channel(email, "mail-1").await.unwrap();
    assert_eq!(ids(&session).await, ["mail-1"]);
}

#[tokio::test]
async fn an_address_whose_removal_failed_stays_listed() {
    let session = session(json!([ann()])).await;
    session.answer(REMOVE, 503, json!({}));
    let contact = &session.identity.contact;
    let removed = contact.disassociate_channel(ChannelPlatform::Email, "mail-1");
    assert_eq!(removed.await.unwrap_err().status(), Some(503));
    assert_eq!(ids(&session).await, ["mail-1"]);
}

#[tokio::test]
async fn a_removed_address_is_not_part_of_a_later_conflict() {
    let session = session(json!([])).await;
    let contact = &session.identity.contact;
    let mut conflicts = contact.conflicts();
    contact.register_sms("1503", "54321").await.unwrap();
    contact.register_sms("1504", "54321").await.unwrap();
    contact
        .associate_channel(ChannelPlatform::Open, "till")
        .await
        .unwrap();
    let removed = contact.disassociate_channel(ChannelPlatform::Sms, "new-1");
    removed.await.unwrap();
    contact.identify("ann").await.unwrap();
    let conflict = conflicts.next().await.unwrap();
    let left: Vec<_> = conflict
        .associated_channels
        .iter()
        .map(|c| c.channel_id.as_str())
        .collect();
    assert_eq!(left, ["till"]);
}

#[tokio::test]
async fn a_rejected_token_is_renewed_once() {
    let session = session(json!([ann()])).await;
    session.answer(LIST, 401, json!({}));
    let error = session.identity.contact.channels().await.unwrap_err();
    assert_eq!(error.status(), Some(401));
    let get = "GET /api/contacts/associated_types/anon";
    assert_eq!(session.trace(), [get, "resolve", get]);
}

#[tokio::test]
async fn the_addresses_of_a_contact_that_left_meanwhile_are_not_returned() {
    let session = session(json!([])).await;
    let login = session.identity.contact.clone();
    session.answer_with(&format!("{LIST}anon"), move |_| {
        // Another user logs in while the request is under way.
        let _ = login.identify("bob").now_or_never();
        json_response(200, json!({ "channels": [ann()] }))
    });
    assert_eq!(ids(&session).await, Vec::<String>::new());
    assert_eq!(
        session.trace(),
        [
            "GET /api/contacts/associated_types/anon",
            "identify",
            "GET /api/contacts/associated_types/contact-bob",
        ]
    );
}

#[tokio::test]
async fn the_confirmation_message_can_be_sent_again() {
    let session = session(json!([])).await;
    let contact = &session.identity.contact;
    contact
        .resend_opt_in(ChannelPlatform::Email, "mail-1")
        .await
        .unwrap();
    assert_eq!(
        session.bodies(RESEND),
        [json!({ "channel_id": "mail-1", "channel_type": "email" })]
    );
    assert_ne!(token(&session, RESEND), ["Bearer token-of-anon"]);

    let web = contact.resend_opt_in(ChannelPlatform::Web, "web-1").await;
    let blank = contact.resend_opt_in(ChannelPlatform::Sms, " ").await;
    for outcome in [web, blank] {
        assert!(matches!(outcome, Err(Error::Validation(_))));
    }
    assert_eq!(session.sent(RESEND).len(), 1);
}

#[tokio::test]
async fn nothing_is_asked_while_contacts_are_off() {
    let session = session(json!([ann()])).await;
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    settle().await;
    session.harness.transport.clear();
    let contact = &session.identity.contact;
    let sms = ChannelPlatform::Sms;
    let off = Error::FeatureDisabled(Feature::Contacts);
    assert_eq!(contact.channels().await, Err(off.clone()));
    assert_eq!(contact.resend_opt_in(sms, "1").await, Err(off.clone()));
    assert_eq!(contact.disassociate_channel(sms, "1").await, Err(off));
    assert_eq!(session.trace(), Vec::<String>::new());
}
