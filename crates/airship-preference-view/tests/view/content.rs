use airship_preference_view::{ConditionState, PreferenceCenterEvent, Scope};
use gpui::TestAppContext;
use serde_json::json;

use crate::{
    alert, center, channel, contact,
    fake::{Fake, down},
    group,
    screen::open,
};

const OPTED_IN: ConditionState = ConditionState {
    is_notification_opted_in: true,
};

#[gpui::test]
fn everything_in_the_definition_is_on_screen_with_the_current_subscriptions(
    cx: &mut TestAppContext,
) {
    let fake = Fake::new(json!({
        "id": "prefs",
        "display": { "name": "Stay in touch", "description": "Choose what you hear about." },
        "sections": [
            { "type": "labeled_section_break", "id": "break", "display": { "name": "NEW" } },
            {
                "type": "section", "id": "news",
                "display": { "name": "News", "description": "Every day" },
                "items": [
                    alert("Notifications are off", "opt_out"),
                    channel("sport", "Sport"),
                    channel("music", "Music"),
                    contact("offers", "Offers", &["app", "email"]),
                    group("events", "Events"),
                ]
            }
        ]
    }));
    fake.server().channel_lists = vec!["sport".into()];
    fake.server().contact_lists = [
        ("offers".to_owned(), [Scope::Email].into()),
        ("events".to_owned(), [Scope::Sms].into()),
    ]
    .into();
    let mut screen = open(&fake, cx);

    let words = screen.words();
    for text in [
        "Stay in touch",
        "Choose what you hear about.",
        "NEW",
        "News",
        "Every day",
        "Notifications are off",
        "You will miss news.",
        "About sport",
    ] {
        assert!(words.iter().any(|w| w == text), "{text} not in {words:?}");
    }
    for (name, on) in [
        ("Sport", true),
        ("Music", false),
        ("Offers", true),
        ("Events, In the app", false),
        ("Events, Mail and text", true),
    ] {
        assert_eq!(screen.is_on(name), on, "{name}");
    }
}

#[gpui::test]
fn conditional_content_follows_the_notification_opt_in(cx: &mut TestAppContext) {
    let only_opted_in = json!({
        "type": "channel_subscription", "id": "push", "subscription_id": "push",
        "display": { "name": "Push news" },
        "conditions": [{ "type": "notification_opt_in", "when_status": "opt_in" }]
    });
    let fake = Fake::new(center(json!([
        alert("Notifications are off", "opt_out"),
        only_opted_in
    ])));
    let mut screen = open(&fake, cx);
    assert!(screen.says("Notifications are off"));
    assert!(screen.find("Push news").is_none());

    screen.update(|view, cx| view.set_conditions(OPTED_IN, cx));
    assert!(!screen.says("Notifications are off"));
    assert!(screen.find("Push news").is_some());

    screen.update(|view, cx| view.refresh(cx));
    assert!(
        screen.find("Push news").is_some(),
        "a refresh forgot the condition"
    );

    screen.update(|view, cx| view.set_conditions(ConditionState::default(), cx));
    assert!(screen.says("Notifications are off"));
}

#[gpui::test]
fn an_alert_button_runs_its_actions_once_at_a_time(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([alert("Notifications are off", "opt_out")])));
    let mut screen = open(&fake, cx);
    fake.hold();
    screen.click("Turn on notifications");
    screen.click("Turn on notifications");
    assert_eq!(
        json!(fake.server().actions),
        json!([{ "enable_feature": "user_notifications" }])
    );

    fake.flow();
    screen.click("Turn on notifications");
    assert_eq!(fake.server().actions.len(), 2);
    assert!(screen.find("Dismiss").is_none());
}

#[gpui::test]
fn the_user_hears_that_an_action_failed(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([alert("Notifications are off", "opt_out")])));
    let mut screen = open(&fake, cx);
    let mut events = screen.events();
    fake.server().offline = true;
    screen.click("Turn on notifications");

    assert!(screen.says("That did not work. Please try again."));
    assert_eq!(
        events.try_recv().ok(),
        Some(PreferenceCenterEvent::ActionsFailed(down()))
    );
    screen.click("Dismiss");
    assert!(!screen.says("That did not work. Please try again."));
}

#[gpui::test]
fn an_icon_that_no_alert_uses_any_more_is_let_go(cx: &mut TestAppContext) {
    let with_alert = center(json!([alert("No notifications", "opt_out")]));
    let fake = Fake::new(with_alert.clone());
    let mut screen = open(&fake, cx);
    assert!(screen.shows_an_image());
    screen.update(|view, cx| view.refresh(cx));
    assert!(screen.shows_an_image());
    assert_eq!(fake.server().icon_loads, 1);

    fake.define(center(json!([channel("sport", "Sport")])));
    screen.update(|view, cx| view.refresh(cx));
    fake.define(with_alert);
    screen.update(|view, cx| view.refresh(cx));
    assert!(screen.shows_an_image());
    assert_eq!(fake.server().icon_loads, 2, "it was not kept meanwhile");
}

#[gpui::test]
fn a_refresh_brings_an_icon_that_did_not_load(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([alert("Notifications are off", "opt_out")])));
    fake.server().icons_offline = true;
    let mut screen = open(&fake, cx);
    assert!(screen.says("Notifications are off"));
    assert!(!screen.shows_an_image());

    fake.server().icons_offline = false;
    screen.update(|view, cx| view.refresh(cx));
    assert!(screen.shows_an_image());
}

#[gpui::test]
fn a_center_without_items_says_so(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([])));
    let mut screen = open(&fake, cx);
    assert!(screen.says("Stay in touch"));
    assert!(screen.says("There is nothing to choose here right now."));
}

#[gpui::test]
fn odd_definitions_still_draw(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([
        channel("twice", "First"),
        channel("twice", "Second"),
        { "type": "contact_subscription_group", "id": "bare", "subscription_id": "bare",
          "components": [{ "scopes": ["app", "web"] }] },
        { "type": "channel_subscription", "id": "nameless", "subscription_id": "nameless" },
        { "type": "alert", "id": "alert", "display": { "name": "Hi", "icon": "https://example.com/gone" } },
        { "type": "from_the_future", "id": "x" },
    ])));
    let mut screen = open(&fake, cx);
    screen.click("Second");
    assert!(screen.is_on("First"), "both switch the same list");
    screen.click("app, web");
    assert!(screen.is_on("app, web"));
    screen.click("nameless");
    assert!(screen.is_on("nameless"));
    assert!(screen.says("Hi"));
}

#[gpui::test]
fn a_section_without_anything_to_draw_is_not_announced(cx: &mut TestAppContext) {
    let fake = Fake::new(json!({
        "id": "prefs",
        "sections": [
            {
                "type": "section", "id": "news", "display": { "name": "News" },
                "items": [alert("Notifications are off", "opt_out")]
            },
            {
                "type": "section", "id": "later", "display": { "name": "Later" },
                "items": [{ "type": "from_the_future", "id": "x" }]
            }
        ]
    }));
    let mut screen = open(&fake, cx);
    assert!(screen.says("News"));
    assert!(!screen.says("Later"));

    screen.update(|view, cx| view.set_conditions(OPTED_IN, cx));
    assert!(!screen.says("News"));
    assert!(screen.says("There is nothing to choose here right now."));
}
