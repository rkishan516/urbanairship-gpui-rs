//! What the scene asks of the host, and what the host hears from it.

use std::cell::RefCell;
use std::rc::Rc;

use airship_layout::legacy::DisplayContent;
use airship_layout::model::{
    AirshipLayout, HorizontalPosition, MediaFit, Position, VerticalPosition, View,
};
use airship_layout::report::Resolution;
use airship_layout::scene::AsyncViewError;
use airship_scene_view::{
    HostArea, HostAreaFollower, HostPlace, HostView, NotDisplayable, Obstacle, SceneViewEvent,
    VideoPlayer, can_display,
};
use gpui::{
    AnyView, Bounds, Context, Hsla, IntoElement, Pixels, Render, TestAppContext, Window, div,
    point, prelude::*, px, rgb, size,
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
    assert_eq!(
        names,
        [
            "displayed",
            "in_app_display",
            "in_app_button_tap",
            r#"{"add_tags_action":String("later")}"#,
            "in_app_resolution",
            "dismissed true"
        ]
    );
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
    scene.wait(1.);
    assert!(scene.is_dismissed());
    assert_eq!(scene.reports().len(), 1);
}

/// The window of the scene closes, or the app quits.
#[gpui::test]
fn the_host_can_end_a_scene_at_once(cx: &mut TestAppContext) {
    for (was_leaving, display_time) in [(false, "2.050"), (true, "2.150")] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, full(label("Hello")));
        scene.wait(2.05);
        let view = scene.view.clone();
        if was_leaving {
            view.update_in(scene.cx, |view, window, cx| {
                view.dismiss(Resolution::UserDismissed, window, cx);
            });
            scene.wait(0.1);
        }
        scene.take_events();
        let events = view.update(scene.cx, |view, cx| view.end(cx));
        let [
            SceneViewEvent::Report { report, .. },
            SceneViewEvent::Dismissed { cancel: false },
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        let resolution = &report.body()["resolution"];
        assert_eq!(resolution["display_time"], display_time);
        assert_eq!(resolution["type"], "user_dismissed");
        assert!(view.update(scene.cx, |view, cx| view.end(cx)).is_empty());
        scene.wait(1.);
        assert!(scene.take_events().is_empty(), "nothing is told twice");
        assert!(!scene.has("panel"));
    }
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

