//! What analytics sends.

use std::time::Duration;

use airship::{CustomEvent, Error, Feature};
use airship_core::clock::iso8601;

use crate::support::{App, World, field};

#[tokio::test]
async fn events_arrive_with_the_ids_of_channel_and_contact() {
    let app = App::registered().await;
    app.wait_for(app.airship.contact().identify("ada"))
        .await
        .unwrap();
    let event = CustomEvent::new("ticket_bought").value(12.5);
    app.wait_for(app.airship.analytics().track(event))
        .await
        .unwrap();
    app.wait_for(app.airship.track_screen("tickets"))
        .await
        .unwrap();
    app.wait_for(app.airship.clear_screen()).await.unwrap();

    let events = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&events, "/data/event_name"), ["ticket_bought"]);
    let screens = app.until_events("screen_tracking", 1).await;
    assert_eq!(field(&screens, "/data/screen"), ["tickets"]);
    let requests = app.server.requests_to("/warp9/");
    let request = requests.last().unwrap();
    let contact_id = app.airship.contact().id().unwrap();
    assert_eq!(request.header("x-ua-device-family"), Some("web"));
    assert_eq!(
        request.header("x-ua-channel-id"),
        Some(app.channel().id.as_str())
    );
    assert_eq!(request.header("x-ua-contact-id"), Some(contact_id.as_str()));
    assert!(request.header("x-ua-sent-at").is_some());
    app.finish().await;
}

#[tokio::test]
async fn the_web_sdks_error_kinds_can_be_told_apart() {
    let world = World::new().await;
    let app = world.launch();
    let invalid = CustomEvent::new("");
    let error = app.wait_for(app.airship.analytics().track(invalid)).await;
    assert!(matches!(error, Err(Error::Validation(_))), "{error:?}");

    let list = app.airship.contact().subscriptions();
    app.airship.privacy().disable([Feature::Contacts]).unwrap();
    let error = app.wait_for(list.list()).await;
    assert!(matches!(error, Err(Error::FeatureDisabled(_))), "{error:?}");
    app.finish().await;
}

#[tokio::test]
async fn an_event_names_the_url_the_app_reported_last() {
    let app = App::registered().await;
    let track = async |name: &str| {
        let tracked = app.airship.analytics().track(CustomEvent::new(name));
        app.wait_for(tracked).await.unwrap();
    };
    track("before").await;
    let cart = "https://app.example/cart?step=2#pay";
    app.airship.set_url(&cart.parse().unwrap());
    track("after").await;

    let events = app.until_events("enhanced_custom_event", 2).await;
    assert_eq!(field(&events, "/data/event_name"), ["before", "after"]);
    let (missing, url) = (serde_json::Value::Null, serde_json::json!("url"));
    assert_eq!(field(&events, "/data/interaction_type"), [&missing, &url]);
    assert_eq!(
        field(&events, "/data/interaction_id"),
        [&missing, &serde_json::json!(cart)]
    );
    app.finish().await;
}

#[tokio::test]
async fn an_event_before_the_channel_is_refused_and_never_sent() {
    let world = World::new().await;
    let app = world.launch();
    let track = async |name: &str| {
        let tracked = app.airship.analytics().track(CustomEvent::new(name));
        app.wait_for(tracked).await
    };
    assert_eq!(track("early").await, Err(Error::MissingChannel));
    app.server.fail_next("/api/web-channels", 1000, 500);
    app.wait_for(app.airship.create()).await.unwrap_err();
    assert_eq!(track("still_early").await, Err(Error::MissingChannel));

    app.server.clear_scripts();
    app.create_channel().await;
    track("on_time").await.unwrap();
    let events = app.until_events("enhanced_custom_event", 1).await;
    app.settle().await;
    assert_eq!(field(&events, "/data/event_name"), ["on_time"]);
    let server = app.server.clone();
    app.finish().await;
    assert_eq!(server.events_of_type("enhanced_custom_event").len(), 1);
}

#[tokio::test]
async fn a_screen_shown_before_there_is_a_channel_is_reported_later() {
    let world = World::new().await;
    let app = world.launch();
    app.wait_for(app.airship.track_screen("welcome"))
        .await
        .unwrap();
    app.wait_for(app.airship.clear_screen()).await.unwrap();
    app.settle().await;
    assert_eq!(app.server.requests_to("/warp9/"), []);

    app.create_channel().await;
    let screens = app.until_events("screen_tracking", 1).await;
    assert_eq!(field(&screens, "/data/screen"), ["welcome"]);
    app.finish().await;
}

#[tokio::test]
async fn an_event_waits_while_a_channel_that_the_server_lost_is_replaced() {
    let app = App::registered().await;
    let lost = app.channel().id;
    let update = format!("/api/web-channels/{lost}");
    app.server.fail_next(&update, 1, 409);
    app.server.fail_next("/api/web-channels", 1000, 500);
    app.airship.locale().set("fr-FR".parse().unwrap()).unwrap();
    app.until_true("lost channel", || app.airship.channel().id().is_none())
        .await;
    let meanwhile = app.airship.analytics().track(CustomEvent::new("meanwhile"));
    app.wait_for(meanwhile).await.unwrap();

    app.server.clear_scripts();
    let events = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&events, "/data/event_name"), ["meanwhile"]);
    let replacement = app.channel().id;
    assert_ne!(replacement, lost);
    assert_eq!(field(&events, "/data/device/channel_id"), [&*replacement]);
    app.finish().await;
}

#[tokio::test]
async fn an_app_can_let_its_events_wait_for_the_channel() {
    let world = World::new().await;
    let app = world.launch_with(|config| config.custom_events_wait_for_channel(true));
    let early = app.airship.analytics().track(CustomEvent::new("early"));
    app.wait_for(early).await.unwrap();
    app.settle().await;
    assert_eq!(app.server.requests_to("/warp9/"), []);

    app.create_channel().await;
    let events = app.until_events("enhanced_custom_event", 1).await;
    assert_eq!(field(&events, "/data/event_name"), ["early"]);
    app.finish().await;
}

/// As measured on the Web SDK. An app may start with everything off until the user agrees.
#[tokio::test]
async fn a_session_is_decided_and_dated_by_a_channel_that_follows_a_consent() {
    for has_analytics in [true, false] {
        let world = World::new().await;
        let app = world.app(|config| config, |builder| builder);
        let privacy = app.airship.privacy();
        privacy.disable(Feature::ALL).unwrap();
        app.airship.start();
        app.airship.foreground();
        app.settle().await;

        privacy.enable([Feature::TagsAndAttributes]).unwrap();
        if has_analytics {
            privacy.enable([Feature::Analytics]).unwrap();
        }
        let before = iso8601(app.clock_ms());
        app.create_channel().await;
        app.settle().await;
        let after = iso8601(app.clock_ms());
        for _ in 0..20 {
            app.clock.advance(Duration::from_millis(500));
            app.settle().await;
            privacy.enable([Feature::Analytics]).unwrap();
        }

        let sent = app.server.requests_to("/api/web-events");
        assert_eq!(sent.len(), usize::from(has_analytics));
        for request in sent {
            let occurred = request.body[0]["occurred"].as_str().unwrap();
            assert!(
                *before <= *occurred && *occurred <= *after,
                "{before} {occurred} {after}"
            );
        }
        app.finish().await;
    }
}
