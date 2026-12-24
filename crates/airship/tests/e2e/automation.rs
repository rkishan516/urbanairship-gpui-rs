//! Messages that show when something happens.

use airship::{
    CustomEvent, DisplayOutcome, Feature, Resolution, ScheduleState,
    layout::scene::{SceneEvent, Swipe},
};
use serde_json::json;

use crate::support::{App, OpenScene, World, field, scene_on_screen};

impl App {
    async fn custom_event(&self, name: &str) {
        let track = self.airship.analytics().track(CustomEvent::new(name));
        self.wait_for(track).await.unwrap();
    }
}

#[tokio::test]
async fn an_event_shows_a_scene_and_every_report_about_it_arrives() {
    let app = App::registered().await;
    app.custom_event("trip_completed").await;
    let display = app.next_display().await;
    let id = display.message.details.id.clone();
    let mut scene = display.open_scene();
    scene.wait(30);
    scene.tap("close");
    assert!(!scene.is_open());

    let shown = app.until_events("in_app_display", 1).await;
    assert_eq!(field(&shown, "/data/id/message_id"), [id.as_str()]);
    let taps = app.until_events("in_app_button_tap", 1).await;
    assert_eq!(field(&taps, "/data/button_identifier"), ["close"]);
    let resolutions = app.until_events("in_app_resolution", 1).await;
    let resolution = &resolutions[0]["data"]["resolution"];
    assert_eq!(resolution["type"], "button_click");
    assert_eq!(resolution["button_id"], "close");
    assert_eq!(resolution["display_time"], "3.000");
    let usage = app
        .until("metered usage", || app.server.metered_usage().pop())
        .await;
    assert_eq!(usage["entity_id"], json!(id));
    app.finish().await;
}

#[tokio::test]
async fn a_message_drawn_by_the_app_reports_its_resolution() {
    let app = App::registered().await;
    app.custom_event("booking_confirmed").await;
    let display = app.next_display().await;
    let reporter = &display.message.reporter;
    reporter.displayed();
    reporter.button_tapped("add_to_trips", None);
    reporter.resolved(Resolution::ButtonClick {
        id: "add_to_trips".into(),
    });
    display.close(DisplayOutcome::Finished);
    app.until_events("in_app_resolution", 1).await;
    app.finish().await;
}

#[tokio::test]
async fn a_message_prepared_for_one_user_is_not_shown_to_the_next() {
    let app = App::registered().await;
    let contact = app.airship.contact();
    app.wait_for(contact.identify("ada")).await.unwrap();
    app.wait_for(contact.settled()).await.unwrap();
    app.custom_event("booking_confirmed").await;
    let first = app.next_display().await;
    let survey = "/deferred/automations/loyalty_survey";
    app.custom_event("points_redeemed").await;
    app.until_true("a survey for ada", || {
        !app.server.requests_to(survey).is_empty()
    })
    .await;
    app.settle().await;

    app.wait_for(contact.identify("bob")).await.unwrap();
    let bob = app.wait_for(contact.settled()).await.unwrap();
    first.close(DisplayOutcome::Finished);
    let display = app.next_display().await;
    assert_eq!(display.message.message.name, "Loyalty survey");
    let asked = app.server.requests_to(survey);
    let asked_for = &asked.last().unwrap().body["contact_id"];
    assert_eq!(*asked_for, json!(bob.contact_id.as_str()));
    app.finish().await;
}

