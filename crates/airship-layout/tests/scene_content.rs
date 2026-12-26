//! Videos, content that loads later, grids and overrides of appearance.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::environment::Environment;
use airship_layout::model::{AsyncViewAuth, AsyncViewRequest, NodeId, Rgba, View, ViewKind};
use airship_layout::scene::{
    AsyncViewError, AsyncViewPhase, SceneEffect, SceneEvent, Swipe, VideoPlayback,
};
use serde_json::{Value, json};
use support::stage::{Stage, button, column, find, key_equals, label, setter, with_state};

fn video(identifier: &str) -> Value {
    json!({
        "type": "media", "identifier": identifier, "media_type": "video",
        "url": "https://example.com/clip.mp4", "media_fit": "center_inside",
    })
}

fn videos(extra: Value, views: Vec<Value>) -> Value {
    let mut controller = json!({
        "type": "video_controller", "identifier": "videos", "view": column(views),
    });
    controller
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    controller
}

fn playback(stage: &Stage, name: &str) -> VideoPlayback {
    stage.scene.video(stage.id(name))
}

#[test]
fn buttons_steer_the_videos_that_the_controller_names() {
    let mut stage = Stage::new(videos(
        json!({ "video_scope": ["first"] }),
        vec![
            video("first"),
            video("second"),
            button(
                "stop",
                json!({ "button_click": ["video_pause", "video_unmute"] }),
            ),
        ],
    ));
    stage.tap("stop");
    assert_eq!(
        playback(&stage, "first"),
        VideoPlayback {
            is_playing: Some(false),
            is_muted: Some(false)
        }
    );
    assert_eq!(playback(&stage, "second"), VideoPlayback::default());
    assert_eq!(
        stage.state("first")["$video"]["current"],
        json!({ "playing": false, "muted": false })
    );
}

#[test]
fn videos_of_a_controller_play_without_sound_until_something_else_is_asked() {
    let stage = Stage::new(videos(
        json!({ "video_scope": ["inside"] }),
        vec![video("inside"), video("outside")],
    ));
    assert_eq!(
        playback(&stage, "inside"),
        VideoPlayback {
            is_playing: Some(true),
            is_muted: Some(true)
        }
    );
    assert_eq!(playback(&stage, "outside"), VideoPlayback::default());
}

#[test]
fn controllers_of_one_group_share_a_switch() {
    let group = || json!({ "play_group": { "identifier": "all" } });
    let mut stage = Stage::new(column(vec![
        videos(
            group(),
            vec![
                video("first"),
                button("play", json!({ "button_click": ["video_toggle_play"] })),
                button("sound", json!({ "button_click": ["video_toggle_mute"] })),
            ],
        ),
        videos(group(), vec![video("second")]),
    ]));
    stage.tap("play");
    assert_eq!(playback(&stage, "second").is_playing, Some(false));
    stage.tap("sound");
    assert_eq!(playback(&stage, "first").is_muted, Some(false));
    assert_eq!(playback(&stage, "second").is_muted, Some(true));
}

#[test]
fn what_the_user_does_in_the_player_counts() {
    let hint = json!({ "visibility": { "default": false, "invert_when_state_matches": {
        "scope": ["$video", "current"], "key": "playing", "value": { "equals": false },
    } } });
    let mut stage = Stage::new(videos(
        json!({}),
        vec![video("clip"), label("paused", hint)],
    ));
    assert!(!stage.is_visible("paused"));
    let media = stage.id("clip");
    stage.send(SceneEvent::VideoPlayingChanged {
        media,
        is_playing: false,
    });
    assert!(stage.is_visible("paused"));
}

fn async_view(extra: Value) -> Value {
    let mut view = json!({
        "type": "async_view_controller",
        "identifier": "offer",
        "request": { "type": "content", "url": "https://example.com/offer.json" },
        "placeholder": label("wait", json!({})),
    });
    view.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    view
}

