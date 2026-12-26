use gpui::{Focusable, TestAppContext, px};
use serde_json::json;

use crate::support::{App, World, open_page, resolution_types, scene_on_screen, way_out};

#[gpui::test]
fn a_click_on_a_message_closes_it_and_reaches_the_server(cx: &mut TestAppContext) {
    let button = way_out(json!({ "clipboard_action": "MIDWEEK" }));
    let mut app = World::with_scene("deals", button).launch(cx);
    app.open_screen("deals");
    app.until_seen("see_deals");
    let page = app.page.clone();
    let has_focus = |app: &mut crate::support::App| {
        let page = page.clone();
        app.window
            .update(|window, cx| page.focus_handle(cx).is_focused(window))
    };
    assert!(!has_focus(&mut app), "a dialog takes the focus");
    app.click("see_deals");
    app.until_gone("see_deals");
    assert!(has_focus(&mut app), "and gives it back");

    app.until("copied code", |app| {
        let copied = app.window.read_from_clipboard()?.text()?;
        (copied == "MIDWEEK").then_some(())
    });
    let taps = app.until_events("in_app_button_tap", 1);
    assert_eq!(taps[0]["data"]["button_identifier"], "see_deals");
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
    assert_eq!(app.server.events_of_type("in_app_display").len(), 1);

    app.until_it_can_show_again();
    app.open_screen("home");
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.assert_no_violations();
}

#[gpui::test]
fn older_messages_are_drawn_too(cx: &mut TestAppContext) {
    let mut app = World::with_samples().launch(cx);
    app.track("booking_confirmed");
    app.until_seen("shade");
    app.until("picture", |app| {
        let height = app.window.debug_bounds("panel")?.size.height;
        (height > px(500.)).then_some(())
    });
    app.press("escape");
    app.until_gone("shade");
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
}

#[gpui::test]
fn closing_the_window_closes_the_message_in_it(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    let (_other_page, mut other) = open_page(cx);
    app.window.update(|window, _| window.activate_window());
    app.open_screen("deals");
    app.until_seen("see_deals");
    assert!(
        other.debug_bounds("see_deals").is_none(),
        "it is only in the active window"
    );

    app.window.update(|window, _| window.remove_window());
    app.window = other;
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
    app.settle();
    assert_eq!(app.server.events_of_type("in_app_resolution").len(), 1);

    app.open_screen("home");
    app.open_screen("deals");
    app.click("see_deals");
    let resolutions = app.until_events("in_app_resolution", 2);
    assert_eq!(
        resolution_types(&resolutions),
        ["user_dismissed", "user_dismissed"]
    );
}

/// Nobody sees the end of its exit motion any more.
#[gpui::test]
fn a_message_that_leaves_while_its_window_closes_is_reported_once(cx: &mut TestAppContext) {
    let mut button = way_out(json!({}));
    button["button_click"] = json!(["cancel"]);
    let mut app = World::with_scene("deals", button).launch(cx);
    let (_page, other) = open_page(cx);
    app.window.update(|window, _| window.activate_window());
    app.open_screen("deals");
    app.click("see_deals");
    assert!(app.sees("see_deals"), "it is on its way out");
    app.window.update(|window, _| window.remove_window());
    app.window = other;
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);

    app.open_screen("home");
    app.open_screen("deals");
    app.settle();
    assert!(!app.sees("see_deals"), "the button ended the schedule");
    assert_eq!(app.server.events_of_type("in_app_resolution").len(), 1);
}

#[gpui::test]
fn a_message_waits_for_the_first_window(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    app.window.update(|window, _| window.remove_window());
    app.open_screen("deals");
    app.settle();
    assert!(app.server.events_of_type("in_app_display").is_empty());

    let (page, window) = open_page(cx);
    (app.page, app.window) = (page, window);
    app.click("see_deals");
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
}

#[gpui::test]
fn shared_text_goes_to_the_clipboard(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    let sharing = json!({ "share_action": "Ferries at half price" });
    let actions = app.airship.actions().clone();
    let context = airship_gpui::ActionContext::user_interaction();
    let sharing = sharing.as_object().unwrap().clone();
    app.wait_for(async move { actions.run(&sharing, context).await });
    let copied = app.window.read_from_clipboard().unwrap().text();
    assert_eq!(copied.as_deref(), Some("Ferries at half price"));
    app.until_seen("airship-notice");
    app.until_gone("airship-notice");
}

