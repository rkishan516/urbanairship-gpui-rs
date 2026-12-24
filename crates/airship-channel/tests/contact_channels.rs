//! Email, SMS and open channels, and the phone number check.

#![allow(clippy::unwrap_used)]

mod support;

use airship_channel::{
    ChannelPlatform, CommercialConsent, EmailOptions, SmsSender, SmsValidation, TrackingConsent,
};
use airship_core::{
    Error, Feature,
    testing::{TEST_EPOCH_MS, json_response},
};
use serde_json::{Value, json};
use support::{Session, settle};

const REGISTER: &str = "/api/channels/restricted/";
const AT: &str = "2026-01-01T00:00:00";

async fn session() -> Session {
    let session = Session::with_channel().await;
    session.answer(REGISTER, 200, json!({ "ok": true, "channel_id": "new-1" }));
    session
}

fn without_timezone(mut body: Value) -> Value {
    let holder = match body.get("channel") {
        Some(_) => &mut body["channel"],
        None => &mut body,
    };
    let timezone = holder.as_object_mut().unwrap().remove("timezone");
    assert!(timezone.is_some_and(|zone| zone.is_string()));
    body
}

#[tokio::test]
async fn registering_an_email_address_adds_it_to_the_contact() {
    let session = session().await;
    let options = EmailOptions {
        commercial: CommercialConsent::OptedIn(TEST_EPOCH_MS),
        transactional_opted_in_ms: Some(TEST_EPOCH_MS),
        open_tracking: Some(TrackingConsent::OptedIn(TEST_EPOCH_MS)),
        click_tracking: Some(TrackingConsent::OptedOut(TEST_EPOCH_MS)),
        properties: json!({ "place": "shop" }).as_object().cloned().unwrap(),
    };
    let contact = &session.identity.contact;
    let id = contact.register_email("ann@shop.example", options).await;
    assert_eq!(id.unwrap(), "new-1");
    assert_eq!(
        session.trace(),
        [
            "POST /api/channels/restricted/email",
            "POST /api/contacts/anon"
        ]
    );
    assert_eq!(
        without_timezone(session.bodies(REGISTER)[0].clone()),
        json!({
            "channel": {
                "type": "email",
                "address": "ann@shop.example",
                "commercial_opted_in": AT,
                "transactional_opted_in": AT,
                "open_tracking_opted_in": AT,
                "click_tracking_opted_out": AT,
                "locale_country": "US",
                "locale_language": "en",
            },
            "operation_metadata": { "source": "SDK" },
            "properties": { "place": "shop" },
        })
    );
    assert_eq!(
        session.bodies("/api/contacts/anon"),
        [json!({ "associate": [{ "channel_id": "new-1", "device_type": "email" }] })]
    );
}

#[tokio::test]
async fn double_opt_in_is_a_mode_without_a_commercial_date() {
    let session = session().await;
    let options = EmailOptions {
        commercial: CommercialConsent::DoubleOptIn,
        ..EmailOptions::default()
    };
    let contact = &session.identity.contact;
    contact
        .register_email("a@b.example", options)
        .await
        .unwrap();
    assert_eq!(
        without_timezone(session.bodies(REGISTER)[0].clone()),
        json!({
            "channel": {
                "type": "email",
                "address": "a@b.example",
                "locale_country": "US",
                "locale_language": "en",
            },
            "operation_metadata": { "source": "SDK" },
            "opt_in_mode": "double",
        })
    );
}

#[tokio::test]
async fn sms_and_open_channels_have_their_own_shapes() {
    let session = session().await;
    let contact = &session.identity.contact;
    contact.register_sms("15035550100", "54321").await.unwrap();
    let identifiers = [("model".to_owned(), "kiosk".to_owned())].into();
    let open = contact.register_open("addr-1", "till", identifiers);
    open.await.unwrap();
    let bodies = session.bodies(REGISTER);
    assert_eq!(
        without_timezone(bodies[0].clone()),
        json!({
            "msisdn": "15035550100", "sender": "54321",
            "locale_country": "US", "locale_language": "en",
        })
    );
    assert_eq!(
        without_timezone(bodies[1].clone()),
        json!({ "channel": {
            "type": "open",
            "address": "addr-1",
            "opt_in": true,
            "open": { "open_platform_name": "till", "identifiers": { "model": "kiosk" } },
            "locale_country": "US",
            "locale_language": "en",
        }})
    );
    let platforms: Vec<Value> = session
        .bodies("/api/contacts/anon")
        .iter()
        .map(|body| body["associate"][0]["device_type"].clone())
        .collect();
    assert_eq!(platforms, ["sms", "open"]);
}