fn requests(stage: &mut Stage) -> usize {
    let effects = stage.take();
    effects
        .iter()
        .filter(|it| matches!(it, SceneEffect::LoadAsyncView { .. }))
        .count()
}

#[test]
fn content_replaces_the_placeholder_when_it_arrives() {
    let mut stage = Stage::waiting(with_state(async_view(json!({}))));
    let controller = stage.id("offer");
    assert_eq!(
        stage.scene.async_view(controller),
        Some(AsyncViewPhase::Idle)
    );
    stage.send(SceneEvent::Displayed);
    assert!(stage.effects.contains(&SceneEffect::LoadAsyncView {
        controller,
        url: "https://example.com/offer.json".into(),
        auth: None,
    }));
    assert_eq!(
        stage.state("offer")["$asyncView"]["current"],
        json!({ "status": "loading", "identifier": "offer" })
    );
    let shown = stage.scene.async_content(controller).unwrap();
    assert!(matches!(&shown.kind, ViewKind::Label(it) if it.text == "wait"));

    stage.send(SceneEvent::AsyncViewLoaded {
        controller,
        content: json!({
            "type": "async_response",
            "references": { "colors": {
                "brand": { "default": { "hex": "#112233", "alpha": 1 } },
            } },
            "view": setter("buy", "bought", json!(true)),
        }),
    });
    assert_eq!(
        stage.scene.async_view(controller),
        Some(AsyncViewPhase::Loaded)
    );
    let content = stage.scene.async_content(controller).unwrap().clone();
    assert!(stage.scene.is_shown(content.id));
    assert_eq!(
        stage.scene.named_color("brand"),
        Some(Rgba::opaque(0x11, 0x22, 0x33))
    );
    stage.send(SceneEvent::Tapped(content.id));
    assert_eq!(
        stage.state("offer")["bought"],
        json!(true),
        "new views join the state"
    );
}

#[test]
fn a_request_is_read_as_far_as_the_web_reads_it() {
    let asks_for = |request: Value| {
        let view: View = serde_json::from_value(async_view(json!({ "request": request }))).unwrap();
        let ViewKind::AsyncViewController(view) = view.kind else {
            panic!("refused: {:?}", view.kind);
        };
        let AsyncViewRequest::Content { url, auth } = view.request;
        (url, auth)
    };
    let url = "https://example.com/offer.json";
    let whole = (url.to_owned(), None);
    assert_eq!(asks_for(json!({ "url": url })), whole);
    for kind in [json!(null), json!("odd"), json!(5)] {
        assert_eq!(asks_for(json!({ "type": kind, "url": url })), whole);
    }
    for none in [json!(null), json!(""), json!(false), json!(0)] {
        let request = json!({ "type": "content", "url": url, "auth": none });
        assert_eq!(asks_for(request), whole);
    }
    assert_eq!(
        asks_for(json!({ "url": url, "auth": "channel" })),
        (url.to_owned(), Some(AsyncViewAuth::Channel))
    );

    let nothing = (String::new(), None);
    for auth in [json!("odd"), json!(5), json!({}), json!(true)] {
        let request = json!({ "type": "content", "url": url, "auth": auth });
        assert_eq!(asks_for(request), nothing, "web cannot sign it either");
    }
    for request in [
        json!({}),
        json!({ "url": 5 }),
        json!([]),
        json!("odd"),
        json!(true),
    ] {
        assert_eq!(asks_for(request), nothing);
    }
}

#[test]
fn a_view_knows_all_that_it_is_in() {
    let mut stage = Stage::new(column(vec![async_view(json!({}))]));
    let controller = stage.id("offer");
    let list = column(vec![label("new", json!({}))]);
    stage.send(SceneEvent::AsyncViewLoaded {
        controller,
        content: json!({ "type": "async_response", "view": list }),
    });
    let content = stage.scene.async_content(controller).unwrap();
    let new = find(content, "new").unwrap();
    let around: Vec<_> = stage.scene.with_parents(new).map(|it| it.id).collect();
    let top = stage.scene.layout().view.id;
    assert_eq!(around, [new, content.id, controller, top]);
}

