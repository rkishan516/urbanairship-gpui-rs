use airship_preference_view::PreferenceCenterTheme;
use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::{alert, center, channel, fake::Fake, group, screen::open};

const WORDY: &str = "A name that is much longer than a narrow window is wide, so it has to wrap";

#[gpui::test]
fn every_control_stays_inside_a_narrow_and_a_wide_window(cx: &mut TestAppContext) {
    let mut wordy = group("many", "Many");
    wordy["components"] = (0..6)
        .map(|n| json!({ "scopes": ["app"], "display": { "name": format!("Channel number {n}") } }))
        .collect();
    let fake = Fake::new(center(json!([
        alert("Notifications are off", "opt_out"),
        channel("sport", WORDY),
        wordy
    ])));
    let mut screen = open(&fake, cx);
    for width in [280., 480., 1600.] {
        screen.resize(width, 1400.);
        for name in [
            "Turn on notifications",
            WORDY,
            "Many, Channel number 0",
            "Many, Channel number 5",
        ] {
            assert!(screen.in_view(name), "{name} at {width}");
        }
    }
    let row = screen.bounds(WORDY);
    let window = screen.window();
    assert!(row.size.width <= px(720.));
    assert_eq!(row.center().x, window.center().x);
}

#[gpui::test]
fn a_long_center_scrolls_with_the_wheel(cx: &mut TestAppContext) {
    let items: Vec<Value> = (0..30)
        .map(|n| channel(&format!("list-{n}"), &format!("Topic {n}")))
        .collect();
    let mut screen = open(&Fake::new(center(json!(items))), cx);
    assert!(!screen.in_view("Topic 29"));
    screen.cx.simulate_event(gpui::ScrollEvent {
        position: point(px(100.), px(300.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-9000.))),
        ..Default::default()
    });
    assert!(screen.in_view("Topic 29"));
}

#[gpui::test]
fn the_theme_changes_the_size_of_things(cx: &mut TestAppContext) {
    let mut screen = open(&Fake::new(center(json!([channel("sport", "Sport")]))), cx);
    screen.resize(1600., 900.);
    screen.update(|view, cx| {
        let mut theme = PreferenceCenterTheme::default();
        theme.spacing.max_width = px(400.);
        theme.spacing.item_x = px(20.);
        view.set_theme(theme, cx);
    });
    assert_eq!(screen.bounds("Sport").size.width, px(360.));
}