/// As on the web, where what follows stays where it is.
#[gpui::test]
fn media_of_an_unknown_type_leaves_its_place_empty(cx: &mut TestAppContext) {
    let media = json!({
        "type": "media", "media_type": "hologram", "media_fit": "center_inside",
        "url": "https://example.com/a.png",
    });
    let rows = [(20, label("Before")), (100, media), (20, label("After"))];
    let rows = rows.map(|(height, view)| sized(json!("100%"), json!(height), view));
    let layout = full(list("vertical", rows.to_vec()));
    assert_eq!(can_display(&layout, &Host::default()), Ok(()));
    let mut scene = Scene::open(cx, layout);
    scene.wait(0.5);
    assert_eq!(scene.at("After").top() - scene.at("Before").top(), px(120.));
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

/// As on the web, except that the web takes the whole message away without a report at the moment
/// when the view would show.
#[gpui::test]
fn a_view_that_cannot_be_read_does_no_harm_while_it_is_hidden(cx: &mut TestAppContext) {
    let shown = json!({ "key": "shown", "value": { "equals": "yes" } });
    let mut wordless = label("Wordless");
    wordless["text"] = Value::Null;
    wordless["visibility"] = json!({ "default": false, "invert_when_state_matches": shown });
    let show = json!({
        "type": "label_button", "identifier": "show", "label": label("Show"),
        "event_handlers": [{
            "type": "tap", "state_actions": [{ "type": "set", "key": "shown", "value": "yes" }],
        }],
    });
    let rows = [(20, wordless), (40, show), (20, label("After"))];
    let rows = rows.map(|(height, view)| sized(json!("100%"), json!(height), view));
    let view = list("vertical", rows.to_vec());
    let layout = full(json!({ "type": "state_controller", "view": view }));
    assert_eq!(can_display(&layout, &Host::default()), Ok(()));
    let mut scene = Scene::open(cx, layout);
    scene.wait(0.5);
    let before = scene.at("After").top();
    scene.click("show");
    scene.wait(0.5);
    assert_eq!(scene.at("After").top() - before, px(20.));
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

#[test]
fn the_reason_against_a_page_leaves_out_what_follows_its_path() {
    let obstacle = Obstacle::WebPage {
        url: "https://example.com/message?user=user-1#top".into(),
    };
    assert_eq!(
        obstacle.to_string(),
        "there is no web view to show https://example.com/message"
    );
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
    assert_eq!(
        can_display(&message(), &Host::default()),
        Err(reason.clone())
    );
    let host = Host {
        provides_web_view: true,
        denied_page: Some("https://example.com/message"),
        ..Host::default()
    };
    assert_eq!(can_display(&message(), &host), Err(reason));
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
        scene.wait(0.5);
        assert!(scene.is_dismissed());
        let reports = scene.reports();
        let resolution = &reports.last().unwrap()[1]["resolution"];
        assert_eq!(resolution["type"], "button_click");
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
    assert!(scene.has("playing"));
    let player = player.borrow_mut().take().unwrap();
    assert_eq!(player.url, "https://example.com/video.mp4");
    scene
        .cx
        .update(|window, cx| player.set_playing(false, window, cx));
    scene.cx.run_until_parked();
    assert!(scene.has("still") && scene.has("Paused"));
    scene.click("play");
    assert!(scene.has("playing") && !scene.has("Paused"));
}

#[gpui::test]
fn a_video_player_of_the_host_knows_its_fit_and_whether_its_story_is_paused(
    cx: &mut TestAppContext,
) {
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
        "type": "media", "media_type": "video", "url": "https://example.com/video.mp4",
        "media_fit": "fit_crop", "position": { "horizontal": "start", "vertical": "top" },
    });
    let page = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(200), clip),
            sized(
                json!("100%"),
                json!(30),
                button("halt", json!({ "button_click": ["pager_pause"] })),
            ),
            sized(
                json!("100%"),
                json!(30),
                button("resume", json!({ "button_click": ["pager_resume"] })),
            ),
        ],
    );
    let story = json!({
        "type": "pager_controller", "identifier": "story",
        "view": { "type": "pager", "items": [{ "identifier": "one", "view": page }] },
    });
    let mut scene = Scene::with(cx, full(story), host, |_| {});
    let player = player.borrow_mut().take().unwrap();

    assert_eq!(player.fit, MediaFit::FitCrop);
    assert_eq!(
        player.position,
        Some(Position {
            horizontal: HorizontalPosition::Start,
            vertical: VerticalPosition::Top,
        })
    );
    assert!(!scene.cx.update(|_, cx| player.is_held(cx)));
    scene.click("halt");
    assert!(scene.cx.update(|_, cx| player.is_held(cx)));
    scene.click("resume");
    assert!(!scene.cx.update(|_, cx| player.is_held(cx)));
}

/// What the host heard about the place of its view, in order.
type Told = Rc<RefCell<Vec<Option<HostArea>>>>;

/// A view of the host that lies over the window, as a native web view does.
struct Overlay {
    area: HostAreaFollower,
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .debug_selector(|| "overlay".into())
            .child(self.area.marker())
    }
}

fn overlay() -> Value {
    json!({ "type": "custom_view", "name": "overlay", "properties": {} })
}

fn overlays(told: &Told) -> Host {
    let told = told.clone();
    Host {
        custom_view: Some("overlay"),
        host_view: Some(Box::new(move |_, _, cx| {
            let told = told.clone();
            let area = HostAreaFollower::new(move |area, _, _| told.borrow_mut().push(area));
            Some(AnyView::from(cx.new(|_| Overlay { area })))
        })),
        ..Host::default()
    }
}

fn last(told: &Told) -> Option<HostArea> {
    let told = told.borrow();
    *told.last().expect("the host heard nothing")
}