#[test]
fn pages_that_arrive_later_start_from_the_first() {
    let pages = |identifiers: &[&str]| {
        let items: Vec<_> = identifiers
            .iter()
            .map(|it| json!({ "identifier": it, "view": label(it, json!({})) }))
            .collect();
        json!({ "type": "pager", "items": items })
    };
    let offer = async_view(json!({ "placeholder": pages(&["a", "b", "c"]) }));
    let mut stage = Stage::new(json!({
        "type": "pager_controller", "identifier": "tour", "view": column(vec![offer]),
    }));
    let pager = stage.id("pager");
    let swipe = Swipe::Left;
    stage.send(SceneEvent::PagerSwiped { pager, swipe });
    stage.send(SceneEvent::PagerSwiped { pager, swipe });
    stage.wait(2.0);
    stage.take();

    let controller = stage.id("offer");
    stage.send(SceneEvent::AsyncViewLoaded {
        controller,
        content: json!({ "type": "async_response", "view": pages(&["d", "e"]) }),
    });
    let reports = stage.take_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0][0], "in_app_page_view");
    let viewed = &reports[0][1];
    assert_eq!(viewed["page_identifier"], "d");
    assert_eq!(viewed["page_index"], 0);
    assert_eq!(viewed["page_count"], 2);
    assert_eq!(viewed["completed"], false);
    assert_eq!(viewed["page_history"][2]["display_time"], "2.000");

    let pager = stage.scene.async_content(controller).unwrap().id;
    let swipe = Swipe::Right;
    stage.send(SceneEvent::PagerSwiped { pager, swipe });
    assert_eq!(stage.take_reports(), Vec::<Value>::new());
    let swipe = Swipe::Left;
    stage.send(SceneEvent::PagerSwiped { pager, swipe });
    assert_eq!(stage.scene.pager(pager).unwrap().page, 1);
}

#[test]
fn a_server_in_trouble_is_asked_again_with_growing_pauses() {
    let retry = json!({ "retry": {
        "max_retries": 2, "initial_backoff_seconds": 1, "max_backoff_seconds": 10,
    } });
    let mut stage = Stage::new(async_view(retry));
    let controller = stage.id("offer");
    let down = AsyncViewError::Server { status: 503 };
    let failed = SceneEvent::AsyncViewFailed {
        controller,
        error: down,
    };
    stage.send(failed.clone());
    stage.wait(0.9);
    assert_eq!(requests(&mut stage), 0);
    stage.wait(0.1);
    assert_eq!(requests(&mut stage), 1);
    stage.send(failed.clone());
    stage.wait(1.9);
    assert_eq!(requests(&mut stage), 0);
    stage.wait(0.1);
    assert_eq!(requests(&mut stage), 1);
    stage.send(failed);
    assert_eq!(
        stage.scene.async_view(controller),
        Some(AsyncViewPhase::Failed(down))
    );
    stage.wait(60.0);
    assert_eq!(requests(&mut stage), 0);
}

#[test]
fn a_failed_view_can_offer_to_try_again() {
    let mut placeholder = button("again", json!({ "button_click": ["async_view_retry"] }));
    placeholder["visibility"] = json!({ "default": false, "invert_when_state_matches": {
        "scope": ["$asyncView", "current"], "key": "status", "value": { "equals": "error" },
    } });
    let mut stage = Stage::new(async_view(json!({ "placeholder": placeholder })));
    let controller = stage.id("offer");
    assert!(!stage.is_visible("again"));
    stage.send(SceneEvent::AsyncViewFailed {
        controller,
        error: AsyncViewError::Server { status: 404 },
    });
    assert_eq!(
        stage.state("offer")["$asyncView"]["current"],
        json!({
            "status": "error",
            "error": { "type": "server_error", "http_status_code": 404 },
            "identifier": "offer",
        })
    );
    assert!(stage.is_visible("again"));
    stage.take();
    stage.tap("again");
    assert_eq!(requests(&mut stage), 1);
    assert_eq!(
        stage.scene.async_view(controller),
        Some(AsyncViewPhase::Loading)
    );
}

