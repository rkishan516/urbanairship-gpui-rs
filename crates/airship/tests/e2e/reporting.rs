//! What analytics sends.

use airship::{CustomEvent, Error, Feature};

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