#[tokio::test]
async fn registration_works_before_the_app_has_a_channel() {
    let session = Session::new();
    session.answer(REGISTER, 200, json!({ "ok": true, "channel_id": "new-1" }));
    let contact = &session.identity.contact;
    let local = contact.id().unwrap();
    contact.register_sms("1503", "54321").await.unwrap();
    let associate = format!("/api/contacts/{local}");
    assert_eq!(session.sent(&associate).len(), 1);

    contact.identify("ann").await.unwrap();
    let outcome = contact.register_sms("1503", "54321").await;
    assert_eq!(outcome, Err(Error::MissingChannel));
}

#[tokio::test]
async fn failures_are_reported_and_not_repeated() {
    let session = session().await;
    let contact = &session.identity.contact;
    session.answer(REGISTER, 503, json!({}));
    let error = contact.register_sms("1503", "54321").await.unwrap_err();
    assert_eq!(error.status(), Some(503));
    session.pass(3600).await;
    assert_eq!(session.sent(REGISTER).len(), 1);
    assert_eq!(session.sent("/api/contacts/anon").len(), 0);
}

#[tokio::test]
async fn blank_input_is_rejected_before_anything_is_sent() {
    let session = session().await;
    let contact = &session.identity.contact;
    let email = contact.register_email("", EmailOptions::default()).await;
    let sms = contact.register_sms("1503", " ").await;
    let open = contact.register_open("a", "", Default::default()).await;
    let associated = contact.associate_channel(ChannelPlatform::Web, "").await;
    for outcome in [email.err(), sms.err(), open.err(), associated.err()] {
        assert!(matches!(outcome, Some(Error::Validation(_))));
    }
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn contact_channels_need_the_contacts_feature() {
    let session = session().await;
    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    settle().await;
    session.harness.transport.clear();
    let contact = &session.identity.contact;
    let off = Error::FeatureDisabled(Feature::Contacts);
    let sender = SmsSender::Sender("1".into());
    assert_eq!(contact.register_sms("1", "2").await, Err(off.clone()));
    assert_eq!(contact.validate_sms("1", sender).await, Err(off));
    assert_eq!(session.trace(), Vec::<String>::new());
}

#[tokio::test]
async fn a_channel_registered_while_contacts_go_off_is_not_tied_to_the_user() {
    let session = session().await;
    let privacy = session.harness.context.privacy.clone();
    session.answer_with(REGISTER, move |_| {
        privacy.disable([Feature::Contacts]).unwrap();
        json_response(200, json!({ "ok": true, "channel_id": "sms-1" }))
    });
    let outcome = session.identity.contact.register_sms("1503", "1").await;
    assert_eq!(outcome, Err(Error::FeatureDisabled(Feature::Contacts)));
    assert_eq!(session.sent(REGISTER).len(), 1);
    assert_eq!(session.sent("/api/contacts/contact").len(), 0);
}

#[tokio::test]
async fn phone_numbers_are_checked_by_the_server() {
    let session = Session::new();
    let contact = &session.identity.contact;
    let path = "/api/channels/sms/format";
    session.answer(path, 200, json!({ "valid": true, "msisdn": "15035550100" }));
    let valid = contact.validate_sms("503 555 0100", SmsSender::Sender("54321".into()));
    assert_eq!(
        valid.await.unwrap(),
        SmsValidation::Valid {
            msisdn: "15035550100".into()
        }
    );
    session.answer(path, 200, json!({ "valid": false }));
    let invalid = contact.validate_sms("503", SmsSender::Prefix("+1".into()));
    assert_eq!(invalid.await.unwrap(), SmsValidation::Invalid);
    assert_eq!(
        session.bodies(path),
        [
            json!({ "msisdn": "503 555 0100", "sender": "54321" }),
            json!({ "msisdn": "503", "prefix": "+1" }),
        ]
    );
}