#[test]
fn a_view_without_an_address_fails_without_asking_the_host() {
    let mut stage = Stage::new(async_view(json!({
        "request": { "type": "content", "url": "" },
        "placeholder": button("again", json!({ "button_click": ["async_view_retry"] })),
    })));
    assert_eq!(requests(&mut stage), 0);
    assert_eq!(
        stage.scene.async_view(stage.id("offer")),
        Some(AsyncViewPhase::Failed(AsyncViewError::Client))
    );
    stage.tap("again");
    assert_eq!(requests(&mut stage), 0);
}

#[test]
fn content_that_is_no_view_counts_as_a_failure() {
    for content in [
        json!(null),
        json!([]),
        json!({ "type": "hologram" }),
        json!({ "type": "async_response" }),
    ] {
        let mut stage = Stage::new(async_view(json!({})));
        let controller = stage.id("offer");
        stage.send(SceneEvent::AsyncViewLoaded {
            controller,
            content: content.clone(),
        });
        assert_eq!(
            stage.scene.async_view(controller),
            Some(AsyncViewPhase::Failed(AsyncViewError::Client)),
            "{content}"
        );
    }
}

/// "late" shows once "go" is tapped.
#[test]
fn an_unreadable_view_in_loaded_content_stops_the_scene_when_it_shows() {
    let broken = || json!({ "type": "label", "text": "late" });
    let when = key_equals("late", json!(true));
    let hidden = |mut view: Value| {
        view["visibility"] = json!({ "default": false, "invert_when_state_matches": when });
        view
    };
    let with = |view: Value| column(vec![label("in", json!({})), view]);
    let answer = |view: Value| json!({ "type": "async_response", "view": view });
    for (content, stops_at_once, stops_later) in [
        (label("late", json!({})), false, false),
        (with(hidden(label("late", json!({})))), false, false),
        (broken(), true, true),
        (answer(broken()), true, true),
        (with(broken()), true, true),
        (with(hidden(broken())), false, true),
        // Nobody knows this one, so its place stays empty.
        (with(json!({ "type": "hologram" })), false, false),
    ] {
        let mut stage = Stage::new(with_state(column(vec![
            setter("go", "late", json!(true)),
            async_view(json!({})),
        ])));
        let controller = stage.id("offer");
        assert!(!stage.scene.is_broken());
        stage.send(SceneEvent::AsyncViewLoaded {
            controller,
            content: content.clone(),
        });
        assert_eq!(stage.scene.is_broken(), stops_at_once, "{content}");
        stage.tap("go");
        assert_eq!(stage.scene.is_broken(), stops_later, "{content}, later");
    }
}

fn grid() -> Value {
    json!({
        "type": "grid_layout",
        "identifier": "cards",
        "config": { "columns": { "type": "fixed", "count": 1 }, "column_spacing": { "type": "fixed", "space": 8 } },
        "grid_state": { "conditions": { "size": [
            { "width": { "at_least": 600 }, "value": "wide" },
            { "value": "narrow" },
        ] } },
        "view_overrides": { "config": [{
            "when_state_matches": {
                "scope": ["$grids", "current", "conditions"], "key": "size",
                "value": { "equals": "wide" },
            },
            "value": { "columns": { "type": "fixed", "count": 3 } },
        }] },
        "items": [{ "view": label("card", json!({})) }],
    })
}