/// Pages that the buttons "next" and "back" turn. `view` is on the first one.
fn on_the_first_of_two_pages(view: Value) -> Value {
    let pages = vec![
        json!({ "identifier": "one", "view": view }),
        page("two", json!({})),
    ];
    let buttons = vec![
        button("next", json!({ "button_click": ["pager_next"] })),
        button("back", json!({ "button_click": ["pager_previous"] })),
    ];
    tour(json!({}), pages, buttons)
}

#[gpui::test]
fn a_host_view_hears_where_it_is(cx: &mut TestAppContext) {
    let told = Told::default();
    let mut scene = Scene::with(cx, tall(overlay()), overlays(&told), |_| {});
    let place = scene.at("overlay");
    let area = HostArea {
        bounds: place,
        visible: place,
    };
    assert_eq!(*told.borrow(), [Some(area)]);
    scene.wait(1.);
    assert_eq!(told.borrow().len(), 1, "it heard the same again");

    scene.resize_window(500., 300.);
    let place = scene.at("overlay");
    assert_eq!(place.size.width, px(500.));
    assert_eq!(last(&told).unwrap().bounds, place);
}

#[gpui::test]
fn a_host_view_hears_what_is_cut_off(cx: &mut TestAppContext) {
    let told = Told::default();
    let long = list(
        "vertical",
        vec![sized(json!("100%"), json!(3000), overlay())],
    );
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": long });
    let mut scene = Scene::with(cx, full(scroll), overlays(&told), |_| {});
    let panel = scene.at("panel");
    let area = last(&told).unwrap();
    assert_eq!(area.bounds, scene.at("overlay"));
    assert_eq!(area.bounds.size.height, px(3000.));
    assert_eq!(area.visible, area.bounds.intersect(&panel));

    scene.wheel(panel.center(), point(px(0.), px(-300.)));
    let scrolled = last(&told).unwrap();
    assert_eq!(scrolled.bounds.top(), area.bounds.top() - px(300.));
    assert_eq!(scrolled.visible, scrolled.bounds.intersect(&panel));
}

#[gpui::test]
fn a_host_view_hears_that_its_page_was_left(cx: &mut TestAppContext) {
    let told = Told::default();
    let view = on_the_first_of_two_pages(overlay());
    let mut scene = Scene::with(cx, full(view), overlays(&told), |_| {});
    assert!(last(&told).is_some());
    scene.click("next");
    scene.wait(1.);
    assert!(scene.has("two text") && !scene.has("overlay"));
    assert_eq!(last(&told), None);

    scene.click("back");
    scene.wait(1.);
    let place = scene.at("overlay");
    assert_eq!(last(&told).unwrap().bounds, place);
}

/// Draws the markers of two followers, one below the other.
struct Pair {
    upper: HostAreaFollower,
    lower: HostAreaFollower,
}

impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let place = |name: &'static str, follower: &HostAreaFollower| {
            div()
                .relative()
                .h(px(50.))
                .debug_selector(move || name.into())
                .child(follower.marker())
        };
        div()
            .size_full()
            .child(place("upper", &self.upper))
            .child(place("lower", &self.lower))
    }
}

#[gpui::test]
fn two_followers_in_one_view_hear_where_their_own_places_are(cx: &mut TestAppContext) {
    let (upper, lower) = (Told::default(), Told::default());
    let follower = |told: &Told| {
        let told = told.clone();
        HostAreaFollower::new(move |area, _, _| told.borrow_mut().push(area))
    };
    let pair = Pair {
        upper: follower(&upper),
        lower: follower(&lower),
    };
    let pair = cx.new(|_| pair);
    let host = Host {
        custom_view: Some("overlay"),
        host_view: Some(Box::new(move |_, _, _| Some(AnyView::from(pair.clone())))),
        ..Host::default()
    };
    let mut scene = Scene::with(cx, full(on_the_first_of_two_pages(overlay())), host, |_| {});
    for _ in 0..2 {
        assert_eq!(last(&upper).unwrap().bounds, scene.at("upper"));
        assert_eq!(last(&lower).unwrap().bounds, scene.at("lower"));

        scene.click("next");
        scene.wait(1.);
        assert_eq!((last(&upper), last(&lower)), (None, None));

        scene.click("back");
        scene.wait(1.);
    }
}

