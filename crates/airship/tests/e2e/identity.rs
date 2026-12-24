//! The channel, the contact and their data.

use std::time::Duration;

use airship::{ChannelPlatform, CustomEvent, EmailOptions, Scope, SmsSender, SmsValidation};
use serde_json::json;

use crate::support::{App, World};

/// An app whose contact is anonymous and confirmed, and that has gone offline since.
async fn offline_visitor(world: &World) -> App {
    let app = world.launch();
    app.create_channel().await;
    app.wait_for(app.airship.contact().settled()).await.unwrap();
    world.network.disconnect();
    app
}

async fn identify_offline(app: &App, name: &str) {
    let outcome = app.wait_for(app.airship.contact().identify(name)).await;
    assert!(outcome.is_err_and(|error| error.is_retryable()));
}

async fn track(app: &App, name: &str) {
    let analytics = app.airship.analytics();
    app.wait_for(analytics.track(CustomEvent::new(name)))
        .await
        .unwrap();
}

/// The contact the server got the event under, once it has it.
async fn contact_of_event(app: &App, name: &str) -> String {
    let sent = || {
        app.server
            .requests_to("/warp9/")
            .into_iter()
            .find_map(|it| {
                let events = it.body.as_array()?;
                let event = events.iter().find(|it| it["data"]["event_name"] == name)?;
                let contact = event["data"]["device"]["contact_id"].as_str()?.to_owned();
                assert_eq!(it.header("x-ua-contact-id"), Some(contact.as_str()));
                Some(contact)
            })
    };
    app.until_true(name, || sent().is_some()).await;
    sent().unwrap()
}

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
    for id in [&email, &sms] {
        assert!(
            channels.iter().any(|it| it.channel_id == *id),
            "{channels:?}"
        );
    }

    let listed = async || -> Vec<(String, String)> {
        let channels = app.wait_for(contact.channels()).await.unwrap();
        let named = channels.into_iter().map(|it| (it.channel_id, it.address));
        named.collect()
    };
    let [first, second] = &listed().await[..] else {
        panic!("two addresses were expected");
    };
    assert_eq!(*first, (email.clone(), "a**@ferry.example".into()));
    assert_eq!(*second, (sms.clone(), "*******0100".into()));
    app.wait_for(contact.resend_opt_in(ChannelPlatform::Sms, &sms))
        .await
        .unwrap();
    app.wait_for(contact.disassociate_channel(ChannelPlatform::Email, &email))
        .await
        .unwrap();
    assert_eq!(&listed().await[..], std::slice::from_ref(second));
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

#[tokio::test]
async fn an_event_belongs_to_the_user_of_that_moment_although_another_one_follows() {
    let world = World::new().await;
    let app = offline_visitor(&world).await;
    identify_offline(&app, "ada").await;
    track(&app, "ada_event").await;
    identify_offline(&app, "bob").await;
    track(&app, "bob_event").await;
    world.network.connect();
    app.until_true("both logins", || {
        let users = app.server.named_users();
        users.contains_key("ada") && users.contains_key("bob")
    })
    .await;
    // Reports that found no contact pause for a minute.
    app.clock.advance(Duration::from_secs(61));

    let ada = contact_of_event(&app, "ada_event").await;
    let bob = contact_of_event(&app, "bob_event").await;
    let users = app.server.named_users();
    assert_eq!((&ada, &bob), (&users["ada"], &users["bob"]));
    app.finish().await;
}

#[tokio::test]
async fn an_event_belongs_to_the_user_of_that_moment_although_a_reset_and_a_restart_follow() {
    let world = World::new().await;
    let app = offline_visitor(&world).await;
    identify_offline(&app, "ada").await;
    track(&app, "ada_event").await;
    let reset = app.wait_for(app.airship.contact().reset()).await;
    assert!(reset.is_err());
    track(&app, "visitor_event").await;
    let shutdown = app.airship.clone().shutdown(Duration::from_secs(5));
    assert!(app.wait_for(shutdown).await.is_err());
    drop(app);

    world.network.connect();
    let app = world.launch();
    let ada = contact_of_event(&app, "ada_event").await;
    let visitor = contact_of_event(&app, "visitor_event").await;
    let settled = app.wait_for(app.airship.contact().settled()).await.unwrap();
    assert_eq!(ada, app.server.named_users()["ada"]);
    assert_eq!(visitor, settled.contact_id.as_str());
    app.finish().await;
}

#[tokio::test]
async fn an_event_between_two_logins_belongs_to_the_first() {
    let app = App::registered().await;
    let contact = app.airship.contact();
    let analytics = app.airship.analytics();
    let all = async {
        tokio::join!(
            contact.identify("ada"),
            analytics.track(CustomEvent::new("ada_event")),
            contact.identify("bob"),
        )
    };
    let (ada, event, bob) = app.wait_for(all).await;
    assert!(ada.is_ok() && event.is_ok() && bob.is_ok());
    let ada = contact_of_event(&app, "ada_event").await;
    assert_eq!(ada, app.server.named_users()["ada"]);
    app.finish().await;
}