#[test]
fn a_grid_picks_its_columns_by_its_own_width() {
    use airship_layout::model::GridColumns;
    let mut stage = Stage::new(grid());
    let node = stage.id("cards");
    let columns = |stage: &Stage| stage.scene.grid_config(node).unwrap().columns.clone();
    assert_eq!(columns(&stage), GridColumns::Fixed { count: 1 });
    stage.send(SceneEvent::GridResized {
        grid: node,
        width: 599.0,
    });
    assert_eq!(columns(&stage), GridColumns::Fixed { count: 1 });
    stage.send(SceneEvent::GridResized {
        grid: node,
        width: 600.0,
    });
    assert_eq!(columns(&stage), GridColumns::Fixed { count: 3 });
}

fn hex(value: &str) -> Value {
    json!({ "default": { "type": "hex", "hex": value, "alpha": 1 } })
}

#[test]
fn overrides_follow_the_state_and_the_theme() {
    let mut dark = hex("#FFFFFF");
    dark["selectors"] = json!([{ "dark_mode": true, "color": { "hex": "#000000", "alpha": 0.5 } }]);
    let text = label(
        "price",
        json!({
            "background_color": dark,
            "ref": "price_key",
            "view_overrides": {
                "background_color": [
                    { "when_state_matches": key_equals("sale", json!(true)), "value": hex("#FF0000") },
                ],
                "text": [{ "when_state_matches": key_equals("sale", json!(true)), "value": "less" }],
            },
        }),
    );
    let mut stage = Stage::new(with_state(column(vec![
        text,
        setter("sale", "sale", json!(true)),
    ])));
    let node = stage.id("price");
    let shown = |stage: &Stage| -> (String, Option<Rgba>) {
        let view = stage.scene.view(node).unwrap();
        let ViewKind::Label(label) = &view.kind else {
            panic!()
        };
        let content = stage.scene.label(node, label);
        assert_eq!(content.refs, ["price_key"]);
        (content.text.to_owned(), stage.scene.background_color(node))
    };
    assert_eq!(shown(&stage), ("price".into(), Some(Rgba::WHITE)));
    stage.send(SceneEvent::EnvironmentChanged(Environment {
        dark_mode: true,
        ..Environment::default()
    }));
    assert_eq!(shown(&stage).1, Some(Rgba::BLACK.with_opacity(0.5)));
    stage.tap("sale");
    assert_eq!(
        shown(&stage),
        ("less".into(), Some(Rgba::opaque(255, 0, 0)))
    );
}

#[test]
fn a_stack_image_button_changes_its_layers() {
    let shape = |color: &str| {
        json!({
            "type": "shape",
            "shape": { "type": "ellipse", "color": hex(color) },
        })
    };
    let mut stage = Stage::new(with_state(column(vec![json!({
        "type": "stack_image_button", "identifier": "heart",
        "items": [shape("#000000")],
        "event_handlers": [{ "type": "tap", "state_actions": [
            { "type": "set", "key": "liked", "value": true }
        ] }],
        "view_overrides": { "items": [{
            "when_state_matches": key_equals("liked", json!(true)),
            "value": [shape("#000000"), shape("#FF0000")],
        }] },
    })])));
    let node: NodeId = stage.id("heart");
    assert_eq!(stage.scene.stack_items(node).len(), 1);
    stage.tap("heart");
    assert_eq!(stage.scene.stack_items(node).len(), 2);
}

#[test]
fn content_counts_the_views_around_it() {
    // Every answer brings the next controller, which would never end.
    let mut stage = Stage::new(async_view(json!({})));
    let mut controller = stage.id("offer");
    let mut answers = 0;
    while stage.scene.async_view(controller) == Some(AsyncViewPhase::Loading) {
        stage.send(SceneEvent::AsyncViewLoaded {
            controller,
            content: with_state(async_view(json!({}))),
        });
        answers += 1;
        if let Some(content) = stage.scene.async_content(controller) {
            let inside = content.children();
            controller = inside.first().map_or(controller, |it| it.id);
        }
    }
    assert_eq!(answers, View::MAX_DEPTH / 2);
}
