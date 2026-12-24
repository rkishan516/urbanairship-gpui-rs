use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::{alert, center, channel, fake::Fake, group, screen::open};

fn long() -> Fake {
    let items: Vec<Value> = (0..30)
        .map(|n| channel(&format!("list-{n}"), &format!("Topic {n}")))
        .collect();
    Fake::new(center(json!(items)))
}

#[gpui::test]
fn tab_reaches_every_control_in_order_and_keys_use_them(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([
        alert("Notifications are off", "opt_out"),
        channel("sport", "Sport"),
        group("events", "Events"),
    ])));
    let mut screen = open(&fake, cx);
    let order = [
        "Turn on notifications",
        "Sport",
        "Events, In the app",
        "Events, Mail and text",
        "Turn on notifications",
    ];
    for name in order {
        screen.press("tab");
        assert_eq!(screen.focused().as_deref(), Some(name));
    }
    screen.press("enter tab space tab tab space");
    assert_eq!(fake.server().actions.len(), 1);
    assert!(screen.is_on("Sport"));
    assert!(screen.is_on("Events, Mail and text"));
    screen.press("shift-tab enter");
    assert!(screen.is_on("Events, In the app"));
}

#[gpui::test]
fn a_focused_control_scrolls_into_view(cx: &mut TestAppContext) {
    let mut screen = open(&long(), cx);
    assert!(!screen.in_view("Topic 29"));
    for n in 0..30 {
        screen.press("tab");
        assert!(screen.in_view(&format!("Topic {n}")), "Topic {n}");
    }
    screen.press("tab");
    assert_eq!(screen.focused().as_deref(), Some("Topic 0"));
    assert!(screen.in_view("Topic 0"));
}

#[gpui::test]
fn the_page_scrolls_with_keys(cx: &mut TestAppContext) {
    let mut screen = open(&long(), cx);
    screen.press("end");
    assert!(screen.in_view("Topic 29"));
    screen.press("home");
    assert!(screen.in_view("Topic 0"));
    let start = screen.bounds("Topic 0").top();
    screen.press("down");
    let line = start - screen.bounds("Topic 0").top();
    screen.press("up pagedown");
    let page = start - screen.bounds("Topic 0").top();
    assert!(line > gpui::px(0.) && page > line * 4., "{line:?} {page:?}");
    screen.press("pageup up up");
    assert_eq!(screen.bounds("Topic 0").top(), start);
}

#[gpui::test]
fn the_keyboard_goes_on_after_the_focused_control_disappears(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    fake.server().offline = true;
    let mut screen = open(&fake, cx);
    screen.press("tab");
    assert_eq!(screen.focused().as_deref(), Some("Try again"));
    fake.server().offline = false;
    screen.press("enter tab space");
    assert!(screen.is_on("Sport"));
}

#[gpui::test]
fn focus_stays_on_the_same_item_when_the_definition_changes(cx: &mut TestAppContext) {
    let fake = Fake::new(center(json!([channel("sport", "Sport")])));
    let mut screen = open(&fake, cx);
    screen.press("tab");
    fake.define(center(json!([
        channel("music", "Music"),
        channel("sport", "Sport")
    ])));
    screen.update(|view, cx| view.refresh(cx));
    assert_eq!(screen.focused().as_deref(), Some("Sport"));
}

#[gpui::test]
fn the_message_can_be_dismissed_and_does_not_hide_the_focused_control(cx: &mut TestAppContext) {
    let fake = long();
    let mut screen = open(&fake, cx);
    screen.press("shift-tab");
    assert_eq!(screen.focused().as_deref(), Some("Topic 29"));
    fake.server().offline = true;
    screen.press("space");
    let message = screen.bounds("Dismiss");
    assert!(screen.bounds("Topic 29").bottom() <= message.top());
    screen.press("tab");
    assert_eq!(screen.focused().as_deref(), Some("Dismiss"));
    screen.press("enter");
    assert!(screen.find("Dismiss").is_none());
    screen.press("tab");
    assert_eq!(screen.focused().as_deref(), Some("Topic 0"));
}