#[gpui::test]
fn a_host_view_hears_that_its_scene_closed(cx: &mut TestAppContext) {
    let told = Told::default();
    let close = button("close", json!({ "button_click": ["dismiss"] }));
    let view = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(200), overlay()),
            sized(json!("100%"), json!(30), close),
        ],
    );
    let mut scene = Scene::with(cx, full(view), overlays(&told), |_| {});
    assert!(last(&told).is_some());
    scene.click("close");
    scene.wait(1.);
    assert!(scene.is_dismissed());
    assert_eq!(last(&told), None);
}

/// Draws one view of the host at the places that a test names, below each other.
struct Shelf {
    overlay: AnyView,
    places: Vec<(&'static str, f32)>,
}

impl Render for Shelf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let places = self.places.iter().map(|(name, height)| {
            div()
                .id(*name)
                .w(px(100.))
                .h(px(*height))
                .child(self.overlay.clone())
        });
        div().size_full().children(places)
    }
}

#[gpui::test]
fn a_host_view_at_two_places_hears_of_one(cx: &mut TestAppContext) {
    let told = Told::default();
    let heard = told.clone();
    let (shelf, cx) = cx.add_window_view(|_, cx| {
        let area = HostAreaFollower::new(move |area, _, _| heard.borrow_mut().push(area));
        Shelf {
            overlay: cx.new(|_| Overlay { area }).into(),
            places: vec![("upper", 50.), ("lower", 80.)],
        }
    });
    cx.run_until_parked();
    let area = |top: f32, height: f32| {
        let bounds: Bounds<Pixels> =
            Bounds::new(point(px(0.), px(top)), size(px(100.), px(height)));
        Some(HostArea {
            bounds,
            visible: bounds,
        })
    };
    assert_eq!(*told.borrow(), [area(0., 50.)]);

    let mut show = |places: Vec<(&'static str, f32)>| {
        shelf.update(cx, |shelf, cx| {
            shelf.places = places;
            cx.notify();
        });
        cx.run_until_parked();
        // A test window is drawn at the end of an update, and what its frame dropped is
        // released in the next one.
        cx.update(|_, _| {});
        last(&told)
    };
    assert_eq!(show(vec![("lower", 80.)]), area(0., 80.));
    assert_eq!(show(vec![]), None);
    assert_eq!(show(vec![("upper", 50.)]), area(0., 50.));
}

/// A host with a web view, and the place that the scene gave to it.
fn pages(place: &Rc<RefCell<Option<HostPlace>>>) -> Host {
    let given = place.clone();
    Host {
        provides_web_view: true,
        host_view: Some(Box::new(move |wanted, _, cx| {
            let HostView::Web { place, .. } = wanted else {
                return None;
            };
            *given.borrow_mut() = Some(place);
            Some(AnyView::from(cx.new(|_| Map)))
        })),
        ..Host::default()
    }
}

fn web_page() -> Value {
    json!({ "type": "web_view", "url": "https://example.com/page" })
}

/// Views over each other, each with its width and height at the upper left.
fn stack(views: Vec<(Value, Value, Value)>) -> AirshipLayout {
    let items = views.into_iter().map(|(width, height, view)| {
        let position = json!({ "horizontal": "start", "vertical": "top" });
        merged(sized(width, height, view), json!({ "position": position }))
    });
    full(json!({ "type": "container", "items": items.collect::<Vec<_>>() }))
}

fn whole(view: Value) -> (Value, Value, Value) {
    (json!("100%"), json!("100%"), view)
}

fn covers(place: &Rc<RefCell<Option<HostPlace>>>) -> Vec<Bounds<Pixels>> {
    let place = place.borrow();
    let covers = place.as_ref().expect("no host view was made").covers();
    covers.iter().map(|cover| cover.visible).collect()
}

