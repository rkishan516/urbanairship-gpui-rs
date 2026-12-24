use airship_preference_view::{LoadFailure, PreferenceCenterEvent, PreferenceCenterText};
use gpui::TestAppContext;
use serde_json::json;

use crate::{
    center, channel,
    fake::{Fake, down},
    screen::open,
};

const FAILED: &str = "Your preferences could not be loaded. Please try again.";
const GONE: &str = "These preferences are not available right now.";

#[gpui::test]
fn loading_shows_until_the_subscriptions_are_there_too(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    fake.hold();
    let mut screen = open(&fake, cx);
    assert!(screen.says("Loading preferences"));
    fake.answer();
    assert!(screen.says("Loading preferences"), "the lists are missing");
    fake.answer();
    assert!(!screen.says("Loading preferences"));
    assert!(screen.find("Sport").is_some());
}

#[gpui::test]
fn a_failed_load_can_be_tried_again(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    fake.server().offline = true;
    let mut screen = open(&fake, cx);
    assert!(screen.says(FAILED));

    let mut events = screen.events();
    screen.click("Try again");
    assert!(screen.says(FAILED));
    fake.server().offline = false;
    screen.click("Try again");
    assert!(!screen.says(FAILED));
    assert!(screen.find("Sport").is_some());
    assert_eq!(
        [events.try_recv().ok(), events.try_recv().ok()],
        [
            Some(PreferenceCenterEvent::LoadFailed(
                LoadFailure::Error(down())
            )),
            Some(PreferenceCenterEvent::Loaded),
        ]
    );
}

#[gpui::test]
fn an_unknown_center_is_not_available(cx: &mut TestAppContext) {
    let mut screen = open(&Fake::default(), cx);
    assert!(screen.says(GONE));
    assert!(screen.find("Try again").is_some());
}

#[gpui::test]
fn a_new_definition_shows_without_reopening(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    fake.define(center(json!([channel("music", "Music")])));
    fake.server().channel_lists = vec!["music".into()];
    fake.hold();
    screen.update(|view, cx| view.refresh(cx));
    assert!(screen.find("Sport").is_some(), "it flickers while loading");
    fake.flow();
    assert!(screen.is_on("Music"));
    assert!(screen.find("Sport").is_none());
}

#[gpui::test]
fn a_definition_that_is_on_screen_already_is_not_loaded_again(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    fake.hold();
    let mut screen = open(&fake, cx);
    let mut announce = |fake: &Fake| {
        let definition = fake.server().center.clone();
        screen.update(|view, cx| view.definition_changed(definition, cx));
        fake.server().loads
    };
    assert_eq!(announce(&fake), 1, "the load under way may bring it");
    fake.flow();
    assert_eq!(announce(&fake), 1);

    // The definition changes after the load under way has read it.
    fake.hold();
    fake.define(center(json!([channel("music", "Music")])));
    assert_eq!(announce(&fake), 2);
    fake.define(center(json!([channel("films", "Films")])));
    assert_eq!(announce(&fake), 2);
    fake.flow();
    assert!(screen.find("Films").is_some());
    assert_eq!(fake.server().loads, 3);
}

#[gpui::test]
fn a_failed_refresh_keeps_the_screen(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    fake.server().offline = true;
    let mut events = screen.events();
    screen.update(|view, cx| view.refresh(cx));
    assert!(screen.find("Sport").is_some());
    assert!(!screen.says(FAILED));
    assert_eq!(
        events.try_recv().ok(),
        Some(PreferenceCenterEvent::LoadFailed(
            LoadFailure::Error(down())
        ))
    );
}

#[gpui::test]
fn a_center_that_is_taken_away_leaves_but_its_last_choice_is_saved(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    fake.hold();
    screen.click("Sport");
    let definition = fake.server().center.take();
    screen.update(|view, cx| view.refresh(cx));
    fake.flow();
    assert!(screen.says(GONE));
    assert_eq!(fake.server().channel_lists, ["sport"]);

    fake.server().center = definition;
    screen.click("Try again");
    assert!(screen.is_on("Sport"));
}

#[gpui::test]
fn only_the_last_of_several_refreshes_counts(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    fake.hold();
    screen.update(|view, cx| view.refresh(cx));
    fake.define(center(json!([channel("music", "Music")])));
    let mut events = screen.events();
    screen.update(|view, cx| view.refresh(cx));
    fake.flow();
    assert!(screen.find("Music").is_some());
    assert_eq!(events.try_recv().ok(), Some(PreferenceCenterEvent::Loaded));
    assert_eq!(events.try_recv().ok(), None);
}

#[gpui::test]
fn the_host_can_replace_the_words(cx: &mut TestAppContext) {
    let mut screen = open(&Fake::default(), cx);
    screen.update(|view, cx| {
        let text = PreferenceCenterText {
            not_found: "Nicht verfuegbar".into(),
            retry: "Nochmal".into(),
            ..PreferenceCenterText::default()
        };
        view.set_text(text, cx);
    });
    assert!(screen.says("Nicht verfuegbar"));
    assert!(screen.find("Nochmal").is_some());
}