#[tokio::test]
async fn a_screen_shows_a_scene_whose_button_opens_a_link() {
    let world = World::new().await;
    let banner = json!({
        "type": "label_button",
        "identifier": "see_deals",
        "reporting_metadata": { "offer": "midweek" },
        "button_click": ["dismiss"],
        "label": { "type": "label", "text": "See deals", "text_appearance": { "font_size": 16 } },
        "actions": { "deep_link_action": "tidewater://deals" },
    });
    let schedule = scene_on_screen("deals", banner);
    let messages = json!({ "in_app_messages": [schedule] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    app.create_channel().await;
    app.airship.set_navigation_handler(Some(app.host.clone()));
    app.wait_for(app.airship.track_screen("deals"))
        .await
        .unwrap();
    let mut scene = app.next_display().await.open_scene();
    scene.tap("see_deals");
    assert!(!scene.is_open());
    app.until_true("the link", || {
        app.host.did() == ["went to tidewater://deals"]
    })
    .await;

    let taps = app.until_events("in_app_button_tap", 1).await;
    let metadata = "/data/reporting_metadata/offer";
    assert_eq!(field(&taps, metadata), ["midweek"]);
    let resolutions = app.until_events("in_app_resolution", 1).await;
    assert_eq!(
        field(&resolutions, "/data/resolution/button_id"),
        ["see_deals"]
    );
    app.finish().await;
}

#[tokio::test]
async fn an_embedded_message_waits_in_its_view_until_it_is_dismissed() {
    let app = App::registered().await;
    let mut hero = app.airship.embedded().messages("home_hero");
    app.wait_for(hero.wait_for(|messages| !messages.is_empty()))
        .await
        .unwrap();
    assert!(!app.has_display().await, "it needs no window");
    let message = hero.borrow()[0].clone();

    let mut scene = OpenScene::embedded(app.airship.scenes(), &message);
    let pager = scene.view("pager");
    scene.send(SceneEvent::PagerSwiped {
        pager,
        swipe: Swipe::Left,
    });
    let shown = app.until_events("in_app_display", 1).await;
    let id = message.message.details.id.clone();
    assert_eq!(field(&shown, "/data/id/message_id"), [id.as_str()]);
    let views = app.until_events("in_app_page_view", 2).await;
    assert_eq!(
        field(&views, "/data/page_identifier"),
        ["harbor", "orchard"]
    );
    app.until("metered usage", || app.server.metered_usage().pop())
        .await;

    message.dismiss(DisplayOutcome::Finished);
    app.wait_for(hero.wait_for(|messages| messages.is_empty()))
        .await
        .unwrap();
    app.finish().await;
}

#[tokio::test]
async fn the_server_decides_a_deferred_message() {
    let app = App::registered().await;
    app.custom_event("points_redeemed").await;
    let display = app.next_display().await;
    assert_eq!(display.message.message.name, "Loyalty survey");
    display.close(DisplayOutcome::Finished);
    let asked = app
        .server
        .requests_to("/deferred/automations/loyalty_survey");
    assert_eq!(asked[0].body["channel_id"], json!(app.channel().id));
    app.finish().await;
}

#[tokio::test]
async fn actions_run_without_a_message_and_only_as_often_as_allowed() {
    let app = App::registered().await;
    for _ in 0..3 {
        app.custom_event("route_viewed").await;
    }
    app.until_true("the tag", || app.channel().tags.contains_key("interests"))
        .await;
    let watcher = "19aba59c-a97d-584e-a804-0a2cd526b0a7";
    let schedules = app
        .wait_for(app.airship.in_app().schedules())
        .await
        .unwrap();
    let schedule = schedules.iter().find(|it| it.id == watcher).unwrap();
    assert_eq!(schedule.state, ScheduleState::Finished);
    assert!(!app.has_display().await);
    app.finish().await;
}

#[tokio::test]
async fn a_message_waits_while_paused_and_survives_a_restart() {
    let world = World::new().await;
    let first = world.launch();
    first.create_channel().await;
    first.airship.in_app().pause();
    first.custom_event("booking_confirmed").await;
    assert!(!first.has_display().await);
    first.finish().await;

    let second = world.launch();
    let display = second.next_display().await;
    assert_eq!(display.message.message.name, "Booking confirmed");
    display.close(DisplayOutcome::Finished);
    second.finish().await;
}

#[tokio::test]
async fn nothing_shows_while_the_feature_is_off() {
    let app = App::registered().await;
    let privacy = app.airship.privacy();
    privacy.disable([Feature::InAppAutomation]).unwrap();
    app.custom_event("booking_confirmed").await;
    assert!(!app.has_display().await);

    privacy.enable([Feature::InAppAutomation]).unwrap();
    app.custom_event("booking_confirmed").await;
    app.next_display().await.close(DisplayOutcome::Finished);
    app.finish().await;
}
