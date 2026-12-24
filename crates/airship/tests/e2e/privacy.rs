//! What stops when the user or Airship turns a feature off, and comes back afterwards.

use std::time::Duration;

use airship::{CustomEvent, Error, Feature};
use serde_json::json;

use crate::support::{App, World};

#[tokio::test]
async fn an_app_that_starts_with_everything_off_stays_silent_until_it_is_allowed() {
    let world = World::new().await;
    let app = world.app(|config| config, |builder| builder);
    app.airship.privacy().disable(Feature::ALL).unwrap();
    app.airship.start();
    app.airship.foreground();
    app.settle().await;
    assert_eq!(app.server.requests(), []);

    app.airship.privacy().enable(Feature::ALL).unwrap();
    app.create_channel().await;
    let track = app.airship.analytics().track(CustomEvent::new("back"));
    app.wait_for(track).await.unwrap();
    app.until_events("enhanced_custom_event", 1).await;
    app.finish().await;
}

#[tokio::test]
async fn switching_off_drops_what_was_not_sent() {
    let app = App::registered().await;
    app.wait_for(app.airship.push().register()).await.unwrap();
    app.until_true("an opt-in", || app.channel().registration["opt_in"] == true)
        .await;
    app.settle().await;
    app.airship
        .channel()
        .edit_tags()
        .add("device", ["islander"])
        .apply()
        .unwrap();
    let track = |name| app.airship.analytics().track(CustomEvent::new(name));
    track("unsent").await.unwrap();
    app.airship.privacy().disable(Feature::ALL).unwrap();

    app.until_true("an opt-out", || {
        app.channel().registration["opt_in"] == false
    })
    .await;
    let error = track("refused").await;
    assert!(
        matches!(error, Err(Error::DataCollectionDisabled)),
        "{error:?}"
    );
    let flag = app.airship.feature_flags().get("quick_rebook");
    let error = app.wait_for(flag).await;
    assert!(matches!(error, Err(Error::FeatureDisabled(_))), "{error:?}");
    app.settle().await;
    let before = app.server.requests().len();
    app.clock.advance(Duration::from_secs(3600));
    app.settle().await;
    assert_eq!(app.server.requests().len(), before, "still busy");

    app.airship.privacy().enable(Feature::ALL).unwrap();
    app.until_true("an opt-in", || app.channel().registration["opt_in"] == true)
        .await;
    app.wait_for(track("back")).await.unwrap();
    let events = app.until_events("enhanced_custom_event", 1).await;
    assert!(
        app.channel().tags.is_empty(),
        "a tag from before came through"
    );
    assert_eq!(events.len(), 1, "an event from before came through");
    assert_eq!(events[0]["data"]["event_name"], "back");
    app.finish().await;
}

#[tokio::test]
async fn airship_can_turn_features_off_from_afar() {
    let app = App::registered().await;
    let flags = app.airship.feature_flags();
    app.wait_for(flags.get("quick_rebook")).await.unwrap();
    let mut changes = app.airship.privacy().changes();
    let config = |disabled: &[&str]| {
        json!({
            "airship_config": {
                "device_api_url": app.server.url(),
                "analytics_url": app.server.url(),
                "metered_usage_url": app.server.url(),
            },
            "disabled_features": disabled,
        })
    };
    let refresh = async || {
        app.airship.background();
        app.clock.advance(Duration::from_secs(6 * 60));
        app.airship.foreground();
    };

    let server = &app.server;
    server.set_remote_data_payload("app_config", config(&["analytics"]));
    refresh().await;
    app.wait_for(changes.recv()).await.unwrap();
    let error = app.airship.analytics().track(CustomEvent::new("no")).await;
    assert!(error.is_err());
    assert!(!app.airship.privacy().is_enabled(Feature::Analytics));

    server.set_remote_data_payload("app_config", config(&[]));
    refresh().await;
    app.wait_for(changes.recv()).await.unwrap();
    let track = app.airship.analytics().track(CustomEvent::new("yes"));
    app.wait_for(track).await.unwrap();
    app.until_events("enhanced_custom_event", 1).await;
    app.finish().await;
}

#[tokio::test]
async fn without_data_collection_there_is_no_channel() {
    let world = World::new().await;
    let app = world.app(|config| config, |builder| builder);
    app.airship.set_data_collection_enabled(false).unwrap();
    app.airship.start();
    app.airship.foreground();
    assert!(!app.airship.can_register().await);
    let error = app.wait_for(app.airship.create()).await;
    assert!(
        matches!(error, Err(Error::DataCollectionDisabled)),
        "{error:?}"
    );
    assert_eq!(world.server.channels().len(), 0);

    app.airship.set_data_collection_enabled(true).unwrap();
    assert!(app.airship.can_register().await);
    app.create_channel().await;
    app.finish().await;
}
