use gpui::TestAppContext;
use serde_json::json;

use crate::support::{World, scene_on_screen, way_out};

const OFFER: &str = "see_deals";

fn world() -> World {
    let mut offer = scene_on_screen("deals", way_out(json!({})));
    offer["message"]["display"]["layout"]["presentation"] = json!({
        "type": "embedded",
        "embedded_id": "home_hero",
        "default_placement": { "size": { "width": "100%", "height": 80 } },
    });
    let world = World::new();
    world.set_messages(json!([offer]));
    world
}

#[gpui::test]
fn an_embedded_message_takes_the_place_of_the_placeholder(cx: &mut TestAppContext) {
    let mut app = world().launch(cx);
    assert!(app.sees("nothing-new") && !app.sees(OFFER));
    app.open_screen("deals");
    app.until_seen(OFFER);
    assert!(!app.sees("nothing-new"));
    app.until_events("in_app_display", 1);

    app.click(OFFER);
    assert!(app.sees("nothing-new") && !app.sees(OFFER));
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolutions[0]["data"]["resolution"]["type"], "button_click");

    app.open_screen("home");
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.assert_no_violations();
}

#[gpui::test]
fn a_message_that_the_server_takes_back_leaves_the_page(cx: &mut TestAppContext) {
    let world = world();
    let mut app = world.launch(cx);
    app.open_screen("deals");
    app.until_seen(OFFER);
    let privacy = app.airship.privacy();
    privacy
        .disable([airship_gpui::Feature::InAppAutomation])
        .unwrap();
    app.until_seen("nothing-new");
    assert!(!app.sees(OFFER));
}
