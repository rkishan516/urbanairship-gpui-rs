use airship_preference_view::{PreferenceCenterEvent, Scope, SubscriptionEdit};
use gpui::TestAppContext;
use serde_json::json;

use crate::{
    center, channel, contact,
    fake::{Fake, down},
    group,
    screen::open,
};

const UNDONE: &str = "Your change could not be saved and was undone.";

fn edit(list: &str, subscribe: bool) -> SubscriptionEdit {
    SubscriptionEdit::Channel {
        list_id: list.into(),
        subscribe,
    }
}

#[gpui::test]
fn each_kind_of_choice_is_saved(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([
        channel("sport", "Sport"),
        contact("offers", "Offers", &["app", "email"]),
        group("events", "Events"),
    ])));
    fake.server().channel_lists = vec!["sport".into()];
    let mut screen = open(&fake, cx);
    for name in ["Sport", "Offers", "Events, Mail and text"] {
        screen.click(name);
    }
    assert!(!screen.is_on("Sport"));
    assert!(screen.is_on("Offers"));
    assert!(screen.is_on("Events, Mail and text"));
    assert!(!screen.is_on("Events, In the app"));

    let server = fake.server();
    assert!(server.channel_lists.is_empty());
    assert_eq!(
        server.contact_lists["offers"],
        [Scope::App, Scope::Email].into()
    );
    assert_eq!(
        server.contact_lists["events"],
        [Scope::Email, Scope::Sms].into()
    );
}

#[gpui::test]
fn a_choice_shows_before_it_is_saved(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    let mut events = screen.events();
    fake.hold();
    screen.click("Sport");
    assert!(screen.is_on("Sport"));
    assert!(events.try_recv().is_err(), "it is not saved yet");
    fake.flow();
    assert!(screen.is_on("Sport"));
    assert_eq!(
        events.try_recv().ok(),
        Some(PreferenceCenterEvent::Saved(vec![edit("sport", true)]))
    );
}

#[gpui::test]
fn a_choice_that_cannot_be_saved_goes_back_and_the_user_hears_of_it(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([
        channel("sport", "Sport"),
        channel("music", "Music"),
        group("events", "Events"),
    ])));
    fake.server().channel_lists = vec!["music".into()];
    let mut screen = open(&fake, cx);
    let mut events = screen.events();
    fake.server().offline = true;
    screen.click("Sport");

    assert!(!screen.is_on("Sport"));
    assert!(screen.is_on("Music"));
    assert!(screen.says(UNDONE));
    assert_eq!(
        events.try_recv().ok(),
        Some(PreferenceCenterEvent::SaveFailed {
            edits: vec![edit("sport", true)],
            error: down(),
        })
    );

    screen.click("Events, In the app");
    assert!(
        screen
            .words()
            .iter()
            .filter(|w| *w == "Events, In the app")
            .count()
            == 2
    );

    fake.server().offline = false;
    screen.click("Sport");
    assert!(screen.is_on("Sport"));
    assert!(!screen.says(UNDONE), "the message outlived the problem");
    assert_eq!(fake.server().channel_lists, ["music", "sport"]);
}

#[gpui::test]
fn many_quick_clicks_end_where_the_user_stopped(cx: &mut TestAppContext) {
    for clicks in 1..=6 {
        let fake = Fake::new(center(json!([
            channel("sport", "Sport"),
            channel("music", "Music")
        ])));
        let mut screen = open(&fake, cx);
        fake.hold();
        for _ in 0..clicks {
            screen.click_fast("Sport");
        }
        screen.click_fast("Music");
        let on = clicks % 2 == 1;
        assert_eq!(screen.is_on("Sport"), on, "while saving, {clicks} clicks");
        fake.flow();
        assert_eq!(screen.is_on("Sport"), on, "after saving, {clicks} clicks");
        let server = fake.server();
        assert_eq!(server.channel_lists.contains(&"sport".into()), on);
        assert!(server.channel_lists.contains(&"music".into()));
        assert!(server.saves.len() <= 2, "{:?}", server.saves);
    }
}

#[gpui::test]
fn a_newer_choice_survives_the_failure_of_an_older_one(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    fake.hold();
    fake.server().offline = true;
    screen.click("Sport");
    screen.click("Sport");
    screen.click("Sport");
    fake.answer();
    screen.cx.run_until_parked();
    assert!(screen.is_on("Sport"));
    assert!(!screen.says(UNDONE), "nothing went back");

    fake.server().offline = false;
    fake.flow();
    assert!(screen.is_on("Sport"));
    assert_eq!(fake.server().channel_lists, ["sport"]);
}

