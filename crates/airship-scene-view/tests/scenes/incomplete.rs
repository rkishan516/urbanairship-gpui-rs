//! What a view that lacks a part looks like. The places are those at which the Web SDK 2.25.2
//! shows the same layouts, except where a test says otherwise.

use airship_scene_view::SceneViewEvent;
use gpui::{TestAppContext, px};
use serde_json::{Value, json};

use crate::sample::{
    button, column, label, lasts, list, merged, page, setter, sized, tour, visible_when, with_state,
};
use crate::support::{Host, Scene, full};

/// The view between two labels, 100 high if `height` is.
fn between(view: Value, height: Value) -> Value {
    let rows = [
        sized(json!("100%"), json!(20), label("Before")),
        sized(json!("auto"), height, view),
        sized(json!("100%"), json!(20), label("After")),
    ];
    list("vertical", rows.to_vec())
}

fn gap(scene: &mut Scene) -> gpui::Pixels {
    scene.at("After").top() - scene.at("Before").bottom()
}

#[gpui::test]
fn an_icon_that_is_not_there_takes_no_room(cx: &mut TestAppContext) {
    let black = json!({ "default": { "hex": "#000000" } });
    for icon in [
        json!(null),
        json!({ "type": "icon", "color": black }),
        json!({ "type": "icon", "icon": "hologram", "color": black }),
    ] {
        let view = json!({ "type": "icon_view", "icon": icon });
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(between(view, json!("auto"))));
        assert_eq!(gap(&mut scene), px(0.), "{icon}");
    }
}

#[gpui::test]
fn a_page_or_a_video_without_an_address_leaves_its_place_empty(cx: &mut TestAppContext) {
    for view in [
        json!({ "type": "web_view" }),
        json!({ "type": "web_view", "url": null }),
        json!({ "type": "media", "media_type": "video" }),
        json!({ "type": "media", "media_type": "video", "url": null }),
    ] {
        let mut cx = cx.clone();
        let layout = full(between(view.clone(), json!(100)));
        let mut scene = Scene::settled(&mut cx, layout);
        assert_eq!(gap(&mut scene), px(100.), "{view}");
        assert!(!scene.has("way_out"), "{view}");
    }
}

/// The Web SDK puts these cells on top of each other in one row, where nobody can read them.
#[gpui::test]
fn cells_of_a_grid_without_columns_come_below_each_other(cx: &mut TestAppContext) {
    let cell = |name: &str| sized(json!("100%"), json!(30), label(name));
    for columns in [
        json!({ "count": 2 }),
        json!({ "type": "fixed" }),
        json!({ "type": "odd", "count": 2 }),
    ] {
        let view = json!({
            "type": "grid_layout", "config": { "columns": columns },
            "items": [cell("one"), cell("two")],
        });
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(view));
        let (one, two) = (scene.at("one"), scene.at("two"));
        assert_eq!(two.origin.x, one.origin.x, "{columns}");
        assert_eq!(two.top() - one.top(), px(30.), "{columns}");
    }
}

fn without_a_colour(text: &str) -> Value {
    let mut label = label(text);
    label.as_object_mut().unwrap().remove("text_appearance");
    label
}

fn row(view: Value) -> Value {
    sized(json!("100%"), json!("auto"), view)
}

#[gpui::test]
fn the_window_decides_whether_an_unreadable_view_is_in_the_way(cx: &mut TestAppContext) {
    for (hides_in, width, height, shows) in [
        ("portrait", 480., 640., true),
        ("landscape", 480., 640., false),
        ("landscape", 1280., 800., true),
        ("portrait", 1280., 800., false),
    ] {
        let mut broken = without_a_colour("Broken");
        broken["visibility"] = json!({
            "default": true,
            "invert_when_state_matches": {
                "scope": ["$environment", "window"], "key": "orientation",
                "value": { "equals": hides_in },
            },
        });
        let layout = full(list("vertical", vec![row(label("Beside")), row(broken)]));
        let mut cx = cx.clone();
        let mut scene = Scene::with(&mut cx, layout, Host::default(), move |options| {
            options.environment.window.width = width;
            options.environment.window.height = height;
        });
        let is_refused = scene
            .take_events()
            .iter()
            .any(|event| matches!(event, SceneViewEvent::NotDisplayable(_)));
        assert_eq!(!is_refused, shows, "hidden in {hides_in}, {width}x{height}");
    }
}

/// What the scene told since the last time, in short.
fn told(scene: &mut Scene) -> Vec<&'static str> {
    let events = scene.take_events();
    let short = |event: &SceneViewEvent| match event {
        SceneViewEvent::Report { report, .. } => Some(report.event_type()),
        SceneViewEvent::RunActions { .. } => Some("actions"),
        SceneViewEvent::Dismissed { cancel: false } => Some("gone"),
        _ => None,
    };
    events.iter().filter_map(short).collect()
}

/// The Web SDK takes the scene away at once. It tells what led there, but not that the scene
/// ended, not even if the same tap closes it.
#[gpui::test]
fn a_scene_goes_away_when_an_unreadable_view_would_show(cx: &mut TestAppContext) {
    let tap = "in_app_button_tap";
    let actions = json!({ "actions": { "add_tags_action": "later" } });
    let dismiss = json!({ "button_click": ["dismiss"] });
    let broken = || without_a_colour("Late");
    for (extra, late, at_once, after_a_second) in [
        (&actions, label("Late"), vec![tap, "actions"], vec![]),
        (&actions, broken(), vec![tap, "actions", "gone"], vec![]),
        (
            &dismiss,
            label("Late"),
            vec![tap],
            vec!["in_app_resolution", "gone"],
        ),
        (&dismiss, broken(), vec![tap, "gone"], vec![]),
    ] {
        let go = merged(setter("go", "step", json!(1)), extra.clone());
        let late = visible_when(late, "step", json!(1));
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(with_state(column(vec![go, late]))));
        scene.take_events();
        scene.click("go");
        assert_eq!(told(&mut scene), at_once, "{extra}");
        assert_eq!(scene.has("go"), !at_once.contains(&"gone"), "{extra}");
        scene.wait(1.);
        assert_eq!(told(&mut scene), after_a_second, "{extra}");
    }
}

/// The third of four pages. The Web SDK builds it together with the second one.
#[gpui::test]
fn a_scene_goes_away_before_the_page_in_front_of_an_unreadable_one(cx: &mut TestAppContext) {
    let next = || button("next", json!({ "button_click": ["pager_next"] }));
    let by_tap = "in_app_button_tap";
    let by_time = "in_app_page_action";
    for (seconds, third, expected) in [
        (0., label("Third"), vec![by_tap, "in_app_page_view"]),
        (0., without_a_colour("Third"), vec![by_tap, "gone"]),
        (2., label("Third"), vec![by_time, "in_app_page_view"]),
        (2., without_a_colour("Third"), vec![by_time, "gone"]),
    ] {
        let extra = if seconds > 0. {
            lasts(seconds)
        } else {
            json!({})
        };
        let pages = vec![
            page("one", extra),
            page("two", json!({})),
            page("three", json!({ "view": third })),
            page("four", json!({})),
        ];
        let mut cx = cx.clone();
        let mut scene = Scene::settled(&mut cx, full(tour(json!({}), pages, vec![next()])));
        scene.take_events();
        if seconds > 0. {
            scene.wait(seconds);
        } else {
            scene.click("next");
        }
        assert_eq!(told(&mut scene), expected, "after {seconds} s");
    }
}