#[gpui::test]
fn a_host_view_hears_what_the_scene_paints_over_it(cx: &mut TestAppContext) {
    let place = Rc::default();
    let rounded =
        json!({ "border": { "radius": 12, "stroke_width": 2, "stroke_color": hex("#FF0000") } });
    let clear = json!({ "type": "container", "items": [
        merged(sized(json!(90), json!(60), label("Text")),
            json!({ "position": { "horizontal": "end", "vertical": "bottom" } })),
    ] });
    let layout = stack(vec![
        whole(label("Under")),
        whole(web_page()),
        (json!(48), json!(48), button("close", rounded)),
        whole(clear),
    ]);
    let mut scene = Scene::with(cx, layout, pages(&place), |_| {});
    let button = scene.at("close");
    assert_eq!(covers(&place)[0], button);
    assert!(covers(&place).contains(&scene.at("Text")));
    let page = scene.at("web_view");
    assert!(
        !covers(&place).contains(&page),
        "a clear container hides it"
    );

    let cover = place.borrow().as_ref().unwrap().covers()[0];
    assert_eq!((cover.bounds, cover.corners.top_left), (button, px(12.)));
}

#[gpui::test]
fn only_an_opaque_background_covers_a_host_view(cx: &mut TestAppContext) {
    let place = Rc::default();
    let mut shade = empty("#000000");
    shade["background_color"]["default"]["alpha"] = json!(0.5);
    let layout = stack(vec![
        whole(web_page()),
        whole(shade),
        (json!(50), json!(40), empty("#000000")),
        (
            json!(30),
            json!(20),
            json!({ "type": "container", "items": [], "backgrounds": [
            { "type": "color", "color": hex("#000000") },
        ] }),
        ),
    ]);
    let scene = Scene::with(cx, layout, pages(&place), |_| {});
    let corner = place
        .borrow()
        .as_ref()
        .unwrap()
        .shape()
        .unwrap()
        .bounds
        .origin;
    let patch = |width, height| Bounds::new(corner, size(px(width), px(height)));
    assert_eq!(covers(&place), [patch(50., 40.), patch(30., 20.)]);
    drop(scene);
}

#[gpui::test]
fn a_host_view_hears_which_colours_let_it_through(cx: &mut TestAppContext) {
    let place = Rc::default();
    let faint = |color: &str, alpha: f64| {
        let mut color = hex(color);
        color["default"]["alpha"] = json!(alpha);
        color
    };
    let mut lower = empty("#000000");
    lower["background_color"] = faint("#000000", 0.5);
    let mut clear = lower.clone();
    clear["background_color"] = faint("#000000", 0.);
    let upper = json!({ "type": "container", "items": [], "backgrounds": [
        { "type": "color", "color": faint("#FF0000", 0.25) },
    ] });
    let layout = stack(vec![
        whole(lower.clone()),
        whole(web_page()),
        (json!(50), json!(40), lower),
        (json!(40), json!(30), clear),
        (json!(30), json!(20), upper),
    ]);
    let scene = Scene::with(cx, layout, pages(&place), |_| {});
    let place = place.borrow();
    let place = place.as_ref().unwrap();
    assert_eq!(place.covers(), []);
    let shades = place.shades();
    let sizes: Vec<_> = shades.iter().map(|it| it.patch.visible.size).collect();
    assert_eq!(
        sizes,
        [(50., 40.), (40., 30.), (30., 20.), (30., 20.)]
            .map(|(width, height)| size(px(width), px(height)))
    );
    assert_eq!(shades[0].color, gpui::black().opacity(0.5));
    // It takes the mouse, though nobody sees it.
    assert_eq!(shades[1].color.a, 0.);
    assert_eq!(shades[2].color.a, 0., "the container under its layer");
    let upper = shades[3].color;
    assert!((upper.a - 0.25).abs() < 0.01 && upper.s > 0.99, "{upper:?}");
    drop(scene);
}

