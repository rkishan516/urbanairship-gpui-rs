use std::time::Duration;

use airship_gpui::AirshipExt;
use gpui::TestAppContext;
use serde_json::json;

use crate::support::{World, resolution_types, scene_on_screen, way_out};

#[gpui::test]
fn the_sdk_knows_whether_the_user_is_there(cx: &mut TestAppContext) {
    let world = World::new();
    let mut greeting = scene_on_screen("greeting", way_out(json!({})));
    greeting["triggers"] = json!([{ "id": "back", "type": "foreground", "goal": 1 }]);
    world.set_messages(json!([greeting]));
    let mut app = world.launch(cx);
    app.click("see_deals");
    app.until_gone("see_deals");

    app.window.deactivate_window();
    app.window
        .executor()
        .advance_clock(Duration::from_millis(100));
    app.window.update(|window, _| window.activate_window());
    app.settle();
    assert!(
        !app.sees("see_deals"),
        "the user went to another window of the app"
    );

    app.window.deactivate_window();
    app.window.executor().advance_clock(Duration::from_secs(1));
    app.window.update(|window, _| window.activate_window());
    app.until_seen("see_deals");
}

#[gpui::test]
fn quitting_sends_what_is_queued(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.until_events("in_app_display", 1);
    assert!(app.server.events_of_type("in_app_resolution").is_empty());
    let server = app.server.clone();
    cx.quit();
    let resolutions = server.events_of_type("in_app_resolution");
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
}

#[gpui::test]
fn quitting_sends_the_end_of_a_message_that_was_leaving(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    app.open_screen("deals");
    app.click("see_deals");
    assert!(app.sees("see_deals"), "it is on its way out");
    let server = app.server.clone();
    cx.quit();
    let resolutions = server.events_of_type("in_app_resolution");
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
}

#[gpui::test]
fn a_second_start_is_refused(cx: &mut TestAppContext) {
    let world = World::new();
    let again = world.options();
    let app = world.launch(cx);
    assert!(cx.update(|cx| airship_gpui::init(again, cx)).is_err());
    let id = cx.update(|cx| cx.airship().channel().id());
    assert_eq!(id, app.airship.channel().id());
}