#[gpui::test]
fn a_closed_window_counts_the_time_up_to_its_end(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    let (_page, other) = open_page(cx);
    app.window.update(|window, _| window.activate_window());
    let opened = app.window.executor().now();
    app.open_screen("deals");
    app.until_seen("see_deals");
    let seen = app.window.executor().now();
    app.wait(2);
    let closed = app.window.executor().now();
    app.window.update(|window, _| window.remove_window());
    app.window = other;
    let resolutions = app.until_events("in_app_resolution", 1);
    let resolution = &resolutions[0]["data"]["resolution"];
    let display_time: f64 = resolution["display_time"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let least = closed.duration_since(seen).as_secs_f64();
    let most = closed.duration_since(opened).as_secs_f64();
    assert!(least >= 2., "{least}");
    assert!(
        (least - 0.001..most + 0.001).contains(&display_time),
        "{display_time} is not between {least} and {most}"
    );
}

/// Web SDK 2.25.2 reports such a scene the same way.
#[gpui::test]
fn a_scene_that_closes_itself_at_open_counts_as_one_display(cx: &mut TestAppContext) {
    let world = World::new();
    let is_new = json!({ "not": { "key": "seen", "value": { "equals": 1 } } });
    let mut view = way_out(json!({}));
    view["state_triggers"] = json!([{
        "identifier": "at_open",
        "trigger_when_state_matches": is_new,
        "on_trigger": { "outcomes": [{ "type": "dismiss" }] },
    }]);
    let view = json!({ "type": "state_controller", "view": view });
    let mut flash = scene_on_screen("deals", view);
    flash["frequency_constraint_ids"] = json!(["twice"]);
    let payload = json!({
        "in_app_messages": [flash],
        "frequency_constraints": [{ "id": "twice", "boundary": 2, "range": 1, "period": "days" }],
    });
    world
        .server
        .set_remote_data_payload("in_app_messages", payload);
    let mut app = world.launch(cx);
    let told = |app: &App| -> Vec<String> {
        let events = app.server.events().into_iter();
        let types = events.map(|it| it["type"].as_str().unwrap().to_owned());
        types.filter(|it| it.starts_with("in_app_")).collect()
    };
    let once = ["in_app_display", "in_app_resolution"];

    app.open_screen("deals");
    app.until_events("in_app_resolution", 1);
    app.until_it_can_show_again();
    assert_eq!(told(&app), once);
    app.open_screen("deals");
    let resolutions = app.until_events("in_app_resolution", 2);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"; 2]);
    app.until_it_can_show_again();
    app.open_screen("deals");
    app.settle();
    assert_eq!(told(&app), [once, once].concat(), "its limit is two a day");
}

/// Taps "do not show again", which also shows a label, and tells whether the message comes again.
fn shows_again_after_cancel(is_broken: bool, cx: &mut TestAppContext) -> bool {
    let mut never = way_out(json!({}));
    never["button_click"] = json!(["cancel"]);
    never["event_handlers"] = json!([{
        "type": "tap", "state_actions": [{ "type": "set", "key": "late", "value": true }],
    }]);
    let when = json!({ "key": "late", "value": { "equals": true } });
    let mut late = json!({
        "type": "label", "text": "Late", "text_appearance": { "font_size": 16 },
        "visibility": { "default": false, "invert_when_state_matches": when },
    });
    if is_broken {
        late.as_object_mut().unwrap().remove("text_appearance");
    }
    let row = |view| json!({ "size": { "width": "100%", "height": "auto" }, "view": view });
    let view = json!({ "type": "state_controller", "view": {
        "type": "linear_layout", "direction": "vertical", "items": [row(never), row(late)],
    } });
    let mut app = World::with_scene("deals", view).launch(cx);
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.click("see_deals");
    app.until_gone("see_deals");
    app.until_it_can_show_again();
    app.open_screen("home");
    app.open_screen("deals");
    app.settle();
    app.sees("see_deals")
}

/// The Web SDK takes such a scene away before it hears of the cancel, and shows the message again
/// after the next start.
#[gpui::test]
fn a_message_that_breaks_while_it_is_cancelled_can_show_again(cx: &mut TestAppContext) {
    assert!(shows_again_after_cancel(true, cx));
}

#[gpui::test]
fn a_message_that_is_cancelled_does_not_show_again(cx: &mut TestAppContext) {
    assert!(!shows_again_after_cancel(false, cx));
}
