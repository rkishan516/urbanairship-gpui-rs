//! The channel, the contact and their data.

use airship::{EmailOptions, Scope, SmsSender, SmsValidation};
use serde_json::json;

use crate::support::App;

#[tokio::test]
async fn changes_to_the_channel_and_the_contact_arrive() {
    let app = App::registered().await;
    let channel = app.airship.channel();
    let contact = app.airship.contact();
    app.wait_for(contact.identify("ada")).await.unwrap();

    channel
        .edit_tags()
        .add("device", ["islander"])
        .add("ferry", ["commuter"])
        .apply()
        .unwrap();
    channel
        .edit_attributes()
        .set("seat", "14A")
        .apply()
        .unwrap();
    channel
        .subscriptions()
        .edit()
        .subscribe("sailing_delays")
        .apply()
        .unwrap();
    contact
        .edit_tags()
        .add("loyalty", ["gold"])
        .apply()
        .unwrap();
    contact
        .edit_attributes()
        .set("points", 120)
        .apply()
        .unwrap();
    contact
        .subscriptions()
        .edit()
        .subscribe("fare_deals", Scope::Web)
        .apply()
        .unwrap();

    app.until_true("channel data", || {
        let channel = app.channel();
        channel
            .tags
            .get("device")
            .is_some_and(|it| it.contains("islander"))
            && channel
                .tags
                .get("ferry")
                .is_some_and(|it| it.contains("commuter"))
            && channel.attributes.get("seat") == Some(&json!("14A"))
            && channel.subscription_lists.contains("sailing_delays")
    })
    .await;
    app.until_true("contact data", || {
        app.contact().is_some_and(|contact| {
            contact.named_user_id.as_deref() == Some("ada")
                && contact
                    .tags
                    .get("loyalty")
                    .is_some_and(|it| it.contains("gold"))
                && contact.attributes.get("points") == Some(&json!("120"))
                && contact.subscription_lists.contains_key("fare_deals")
        })
    })
    .await;
    let lists = app.wait_for(channel.subscriptions().list()).await.unwrap();
    assert_eq!(lists, ["sailing_delays"]);
    app.finish().await;
}

#[tokio::test]
async fn addresses_join_the_contact() {
    let app = App::registered().await;
    let contact = app.airship.contact();
    app.wait_for(contact.identify("ada")).await.unwrap();

    let email = contact.register_email("ada@ferry.example", EmailOptions::default());
    let email = app.wait_for(email).await.unwrap();
    let phone = app
        .wait_for(contact.validate_sms("4155550100", SmsSender::Prefix("+1".into())))
        .await
        .unwrap();
    let SmsValidation::Valid { msisdn } = phone else {
        panic!("a valid number was refused");
    };
    let sms = app
        .wait_for(contact.register_sms(&msisdn, "17372004196"))
        .await
        .unwrap();

    let channels: Vec<_> = app.contact().unwrap().channels;
    for id in [email, sms] {
        assert!(
            channels.iter().any(|it| it.channel_id == id),
            "{channels:?}"
        );
    }
    app.finish().await;
}

#[tokio::test]
async fn a_reset_leaves_the_user_behind() {
    let app = App::registered().await;
    let contact = app.airship.contact();
    app.wait_for(contact.identify("ada")).await.unwrap();
    let ada = app.wait_for(contact.settled()).await.unwrap();
    app.wait_for(contact.reset()).await.unwrap();
    let anonymous = app.wait_for(contact.settled()).await.unwrap();
    assert_ne!(ada.contact_id, anonymous.contact_id);
    assert_eq!(contact.named_user_id(), None);
    app.finish().await;
}