/// As in the Web SDK, where every view lies on the page like a sheet of glass.
#[gpui::test]
fn a_view_without_a_background_takes_the_mouse_from_a_host_view(cx: &mut TestAppContext) {
    let page =
        |view: Value| json!({ "type": "pager", "items": [{ "identifier": "a", "view": view }] });
    let blank = || json!({ "type": "empty_view" });
    let column = json!({ "type": "linear_layout", "direction": "vertical", "items": [] });
    let views = [
        blank(),
        json!({ "type": "container", "items": [] }),
        column.clone(),
        json!({ "type": "scroll_layout", "direction": "vertical", "view": column }),
        json!({ "type": "pager_controller", "identifier": "tour", "view": page(blank()) }),
        json!({ "type": "form_controller", "identifier": "form", "submit": "submit_event",
            "view": blank() }),
        json!({ "type": "state_controller", "view": blank() }),
    ];
    for view in views {
        let place = Rc::default();
        let kind = view["type"].to_string();
        let inset = json!({ "margin": { "top": 10, "start": 20 } });
        let mut layout = json!({ "type": "container", "items": [
            sized(json!("100%"), json!("100%"), web_page()),
            merged(sized(json!(50), json!(40), view), inset),
        ] });
        for item in layout["items"].as_array_mut().unwrap() {
            item["position"] = json!({ "horizontal": "start", "vertical": "top" });
        }
        let scene = Scene::with(cx, full(layout), pages(&place), |_| {});
        let place = place.borrow();
        let place = place.as_ref().unwrap();
        assert_eq!(place.covers(), [], "{kind}");
        let corner = place.shape().unwrap().bounds.origin + point(px(20.), px(10.));
        let shades = place.shades();
        let own = Bounds::new(corner, size(px(50.), px(40.)));
        assert!(shades.iter().any(|it| it.patch.visible == own), "{kind}");
        assert!(
            shades
                .iter()
                .all(|it| own.contains(&it.patch.visible.center())),
            "{kind}"
        );
        assert!(shades.iter().all(|it| it.color.a == 0.), "{kind}");
        drop(scene);
    }
}

#[gpui::test]
fn what_moves_over_a_host_view_covers_it_where_it_is(cx: &mut TestAppContext) {
    let place = Rc::default();
    let pages_of = |name: &str| json!({ "identifier": name, "view": label(name) });
    let pager = json!({ "type": "pager", "items": [pages_of("one"), pages_of("two")] });
    let next = button("next", json!({ "button_click": ["pager_next"] }));
    let tour = json!({ "type": "pager_controller", "identifier": "tour", "view": {
        "type": "container", "items": [
            merged(sized(json!("100%"), json!("100%"), pager),
                json!({ "position": { "horizontal": "start", "vertical": "top" } })),
            merged(sized(json!(60), json!(30), next),
                json!({ "position": { "horizontal": "center", "vertical": "bottom" } })),
        ],
    } });
    let layout = stack(vec![whole(web_page()), whole(tour)]);
    let mut scene = Scene::with(cx, layout, pages(&place), |_| {});
    let page = scene.at("web_view");
    assert!(covers(&place).contains(&scene.at("one")));
    let at_rest = covers(&place).len();
    scene.click("next");
    scene.wait(0.1);
    let (one, two) = (scene.at("one"), scene.at("two"));
    assert!(
        one.left() < page.left() && two.left() > page.left(),
        "it does not move"
    );
    let seen = covers(&place);
    assert!(
        seen.contains(&one.intersect(&page)),
        "{seen:?} without {one:?}"
    );
    assert!(
        seen.contains(&two.intersect(&page)),
        "{seen:?} without {two:?}"
    );
    scene.wait(1.);
    assert!(covers(&place).contains(&scene.at("two")));
    assert_eq!(
        covers(&place).len(),
        at_rest,
        "the page that left still covers"
    );
}

#[gpui::test]
fn a_host_view_hears_how_round_its_place_is(cx: &mut TestAppContext) {
    let place = Rc::default();
    let border =
        json!({ "border": { "radius": 20, "stroke_width": 4, "stroke_color": hex("#FF0000") } });
    let layout = stack(vec![(json!(200), json!(100), merged(web_page(), border))]);
    let mut scene = Scene::with(cx, layout, pages(&place), |_| {});
    let shape = place.borrow().as_ref().unwrap().shape().unwrap();
    assert_eq!(shape.bounds, scene.at("map"));
    assert_eq!(shape.corners.top_left, px(16.));
    assert_eq!(shape.corners.bottom_right, px(16.));
}
