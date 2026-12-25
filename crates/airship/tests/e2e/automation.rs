//! Messages that show when something happens.

use std::{
    fmt::Debug,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use airship::{
    CustomEvent, DisplayDelegate, DisplayOutcome, Feature, MessageDetails, Resolution,
    ScheduleState, ScheduleStatus,
    layout::scene::{SceneEvent, Swipe},
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::json;

use crate::support::{App, OpenScene, World, field, scene_on_screen};

/// What an app that asks for consent after its start enables for a signed-in user.
const AFTER_CONSENT: [Feature; 4] = [
    Feature::InAppAutomation,
    Feature::Analytics,
    Feature::Contacts,
    Feature::TagsAndAttributes,
];

impl App {
    async fn custom_event(&self, name: &str) {
        let track = self.airship.analytics().track(CustomEvent::new(name));
        self.wait_for(track).await.unwrap();
    }

    async fn open_screen(&self, name: &str) {
        let track = self.airship.track_screen(name);
        self.wait_for(track).await.unwrap();
    }

    /// Waits until the schedule of the message with this name is in `state`.
    async fn until_state(&self, name: &str, state: ScheduleState) {
        self.until_schedule_status(name, |it| it.state, state).await;
    }

    /// Waits until the schedule of the message with this name has run `count` times.
    async fn until_executions(&self, name: &str, count: u64) {
        self.until_schedule_status(name, |it| it.execution_count, count)
            .await;
    }

    async fn until_schedule_status<T: PartialEq + Debug>(
        &self,
        name: &str,
        read: impl Fn(&ScheduleStatus) -> T,
        wanted: T,
    ) {
        let mut last = None;
        for _ in 0..100 {
            let schedules = self.airship.in_app().schedules();
            let schedules = self.wait_for(schedules).await.unwrap();
            let schedule = schedules.iter().find(|it| it.name.as_deref() == Some(name));
            last = schedule.map(&read);
            if last.as_ref() == Some(&wanted) {
                return;
            }
            self.settle().await;
        }
        panic!("{name} is {last:?}, not {wanted:?}");
    }

    /// Starts as an app does that decides later when messages may show and what is collected.
    async fn started_paused(world: &World) -> Self {
        let app = world.launch_with(|config| {
            let features = [Feature::Contacts, Feature::TagsAndAttributes];
            let features = features.into_iter().collect();
            config
                .start_in_paused_state(true)
                .enabled_features(features)
        });
        app.create_channel().await;
        app
    }
}

/// An app that decides when a message may show, and writes down what it is asked and told.
#[derive(Default)]
struct Host {
    is_busy: AtomicBool,
    heard: Mutex<Vec<(&'static str, MessageDetails)>>,
}

impl Host {
    /// What it was asked and told about the message with this name, in order.
    fn heard_about(&self, name: &str) -> Vec<&'static str> {
        let heard = self.heard.lock();
        let about = heard.iter().filter(|(_, message)| message.name == name);
        about.map(|(what, _)| *what).collect()
    }

    fn note(&self, what: &'static str, message: &MessageDetails) {
        self.heard.lock().push((what, message.clone()));
    }
}

#[async_trait]
impl DisplayDelegate for Host {
    async fn is_ready_to_display(&self, message: &MessageDetails) -> bool {
        self.note("ready?", message);
        !self.is_busy.load(Ordering::Relaxed)
    }

    async fn will_display(&self, message: &MessageDetails) {
        self.note("will display", message);
    }

    async fn finished_display(&self, message: &MessageDetails) {
        self.note("finished", message);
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

#[tokio::test]
async fn an_app_that_starts_paused_shows_on_resume_what_fired_meanwhile() {
    let world = World::new().await;
    let app = App::started_paused(&world).await;
    let in_app = app.airship.in_app();
    assert!(in_app.is_paused());
    let host = Arc::new(Host::default());
    in_app.set_display_delegate(Some(host.clone()));
    app.airship.privacy().enable(AFTER_CONSENT).unwrap();
    app.wait_for(app.airship.track_screen("deals"))
        .await
        .unwrap();
    app.until_state("Midweek deals", ScheduleState::Prepared)
        .await;
    assert!(!app.has_display().await);

    in_app.resume();
    let display = app.next_display().await;
    assert_eq!(
        host.heard_about("Midweek deals"),
        ["ready?", "will display"]
    );
    display.close(DisplayOutcome::Finished);
    app.until_true("the end", || host.heard_about("Midweek deals").len() == 3)
        .await;
    assert_eq!(host.heard_about("Midweek deals")[2], "finished");

    let heard = host.heard.lock().clone();
    let about_deals = heard.iter().filter(|(_, it)| it.name == "Midweek deals");
    for (_, told) in about_deals {
        assert_eq!(told.id, "65c5fbe9-65a0-552d-a5b8-69616e2dd096");
        assert_eq!(told.message_type.as_deref(), Some("commercial"));
        assert_eq!(told.campaigns, Some(json!({"categories": ["fares"]})));
    }
    app.finish().await;
}

#[tokio::test]
async fn a_message_the_app_is_too_busy_for_shows_once_the_app_resumes() {
    let app = App::registered().await;
    let in_app = app.airship.in_app();
    let host = Arc::new(Host::default());
    host.is_busy.store(true, Ordering::Relaxed);
    in_app.set_display_delegate(Some(host.clone()));
    app.custom_event("booking_confirmed").await;
    app.until_true("the question", || {
        host.heard_about("Booking confirmed") == ["ready?"]
    })
    .await;
    assert!(!app.has_display().await);

    in_app.pause();
    host.is_busy.store(false, Ordering::Relaxed);
    in_app.resume();
    let display = app.next_display().await;
    let heard = host.heard_about("Booking confirmed");
    assert_eq!(heard[heard.len() - 2..], ["ready?", "will display"]);
    display.close(DisplayOutcome::Finished);
    app.finish().await;
}

#[tokio::test]
async fn the_next_message_waits_for_the_display_interval() {
    let app = App::registered().await;
    let in_app = app.airship.in_app();
    assert_eq!(in_app.display_interval(), Duration::ZERO);
    in_app.set_display_interval(Duration::from_secs(600));
    app.custom_event("booking_confirmed").await;
    app.custom_event("trip_completed").await;
    let first = app.next_display().await;
    let second = match first.message.message.name.as_str() {
        "Booking confirmed" => "Trip survey",
        _ => "Booking confirmed",
    };
    app.until_state(second, ScheduleState::Prepared).await;
    first.close(DisplayOutcome::Finished);
    assert!(!app.has_display().await, "the second came at once");

    app.clock.advance(Duration::from_secs(600));
    let display = app.next_display().await;
    assert_eq!(display.message.message.name, second);
    display.close(DisplayOutcome::Finished);
    app.finish().await;
}

/// One message is on screen and another waits when the app may no longer show messages.
async fn only_the_message_on_screen_outlives(off: impl Fn(&App), on: impl Fn(&App)) {
    let app = App::registered().await;
    app.custom_event("booking_confirmed").await;
    let on_screen = app.next_display().await;
    let waiting = match on_screen.message.message.name.as_str() {
        "Booking confirmed" => "Trip survey",
        name => panic!("{name} came first"),
    };
    app.custom_event("trip_completed").await;
    app.until_state(waiting, ScheduleState::Prepared).await;

    off(&app);
    app.until_state(waiting, ScheduleState::Idle).await;
    app.until_state("Booking confirmed", ScheduleState::Executing)
        .await;
    on_screen.close(DisplayOutcome::Finished);
    assert!(!app.has_display().await);

    on(&app);
    assert!(!app.has_display().await, "the waiting one came back");
    app.custom_event("trip_completed").await;
    let display = app.next_display().await;
    assert_eq!(display.message.message.name, waiting);
    display.close(DisplayOutcome::Finished);
    app.finish().await;
}

#[tokio::test]
async fn a_message_on_screen_stays_and_a_waiting_one_is_dropped_when_the_feature_goes_off() {
    let features = [Feature::InAppAutomation];
    only_the_message_on_screen_outlives(
        |app| app.airship.privacy().disable(features).unwrap(),
        |app| app.airship.privacy().enable(features).unwrap(),
    )
    .await;
}

#[tokio::test]
async fn switching_data_collection_off_drops_a_waiting_message_too() {
    only_the_message_on_screen_outlives(
        |app| app.airship.set_data_collection_enabled(false).unwrap(),
        |app| app.airship.set_data_collection_enabled(true).unwrap(),
    )
    .await;
}

#[tokio::test]
async fn a_session_that_began_before_consent_counts_once_messages_are_allowed() {
    let world = World::new().await;
    let app = App::started_paused(&world).await;
    let mut hero = app.airship.embedded().messages("home_hero");
    app.settle().await;
    assert!(hero.borrow().is_empty());

    app.airship.privacy().enable(AFTER_CONSENT).unwrap();
    app.wait_for(hero.wait_for(|messages| !messages.is_empty()))
        .await
        .unwrap();
    app.finish().await;
}

#[tokio::test]
async fn what_the_device_has_shown_counts_for_the_user_who_comes_next() {
    let world = World::new().await;
    let label = json!({ "type": "label", "text": "Fog", "text_appearance": { "font_size": 16 } });
    let mut rationed = scene_on_screen("timetable", label.clone());
    rationed["frequency_constraint_ids"] = json!(["two-a-day"]);
    let mut once = scene_on_screen("deals", label);
    once["limit"] = json!(1);
    let two_a_day = json!({ "id": "two-a-day", "range": 1, "period": "days", "boundary": 2 });
    let messages = json!({
        "frequency_constraints": [two_a_day],
        "in_app_messages": [rationed, once],
    });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    app.create_channel().await;
    let contact = app.airship.contact();
    app.wait_for(contact.identify("user-1")).await.unwrap();
    for screen in ["timetable", "deals", "timetable"] {
        app.open_screen(screen).await;
        let display = app.next_display().await;
        assert_eq!(display.message.message.name, screen);
        display.close(DisplayOutcome::Finished);
    }

    app.wait_for(contact.reset()).await.unwrap();
    app.wait_for(contact.identify("user-2")).await.unwrap();
    app.wait_for(contact.settled()).await.unwrap();
    for screen in ["deals", "timetable"] {
        app.open_screen(screen).await;
        assert!(!app.has_display().await, "{screen} showed again");
    }

    app.clock.advance(Duration::from_secs(24 * 60 * 60));
    app.open_screen("home").await;
    app.open_screen("timetable").await;
    let display = app.next_display().await;
    assert_eq!(display.message.message.name, "timetable");
    display.close(DisplayOutcome::Finished);
    app.finish().await;
}

/// Pins what happens today. The Android SDK judges the audience only once a pause has ended, and
/// the documentation of the Web SDK does not say when it does.
#[tokio::test]
async fn who_may_see_a_message_is_decided_when_it_is_triggered_not_when_it_shows() {
    let world = World::new().await;
    let label = json!({ "type": "label", "text": "Fog", "text_appearance": { "font_size": 16 } });
    let mut for_crew = scene_on_screen("roster", label);
    for_crew["audience"] = json!({ "tags": { "tag": "crew" } });
    let messages = json!({ "in_app_messages": [for_crew] });
    world
        .server
        .set_remote_data_payload("in_app_messages", messages);
    let app = world.launch();
    app.create_channel().await;
    let in_app = app.airship.in_app();
    let tags = || app.airship.channel().edit_tags();

    in_app.pause();
    app.open_screen("roster").await;
    app.until_executions("roster", 1).await;
    tags().add("device", ["crew"]).apply().unwrap();
    in_app.resume();
    assert!(!app.has_display().await, "a later tag let it through");

    in_app.pause();
    app.open_screen("home").await;
    app.open_screen("roster").await;
    app.until_state("roster", ScheduleState::Prepared).await;
    tags().remove("device", ["crew"]).apply().unwrap();
    in_app.resume();
    let display = app.next_display().await;
    assert_eq!(display.message.message.name, "roster");
    display.close(DisplayOutcome::Finished);
    app.finish().await;
}

/// What the app calls when its user signs out. The last step leaves everything off.
async fn sign_out(app: &App) {
    let privacy = app.airship.privacy();
    app.airship.in_app().pause();
    privacy.disable(Feature::ALL).unwrap();
    privacy.enable([Feature::Contacts]).unwrap();
    app.wait_for(app.airship.contact().reset()).await.unwrap();
    privacy.disable(Feature::ALL).unwrap();
}

#[tokio::test]
async fn messages_come_back_for_the_user_who_signs_in_next() {
    let world = World::new().await;
    let app = App::started_paused(&world).await;
    let (in_app, privacy, contact) = (
        app.airship.in_app(),
        app.airship.privacy(),
        app.airship.contact(),
    );
    privacy.enable(AFTER_CONSENT).unwrap();
    app.wait_for(contact.identify("user-1")).await.unwrap();
    in_app.resume();
    app.custom_event("booking_confirmed").await;
    app.next_display().await.close(DisplayOutcome::Finished);
    let first_user = app.wait_for(contact.settled()).await.unwrap().contact_id;

    sign_out(&app).await;
    app.settle().await;

    privacy.enable(AFTER_CONSENT).unwrap();
    app.wait_for(contact.identify("user-2")).await.unwrap();
    let second_user = app.wait_for(contact.settled()).await.unwrap().contact_id;
    assert_ne!(first_user, second_user);
    in_app.resume();
    app.custom_event("booking_confirmed").await;
    app.next_display().await.close(DisplayOutcome::Finished);
    app.finish().await;
}

#[tokio::test]
#[ignore = "airship-core keeps set_data_collection_enabled(false) as a switch of its own, which \
    PrivacyManager::enable does not lift. The Web SDK documents the call as disable('all')"]
async fn the_old_data_collection_call_at_sign_out_does_not_lock_the_next_user_out() {
    let world = World::new().await;
    let app = App::started_paused(&world).await;
    let (privacy, contact) = (app.airship.privacy(), app.airship.contact());
    privacy.enable(AFTER_CONSENT).unwrap();
    app.wait_for(contact.identify("user-1")).await.unwrap();
    app.wait_for(contact.settled()).await.unwrap();

    app.airship.set_data_collection_enabled(false).unwrap();
    sign_out(&app).await;
    app.settle().await;

    privacy.enable(AFTER_CONSENT).unwrap();
    app.wait_for(contact.identify("user-2")).await.unwrap();
    app.airship.in_app().resume();
    app.custom_event("booking_confirmed").await;
    app.next_display().await.close(DisplayOutcome::Finished);
    app.finish().await;
}
