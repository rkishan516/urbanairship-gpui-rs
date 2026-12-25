//! What the scene asks of the host, and what the host hears from it.

use std::cell::RefCell;
use std::rc::Rc;

use airship_layout::legacy::DisplayContent;
use airship_layout::model::{AirshipLayout, View};
use airship_layout::report::Resolution;
use airship_layout::scene::AsyncViewError;
use airship_scene_view::{
    HostView, NotDisplayable, Obstacle, SceneViewEvent, VideoPlayer, can_display,
};
use gpui::{
    AnyView, Context, Hsla, IntoElement, Render, TestAppContext, Window, div, prelude::*, px, rgb,
};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full};

fn tall(view: Value) -> AirshipLayout {
    full(list(
        "vertical",
        vec![sized(json!("100%"), json!(200), view)],
    ))
}

struct Map;

impl Render for Map {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().debug_selector(|| "map".into())
    }
}

#[gpui::test]
fn events_come_in_the_order_they_happen(cx: &mut TestAppContext) {
    let close = json!({ "button_click": ["cancel"], "actions": { "add_tags_action": "later" } });
    let mut scene = Scene::open(cx, full(column(vec![button("no", close)])));
    scene.click("no");
    scene.wait(1.);
    let names: Vec<_> = scene
        .take_events()
        .into_iter()
        .map(|event| match event {
            SceneViewEvent::Displayed => "displayed".to_owned(),
            SceneViewEvent::Report { report, .. } => report.event_type().to_owned(),
            SceneViewEvent::RunActions { actions, context } => {
                assert_eq!(context.button_identifier.as_deref(), Some("no"));
                format!("{actions:?}").replace(' ', "")
            }
            SceneViewEvent::Dismissed { cancel } => format!("dismissed {cancel}"),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(names.len(), 6, "{names:?}");
    assert_eq!(
        names[..3],
        ["displayed", "in_app_display", "in_app_button_tap"]
    );
    assert!(names[3..5].contains(&"in_app_resolution".to_owned()));
    assert_eq!(names[5], "dismissed true");
}

#[gpui::test]
fn the_host_can_close_a_scene(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(label("Hello")));
    let view = scene.view.clone();
    scene.reports();
    view.update_in(scene.cx, |view, window, cx| {
        view.dismiss(Resolution::UserDismissed, window, cx);
        view.dismiss(Resolution::UserDismissed, window, cx);
    });
    assert_eq!(scene.reports().len(), 1);
    scene.wait(1.);
    assert!(scene.is_dismissed());
}

#[gpui::test]
fn a_custom_view_of_the_host_shows(cx: &mut TestAppContext) {
    let view = json!({ "type": "custom_view", "name": "map", "properties": { "zoom": 3 } });
    let host = Host {
        custom_view: Some("map"),
        host_view: Some(Box::new(|wanted, _, cx| {
            let HostView::Custom { name, properties } = wanted else {
                return None;
            };
            assert_eq!((name.as_str(), &properties["zoom"]), ("map", &json!(3)));
            Some(AnyView::from(cx.new(|_| Map)))
        })),
        ..Host::default()
    };
    let mut scene = Scene::with(cx, tall(view), host, |_| {});
    assert_eq!(scene.at("map").size.height, gpui::px(200.));
}

#[gpui::test]
fn a_missing_custom_view_stops_the_display(cx: &mut TestAppContext) {
    let view = json!({ "type": "custom_view", "name": "map", "properties": {} });
    let layout = tall(view);
    let reason = NotDisplayable {
        obstacles: vec![Obstacle::CustomView { name: "map".into() }],
    };
    assert_eq!(can_display(&layout, &Host::default()), Err(reason.clone()));
    let mut scene = Scene::open(cx, layout);
    scene.wait(1.);
    assert!(!scene.has("panel"));
    let events = scene.take_events();
    assert!(
        matches!(events.as_slice(), [SceneViewEvent::NotDisplayable(it)] if *it == reason),
        "{events:?}"
    );
}

#[gpui::test]
fn only_layouts_within_the_deepest_view_show(cx: &mut TestAppContext) {
    let nested = |depth: usize| {
        let content = label("Deep");
        full((1..depth).fold(content, |view, _| column(vec![view])))
    };
    let deepest = nested(View::MAX_DEPTH);
    assert_eq!(can_display(&deepest, &Host::default()), Ok(()));
    let mut scene = Scene::open(cx, deepest);
    assert!(scene.has("Deep"));
    let refused = can_display(&nested(View::MAX_DEPTH + 1), &Host::default());
    assert_eq!(refused.unwrap_err().obstacles.len(), 1);
}

/// A view of a type that is known nowhere, with content that is.
fn hologram() -> Value {
    json!({ "type": "hologram", "background_color": hex("#FF0000"), "view": label("Inside") })
}

/// As on the web, where everything else stays where it is.
#[gpui::test]
fn a_view_of_an_unknown_type_leaves_its_place_empty(cx: &mut TestAppContext) {
    let nameless = json!({ "background_color": hex("#FF0000"), "view": label("Inside") });
    let rows = [
        (20, label("Before")),
        (40, hologram()),
        (50, nameless),
        (20, label("After")),
    ];
    let rows = rows.map(|(height, view)| sized(json!("100%"), json!(height), view));
    let layout = full(list("vertical", rows.to_vec()));
    assert_eq!(can_display(&layout, &Host::default()), Ok(()));
    let mut scene = Scene::open(cx, layout);
    scene.wait(0.5);
    assert!(!scene.has("Inside"));
    assert_eq!(scene.at("After").top() - scene.at("Before").top(), px(110.));
    let red = Hsla::from(rgb(0xFF0000));
    let painted = scene.cx.update(|window, _| window.painted_quads());
    assert!(!painted.iter().any(|quad| quad.background == red.into()));
}

#[gpui::test]
fn a_page_of_an_unknown_type_is_turned_like_any_other(cx: &mut TestAppContext) {
    let unknown = page("second", json!({ "view": hologram() }));
    let pages = vec![page("first", json!({})), unknown, page("third", json!({}))];
    let next = button("next", json!({ "button_click": ["pager_next"] }));
    let mut scene = Scene::open(cx, full(tour(json!({}), pages, vec![next])));
    scene.click("next");
    scene.wait(1.);
    assert!(!scene.has("first text") && !scene.has("Inside"));
    scene.click("next");
    scene.wait(1.);
    assert!(scene.has("third text"));
    let reports = scene.reports().into_iter();
    let views = reports.filter(|it| it[0] == "in_app_page_view");
    let seen: Vec<_> = views.map(|it| it[1]["page_identifier"].clone()).collect();
    assert_eq!(seen, ["first", "second", "third"]);
}

#[gpui::test]
fn a_scene_without_any_known_view_is_refused(_: &mut TestAppContext) {
    let around = |kind: &str| json!({ "type": kind, "identifier": "it", "view": hologram() });
    for view in [
        hologram(),
        around("state_controller"),
        around("button_layout"),
        column(vec![hologram(), hologram()]),
    ] {
        let refused = can_display(&full(view), &Host::default()).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "the view type hologram is not supported (unknown view type hologram)"
        );
    }
}

