//! The pictures of a message are there before the message is.

use std::{io::Cursor, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::support::{App, World, scene_on_screen, way_out};

const HARBOR: &str = "/images/harbor.png";
const LOST: &str = "/images/lost.png";

fn picture(url: &str) -> Value {
    json!({ "type": "media", "media_type": "image", "media_fit": "center_inside", "url": url })
}

/// The pictures over each other, and a button to leave.
fn story(pictures: &[Value]) -> Value {
    let mut items = vec![json!({
        "size": { "width": "auto", "height": "auto" },
        "view": way_out(json!({})),
    })];
    items.extend(
        pictures
            .iter()
            .map(|picture| json!({ "size": { "width": 160, "height": "auto" }, "view": picture })),
    );
    json!({ "type": "linear_layout", "direction": "vertical", "items": items })
}

fn at(world: &World, path: &str) -> String {
    format!("{}{path}", world.server.url())
}

fn asked(app: &App, path: &str) -> usize {
    app.server.requests_to(path).len()
}

/// Opens the screen, and gives everything the time that a message takes to show.
fn open(app: &mut App, screen: &'static str) {
    app.open_screen(screen);
    app.settle();
    app.settle();
}

fn is_shown(app: &mut App) -> bool {
    app.sees("see_deals")
}

#[gpui::test]
fn a_message_waits_for_its_picture(cx: &mut TestAppContext) {
    let world = World::new();
    let harbor = at(&world, HARBOR);
    world.set_messages(json!([scene_on_screen(
        "deals",
        story(&[picture(&harbor)])
    )]));
    let answer_takes = Duration::from_secs(5);
    world.server.delay_next(HARBOR, 1, answer_takes);
    let mut app = world.launch(cx);

    app.open_screen("deals");
    app.until("request for the picture", |app| {
        (asked(app, HARBOR) == 1).then_some(())
    });
    app.settle();
    assert!(!is_shown(&mut app), "the picture is still under way");

    app.until_seen("see_deals");
    assert_eq!(asked(&app, HARBOR), 1);
}

#[gpui::test]
fn a_picture_is_asked_for_once(cx: &mut TestAppContext) {
    let world = World::new();
    let harbor = at(&world, HARBOR);
    let twice = story(&[picture(&harbor), picture(&harbor)]);
    world.set_messages(json!([scene_on_screen("deals", twice)]));
    let mut app = world.launch(cx);

    for _ in 0..2 {
        app.open_screen("deals");
        app.click("see_deals");
        app.until_gone("see_deals");
        app.until_it_can_show_again();
    }
    assert_eq!(asked(&app, HARBOR), 1);
}

/// Not only when the next message comes, which may be days later.
#[gpui::test]
fn a_large_picture_takes_the_room_of_older_ones_once_it_is_there(cx: &mut TestAppContext) {
    let mut large = Cursor::new(Vec::new());
    let pixels = image::GrayImage::new(3600, 3600);
    pixels
        .write_to(&mut large, image::ImageFormat::Png)
        .unwrap();
    let large = format!(
        "data:image/png;base64,{}",
        STANDARD.encode(large.into_inner())
    );
    let world = World::new();
    let harbor = at(&world, HARBOR);
    world.set_messages(json!([
        scene_on_screen("deals", story(&[picture(&harbor)])),
        scene_on_screen("tour", story(&[picture(&large)])),
    ]));
    let mut app = world.launch(cx);

    for screen in ["deals", "tour", "deals"] {
        app.open_screen(screen);
        app.until_seen("see_deals");
        app.click("see_deals");
        app.until_gone("see_deals");
        app.until_it_can_show_again();
    }
    assert_eq!(asked(&app, HARBOR), 2);
}

#[gpui::test]
fn a_message_with_a_lost_picture_never_shows(cx: &mut TestAppContext) {
    let world = World::new();
    let lost = at(&world, LOST);
    let good = at(&world, HARBOR);
    let pages = json!({
        "type": "pager_controller",
        "identifier": "tour",
        "view": { "type": "pager", "items": [
            { "identifier": "one", "view": way_out(json!({})) },
            { "identifier": "two", "view": picture(&lost) },
        ] },
    });
    world.set_messages(json!([
        scene_on_screen("tour", pages),
        scene_on_screen("deals", story(&[picture(&good)])),
    ]));
    let mut app = world.launch(cx);

    open(&mut app, "tour");
    open(&mut app, "tour");
    assert!(!is_shown(&mut app));
    assert_eq!(asked(&app, LOST), 1, "it is asked for once in a run");
    assert!(app.server.events_of_type("in_app_display").is_empty());
    assert!(app.server.events_of_type("in_app_resolution").is_empty());

    app.open_screen("deals");
    app.until_seen("see_deals");
}

#[gpui::test]
fn an_embedded_message_with_a_lost_picture_never_shows(cx: &mut TestAppContext) {
    let world = World::new();
    let embedded = |screen: &str, path: &str| {
        let mut message = scene_on_screen(screen, story(&[picture(&at(&world, path))]));
        message["message"]["display"]["layout"]["presentation"] = json!({
            "type": "embedded",
            "embedded_id": "home_hero",
            "default_placement": { "size": { "width": "100%", "height": "auto" } },
        });
        message
    };
    world.set_messages(json!([embedded("tour", LOST), embedded("deals", HARBOR)]));
    let mut app = world.launch(cx);

    open(&mut app, "tour");
    assert!(app.sees("nothing-new"));
    assert!(!is_shown(&mut app));

    app.open_screen("deals");
    app.until_seen("see_deals");
    assert_eq!(asked(&app, HARBOR), 1);
}

#[gpui::test]
fn what_the_layout_says_about_a_picture_decides(cx: &mut TestAppContext) {
    let world = World::new();
    let harbor = at(&world, HARBOR);
    let lost = at(&world, LOST);
    let png = app_icon();
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'></svg>";
    let mut other_scheme = picture(&harbor);
    other_scheme["url_selectors"] =
        json!([{ "platform": "web", "dark_mode": true, "url": lost.clone() }]);
    let mut other_state = picture(&harbor);
    other_state["view_overrides"] = json!({ "url": [{
        "when_state_matches": { "scope": ["step"], "value": { "equals": "last" } },
        "value": lost.clone(),
    }] });
    let video = json!({
        "type": "media", "media_type": "video", "media_fit": "center_inside", "url": lost,
    });
    let cases = [
        ("other_scheme", other_scheme, true),
        ("other_state", other_state, true),
        ("video", video, true),
        (
            "inline",
            picture(&format!("data:image/png;base64,{png}")),
            true,
        ),
        (
            "broken_inline",
            picture("data:image/png;base64,AAAA"),
            false,
        ),
        (
            "text_inline",
            picture(&format!("data:text/plain,{svg}")),
            false,
        ),
    ];
    let messages: Vec<_> = cases
        .iter()
        .map(|(screen, view, _)| scene_on_screen(screen, story(std::slice::from_ref(view))))
        .collect();
    world.set_messages(json!(messages));
    let mut app = world.launch(cx);

    for (screen, _, shows) in cases {
        if shows {
            app.open_screen(screen);
            app.until_seen("see_deals");
            app.click("see_deals");
            app.until_gone("see_deals");
        } else {
            open(&mut app, screen);
            assert!(!is_shown(&mut app), "{screen}");
        }
    }
    assert_eq!(asked(&app, LOST), 0);
}

fn app_icon() -> String {
    STANDARD.encode(include_bytes!("../../../airship-ui/tests/fixtures/red.png"))
}