#[gpui::test]
fn a_refresh_does_not_undo_a_choice_on_its_way(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    fake.hold();
    // The save starts first, and the refresh reads the lists before it is through.
    screen.click("Sport");
    screen.update(|view, cx| view.refresh(cx));
    fake.define(center(json!([
        channel("sport", "Sport"),
        channel("music", "Music")
    ])));
    fake.flow();
    assert!(screen.is_on("Sport"));

    fake.hold();
    screen.click("Sport");
    screen.update(|view, cx| view.refresh(cx));
    assert!(!screen.is_on("Sport"));
    fake.flow();
    assert!(!screen.is_on("Sport"));
    assert!(screen.find("Music").is_some());
    assert!(fake.server().channel_lists.is_empty());
}

#[gpui::test]
fn choices_are_saved_even_if_the_window_closes(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([
        channel("sport", "Sport"),
        channel("music", "Music")
    ])));
    let mut screen = open(&fake, cx);
    fake.hold();
    screen.click("Sport");
    screen.click("Music");
    screen.cx.update(|window, _| window.remove_window());
    let view = screen.view.downgrade();
    drop(screen);
    fake.flow();
    cx.run_until_parked();
    assert!(view.upgrade().is_none(), "the view is kept alive");
    assert_eq!(fake.server().channel_lists, ["sport", "music"]);
}

#[gpui::test]
fn a_merged_channel_subscription_is_switched_off_with_the_contact(cx: &mut TestAppContext) {
    let mut definition = center(json!([contact("offers", "Offers", &["app"])]));
    definition["options"] = json!({ "merge_channel_data_to_contact": true });
    let fake = Fake::new(definition);
    fake.server().channel_lists = vec!["offers".into()];
    let mut screen = open(&fake, cx);
    assert!(screen.is_on("Offers"));
    screen.click("Offers");
    assert!(!screen.is_on("Offers"));
    assert!(fake.server().channel_lists.is_empty());
}

fn device_and_person() -> Fake {
    Fake::new(center(json!([
        channel("sport", "Sport"),
        contact("offers", "Offers", &["email"]),
        contact("events", "Events", &["email"]),
    ])))
}

#[gpui::test]
fn what_one_contact_chose_is_never_saved_for_the_next(cx: &mut TestAppContext) {
    let fake = device_and_person();
    let mut screen = open(&fake, cx);
    fake.hold();
    // The first choice is on its way when the contact changes, and the other two wait for it.
    screen.click("Offers");
    screen.click("Events");
    screen.click("Sport");
    screen.update(|view, cx| view.contact_changed(cx));
    // Only the save, so that the next contact's lists are read when they are empty.
    fake.answer_first();
    screen.cx.run_until_parked();
    fake.server().contact_lists.clear();
    fake.flow();

    assert!(!screen.is_on("Offers"));
    assert!(!screen.is_on("Events"));
    assert!(screen.is_on("Sport"), "the device kept its own choice");
    let server = fake.server();
    assert!(
        server.contact_lists.is_empty(),
        "{:?}",
        server.contact_lists
    );
    assert_eq!(server.channel_lists, ["sport"]);
}

#[gpui::test]
fn what_one_contact_chose_is_never_shown_to_the_next(cx: &mut TestAppContext) {
    let fake = device_and_person();
    fake.server().contact_lists = [("offers".to_owned(), [Scope::Email].into())].into();
    let mut screen = open(&fake, cx);
    fake.server().offline = true;
    screen.click("Events");
    assert!(screen.says(UNDONE));

    screen.update(|view, cx| view.contact_changed(cx));
    assert!(!screen.says(UNDONE));
    assert!(
        screen.find("Offers").is_none(),
        "their choices are still here"
    );

    fake.server().offline = false;
    fake.server().contact_lists.clear();
    screen.click("Try again");
    assert!(!screen.is_on("Offers"));
}

#[gpui::test]
fn the_next_contact_can_choose_while_the_last_choice_of_another_is_saved(cx: &mut TestAppContext) {
    let fake = device_and_person();
    let mut screen = open(&fake, cx);
    fake.hold();
    screen.click("Offers");
    // Later calls go through, so only the save above is left waiting.
    fake.server().release_later_calls();
    screen.update(|view, cx| view.contact_changed(cx));
    assert!(!screen.is_on("Offers"));
    screen.click("Events");
    assert_eq!(fake.server().saves.len(), 1, "one save at a time");

    fake.answer();
    screen.cx.run_until_parked();
    assert!(!screen.is_on("Offers"));
    assert!(screen.is_on("Events"));
    assert_eq!(fake.server().saves.len(), 2);
}