/// The web shows nothing of such a scene either.
#[gpui::test]
fn a_known_view_that_cannot_be_read_stops_the_display(_: &mut TestAppContext) {
    let wordless = json!({ "type": "label_button", "identifier": "wordless" });
    let views = vec![label("Beside"), hologram(), wordless];
    let refused = can_display(&full(column(views)), &Host::default()).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "the view type label_button is not supported (missing field `label`)"
    );
}

#[gpui::test]
fn a_page_and_a_video_open_outside(cx: &mut TestAppContext) {
    let page = json!({ "type": "web_view", "url": "https://example.com/page" });
    let video = json!({
        "type": "media", "media_type": "youtube", "media_fit": "center_inside",
        "url": "https://www.youtube.com/embed/abc", "content_description": "The trailer",
    });
    for (view, url) in [
        (page, "https://example.com/page"),
        (video, "https://www.youtube.com/embed/abc"),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, tall(view));
        scene.click("way_out");
        assert_eq!(scene.urls(), [url]);
        assert!(!scene.is_dismissed());
    }
}

#[gpui::test]
fn an_html_message_needs_a_web_view(cx: &mut TestAppContext) {
    let message = || {
        let display = json!({ "url": "https://example.com/message" });
        let content = DisplayContent::parse("html", display).unwrap();
        content.into_layout().unwrap()
    };
    let url = "https://example.com/message".to_owned();
    let reason = NotDisplayable {
        obstacles: vec![Obstacle::WebPage { url }],
    };
    assert_eq!(can_display(&message(), &Host::default()), Err(reason));
    let host = Host {
        provides_web_view: true,
        host_view: Some(Box::new(|wanted, _, cx| {
            assert!(matches!(wanted, HostView::Web { .. }));
            Some(AnyView::from(cx.new(|_| Map)))
        })),
        ..Host::default()
    };
    let mut scene = Scene::with(cx, message(), host, |_| {});
    assert!(scene.has("map"));
}

#[gpui::test]
fn older_messages_show_their_parts(cx: &mut TestAppContext) {
    for kind in ["modal", "fullscreen"] {
        let display = json!({
            "heading": { "text": "News" }, "body": { "text": "Read this" },
            "buttons": [{ "id": "ok", "label": { "text": "Fine" }, "behavior": "dismiss" }],
            "footer": { "id": "more", "label": { "text": "More" } },
        });
        let content = DisplayContent::parse(kind, display).unwrap();
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, content.into_layout().unwrap());
        scene.wait(0.5);
        assert!(scene.has("News") && scene.has("Read this") && scene.has("More"));
        assert_eq!(scene.names_of("Dialog"), ["News"]);
        scene.click("Fine");
        let reports = scene.reports();
        let resolution = &reports.last().unwrap()[1]["resolution"];
        assert_eq!(resolution["type"], "button_click");
        scene.wait(0.5);
        assert!(scene.is_dismissed());
    }
}

fn later() -> AirshipLayout {
    let status = |is: &str| {
        json!({
            "default": false,
            "invert_when_state_matches": {
                "scope": ["$asyncView", "current"], "key": "status", "value": { "equals": is },
            },
        })
    };
    let placeholder = column(vec![
        merged(label("Loading"), json!({ "visibility": status("loading") })),
        merged(
            button("again", json!({ "button_click": ["async_view_retry"] })),
            json!({ "visibility": status("error") }),
        ),
    ]);
    full(json!({
        "type": "async_view_controller", "identifier": "later", "placeholder": placeholder,
        "request": { "type": "content", "url": "https://example.com/view.json" },
        "retry": { "max_retries": 0 },
    }))
}

#[gpui::test]
fn content_that_loads_later_takes_its_place(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, later());
    assert!(scene.has("Loading"));
    let (url, answer) = scene.host.loads.borrow_mut().pop().unwrap();
    assert_eq!(url, "https://example.com/view.json");
    answer.send(Err(AsyncViewError::Client)).ok();
    scene.cx.run_until_parked();
    assert!(!scene.has("Loading"));
    scene.click("again");
    assert!(scene.has("Loading"));
    let (_, answer) = scene.host.loads.borrow_mut().pop().unwrap();
    answer.send(Ok(label("Here it is"))).ok();
    scene.cx.run_until_parked();
    assert!(scene.has("Here it is"));
    assert!(!scene.has("Loading"));
}

#[gpui::test]
fn content_that_never_comes_is_given_up(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, later());
    scene.wait(59.);
    assert!(scene.has("Loading"));
    scene.wait(2.);
    assert!(scene.has("again"));
}

/// Says which address it was made for.
struct Clip(String);

impl Render for Clip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let is_second = self.0.ends_with("second.mp4");
        div()
            .size_full()
            .debug_selector(move || if is_second { "second" } else { "first" }.into())
    }
}

#[gpui::test]
fn a_new_address_gets_a_new_player(cx: &mut TestAppContext) {
    let host = Host {
        provides_video: true,
        host_view: Some(Box::new(|wanted, _, cx| {
            let HostView::Video(video) = wanted else {
                return None;
            };
            Some(AnyView::from(cx.new(|_| Clip(video.url))))
        })),
        ..Host::default()
    };
    let clip = json!({
        "type": "media", "media_type": "video", "media_fit": "center_inside",
        "url": "https://example.com/first.mp4",
        "view_overrides": { "url": [{
            "when_state_matches": { "key": "more", "value": { "equals": true } },
            "value": "https://example.com/second.mp4",
        }] },
    });
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(200), clip),
            sized(json!("100%"), json!(30), setter("go", "more", json!(true))),
            sized(
                json!("100%"),
                json!(30),
                setter("back", "more", json!(false)),
            ),
        ],
    );
    let mut scene = Scene::with(cx, full(with_state(view)), host, |_| {});
    assert!(scene.has("first"));
    scene.click("go");
    assert!(scene.has("second") && !scene.has("first"));
    scene.click("back");
    assert!(scene.has("first") && !scene.has("second"));
}

/// A video player that says what it was told.
struct Player {
    video: VideoPlayer,
}

impl Render for Player {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_playing = self.video.playback(cx).is_playing == Some(true);
        div()
            .size_full()
            .debug_selector(move || if is_playing { "playing" } else { "still" }.into())
    }
}

#[gpui::test]
fn a_video_player_of_the_host_follows_the_scene(cx: &mut TestAppContext) {
    let player = Rc::new(RefCell::new(None));
    let made = player.clone();
    let host = Host {
        provides_video: true,
        host_view: Some(Box::new(move |wanted, _, cx| {
            let HostView::Video(video) = wanted else {
                return None;
            };
            *made.borrow_mut() = Some(video.clone());
            Some(AnyView::from(cx.new(|_| Player { video })))
        })),
        ..Host::default()
    };
    let clip = json!({
        "type": "media", "identifier": "clip", "media_type": "video",
        "media_fit": "center_inside", "url": "https://example.com/video.mp4",
        "video": { "autoplay": false },
    });
    let paused = json!({
        "scope": ["$video", "current"], "key": "playing", "value": { "equals": false },
    });
    let state = merged(
        label("Paused"),
        json!({ "visibility": { "default": false, "invert_when_state_matches": paused } }),
    );
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(200), clip),
            sized(
                json!("100%"),
                json!(30),
                button("play", json!({ "button_click": ["video_play"] })),
            ),
            sized(json!("100%"), json!(30), state),
        ],
    );
    let view = json!({ "type": "video_controller", "identifier": "videos", "view": view });
    let mut scene = Scene::with(cx, full(view), host, |_| {});
    assert!(scene.has("still"));
    scene.click("play");
    assert!(scene.has("playing"));
    let player = player.borrow_mut().take().unwrap();
    assert_eq!(player.url, "https://example.com/video.mp4");
    scene
        .cx
        .update(|window, cx| player.set_playing(false, window, cx));
    scene.cx.run_until_parked();
    assert!(scene.has("Paused"));
}
