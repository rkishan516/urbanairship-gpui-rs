//! Banner, modal, fullscreen and HTML messages, read and turned into scenes.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use airship_layout::environment::{Environment, Extent};
use airship_layout::legacy::{ButtonBehavior, ButtonLayout, DisplayContent, DisplayError, Modal};
use airship_layout::model::{
    AirshipLayout, Dimension, LayoutError, Presentation, Rgba, VerticalPosition, View, ViewKind,
};
use airship_layout::scene::{SceneEffect, SceneEvent, SceneState};
use serde_json::{Map, Value, json};
use support::stage::reported;
use support::{fixture_paths, read};

fn converted(display_type: &str, display: Value) -> AirshipLayout {
    let content = DisplayContent::parse(display_type, display).unwrap();
    let layout = content.into_layout().unwrap();
    assert_eq!(layout.unsupported_views(), Vec::<&_>::new());
    layout
}

fn merged(mut base: Value, extra: Value) -> Value {
    let extra: Map<String, Value> = serde_json::from_value(extra).unwrap();
    base.as_object_mut().unwrap().extend(extra);
    base
}

/// A message with a heading and what `extra` adds to it.
fn message(extra: Value) -> Value {
    merged(json!({ "heading": { "text": "Sale" } }), extra)
}

fn button(id: &str, extra: Value) -> Value {
    merged(json!({ "id": id, "label": { "text": id } }), extra)
}

fn modal(extra: Value) -> Modal {
    match DisplayContent::parse("modal", message(extra)) {
        Ok(DisplayContent::Modal(it)) => it,
        other => panic!("{other:?}"),
    }
}

/// The texts, media and buttons in the order that they are drawn.
fn outline(layout: &AirshipLayout) -> Vec<String> {
    let mut found = Vec::new();
    layout.view.walk(&mut |view| match &view.kind {
        ViewKind::Label(it) => found.push(it.text.clone()),
        ViewKind::Media(it) => found.push(it.url.clone()),
        ViewKind::Button(it) => found.push(format!("[{}]", it.identifier)),
        _ => {}
    });
    found
}

fn first(layout: &AirshipLayout, is_it: impl Fn(&View) -> bool) -> View {
    let mut found = None;
    layout.view.walk(&mut |view| {
        if found.is_none() && is_it(view) {
            found = Some(view.clone());
        }
    });
    found.unwrap()
}

struct Shown {
    scene: SceneState,
}

impl Shown {
    fn new(layout: AirshipLayout) -> Self {
        let mut scene = SceneState::new(Arc::new(layout), Environment::default(), "seed");
        scene.apply(SceneEvent::Displayed);
        Self { scene }
    }

    fn send(&mut self, event: SceneEvent) -> Vec<Value> {
        let mut effects = self.scene.apply(event);
        if !self.scene.is_open() {
            effects.extend(self.scene.apply(SceneEvent::Gone));
        }
        effects
            .into_iter()
            .map(|it| match it {
                SceneEffect::Report { report, .. } => reported(&report),
                SceneEffect::Dismiss { cancel } => json!({ "dismiss": { "cancel": cancel } }),
                SceneEffect::RunActions { actions, .. } => json!({ "actions": actions }),
                SceneEffect::ClearFocus => json!("clear focus"),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn tap(&mut self, is_it: impl Fn(&View) -> bool) -> Vec<Value> {
        let view = first(self.scene.layout(), is_it);
        assert!(self.scene.is_tappable(view.id));
        self.send(SceneEvent::Tapped(view.id))
    }
}

fn is_button(id: &str) -> impl Fn(&View) -> bool {
    move |view| matches!(&view.kind, ViewKind::Button(it) if it.identifier == id)
}

#[test]
fn every_sample_message_turns_into_a_scene() {
    let mut counts = Map::new();
    for path in fixture_paths("messages") {
        let sample = read(&path);
        let message = sample
            .pointer("/in_app_message/message")
            .unwrap_or(&sample)
            .clone();
        let Some(display_type) = message["display_type"].as_str() else {
            continue;
        };
        let content = DisplayContent::parse(display_type, message["display"].clone())
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let layout = content.into_layout().unwrap();
        assert_eq!(layout.unsupported_views(), Vec::<&_>::new(), "{path:?}");
        let count = counts.entry(display_type).or_insert(json!(0));
        *count = json!(count.as_u64().unwrap() + 1);
    }
    assert_eq!(
        Value::Object(counts),
        json!({ "banner": 8, "fullscreen": 3, "html": 4, "layout": 5, "modal": 9 })
    );
}

#[test]
fn templates_order_the_content() {
    let display = |template| {
        json!({
            "heading": { "text": "heading" },
            "body": { "text": "body" },
            "media": { "url": "media", "type": "image" },
            "buttons": [button("yes", json!({})), button("no", json!({}))],
            "footer": button("terms", json!({})),
            "template": template,
        })
    };
    let end = ["[yes]", "yes", "[no]", "no", "[terms]", "terms"];
    for display_type in ["modal", "fullscreen"] {
        for (template, start) in [
            ("header_media_body", ["heading", "media", "body"]),
            ("media_header_body", ["media", "heading", "body"]),
            ("header_body_media", ["heading", "body", "media"]),
            ("from the future", ["media", "heading", "body"]),
        ] {
            let layout = converted(display_type, display(template));
            assert_eq!(
                outline(&layout),
                [&start[..], &end[..]].concat(),
                "{template}"
            );
        }
    }
    for (template, order) in [
        ("media_left", ["media", "heading", "body"]),
        ("media_right", ["heading", "body", "media"]),
    ] {
        let mut display = display(template);
        display["buttons"] = json!([]);
        assert_eq!(outline(&converted("banner", display)), order, "{template}");
    }
}

#[test]
fn a_banner_has_its_place_and_time() {
    let placed = |extra| match converted("banner", message(extra)).presentation {
        Presentation::Banner(it) => {
            let place = it.placements.resolve(&Environment::default());
            (it.duration_seconds, place.position.vertical)
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(placed(json!({})), (Some(15.0), VerticalPosition::Bottom));
    assert_eq!(
        placed(json!({ "placement": "top", "duration": 3 })),
        (Some(3.0), VerticalPosition::Top)
    );
}

#[test]
fn a_click_on_a_banner_runs_its_actions() {
    let actions = json!({ "open_external_url_action": "https://example.com" });
    let mut shown = Shown::new(converted("banner", message(json!({ "actions": actions }))));
    assert!(shown.scene.is_message_tappable());
    assert_eq!(
        shown.send(SceneEvent::MessageTapped),
        [
            json!({ "dismiss": { "cancel": false } }),
            json!({ "actions": actions }),
            json!(["in_app_resolution", { "resolution": { "type": "message_click", "display_time": "0.000" } }]),
        ]
    );
    assert!(!shown.scene.is_open());
}

#[test]
fn a_banner_without_actions_ignores_clicks() {
    for display in [message(json!({})), message(json!({ "actions": {} }))] {
        let mut shown = Shown::new(converted("banner", display));
        assert!(!shown.scene.is_message_tappable());
        assert_eq!(shown.send(SceneEvent::MessageTapped), Vec::<Value>::new());
        assert!(shown.scene.is_open());
    }
}

#[test]
fn buttons_close_the_message_and_run_actions() {
    let display = message(json!({ "buttons": [
        button("yes", json!({ "actions": { "add_tags_action": "sale" } })),
        button("never", json!({ "behavior": "cancel" })),
    ] }));
    let resolution = |id| {
        json!(["in_app_resolution", { "resolution": {
            "type": "button_click", "display_time": "0.000", "button_id": id,
        } }])
    };
    for display_type in ["banner", "modal", "fullscreen"] {
        let layout = converted(display_type, display.clone());
        assert_eq!(
            Shown::new(layout.clone()).tap(is_button("yes")),
            [
                json!("clear focus"),
                json!({ "dismiss": { "cancel": false } }),
                json!({ "actions": { "add_tags_action": "sale" } }),
                resolution("yes"),
            ]
        );
        assert_eq!(
            Shown::new(layout).tap(is_button("never")),
            [
                json!("clear focus"),
                json!({ "dismiss": { "cancel": true } }),
                resolution("never"),
            ]
        );
    }
}

#[test]
fn the_close_button_counts_as_the_user_leaving() {
    let html = json!({ "url": "https://example.com" });
    for (display_type, display) in [
        ("modal", message(json!({}))),
        ("fullscreen", message(json!({}))),
        ("html", html),
    ] {
        let mut shown = Shown::new(converted(display_type, display));
        let effects = shown.tap(|view| matches!(view.kind, ViewKind::IconView(_)));
        assert_eq!(
            effects,
            [
                json!({ "dismiss": { "cancel": false } }),
                json!(["in_app_resolution", { "resolution": {
                    "type": "user_dismissed", "display_time": "0.000",
                } }]),
            ]
        );
    }
}

#[test]
fn joined_buttons_are_round_only_at_the_ends() {
    let round = json!({ "border_radius": 6 });
    let corners = |layout: &str| -> Vec<[f64; 4]> {
        let buttons: Vec<_> = ["a", "b", "c"].map(|id| button(id, round.clone())).into();
        let layout = converted(
            "modal",
            message(json!({ "buttons": buttons, "button_layout": layout })),
        );
        ["a", "b", "c"]
            .map(|id| {
                let border = first(&layout, is_button(id)).common.border.unwrap();
                let it = border.corner_radius.unwrap();
                [it.top_left, it.top_right, it.bottom_right, it.bottom_left]
            })
            .into()
    };
    assert_eq!(
        corners("joined"),
        [[6.0, 0.0, 0.0, 6.0], [0.0; 4], [0.0, 6.0, 6.0, 0.0]]
    );
    assert_eq!(corners("separate"), [[6.0; 4]; 3]);
    assert_eq!(corners("stacked"), [[6.0; 4]; 3]);
}

#[test]
fn a_modal_fills_a_small_window_only_when_allowed() {
    let width = |extra, window: f64| {
        let layout = converted("modal", message(extra));
        let Presentation::Modal(it) = &layout.presentation else {
            panic!("not a modal");
        };
        let env = Environment {
            window: Extent {
                width: window,
                height: 800.0,
            },
            ..Environment::default()
        };
        let place = it.placements.resolve(&env);
        assert_eq!(place.size.width, Dimension::Percent(100.0));
        place.size.max_width
    };
    let limit = Some(Dimension::Points(420.0));
    assert_eq!(width(json!({}), 500.0), limit);
    assert_eq!(
        width(json!({ "allow_fullscreen_display": true }), 1300.0),
        limit
    );
    assert_eq!(
        width(json!({ "allow_fullscreen_display": true }), 500.0),
        None
    );
}

#[test]
fn an_html_message_keeps_its_shape() {
    let size = |extra| {
        let html = merged(json!({ "url": "https://example.com" }), extra);
        match converted("html", html).presentation {
            Presentation::Modal(it) => it.placements.resolve(&Environment::default()).size,
            other => panic!("{other:?}"),
        }
    };
    let locked = size(json!({ "width": 300, "height": 200, "aspect_lock": true }));
    assert_eq!(locked.aspect_ratio, Some(1.5));
    assert_eq!(locked.max_width, Some(Dimension::Points(300.0)));

    let large = size(json!({ "width": 5000, "height": 0 }));
    assert_eq!(large.aspect_ratio, None);
    assert_eq!(large.max_width, Some(Dimension::Points(420.0)));
    assert_eq!(large.max_height, Some(Dimension::Points(720.0)));

    let forced = size(json!({ "width": 300, "force_fullscreen_display": true }));
    assert_eq!(forced.max_width, None);
}

#[test]
fn text_is_shown_as_it_was_written() {
    let display = json!({ "body": {
        "text": "**not bold**",
        "alignment": "right",
        "size": 20,
        "color": "#80FF0000",
        "style": ["underline", "wavy"],
    } });
    let layout = converted("modal", display);
    let scene = Shown::new(layout.clone()).scene;
    let view = first(&layout, |view| matches!(view.kind, ViewKind::Label(_)));
    let ViewKind::Label(label) = &view.kind else {
        unreachable!();
    };
    let content = scene.label(view.id, label);
    let runs = content.runs(content.text);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].text, "**not bold**");
    assert!(!runs[0].style.bold);
    assert_eq!(content.appearance.font_size, Some(20.0));
}

#[test]
fn one_bad_part_does_not_spoil_a_message() {
    let it = modal(json!({
        "body": { "text": "" },
        "media": { "url": "https://example.com/a", "type": "hologram" },
        "buttons": [
            button("", json!({})),
            button(&"x".repeat(101), json!({})),
            { "id": "no label" },
            { "id": "empty", "label": { "text": "" } },
            button("good", json!({ "behavior": "explode", "background_color": "teal" })),
        ],
        "button_layout": 4,
        "border_radius": "round",
        "background_color": "#12345",
        "unknown": true,
    }));
    assert_eq!(it.card.body, None);
    assert_eq!(it.card.media, None);
    assert_eq!(it.card.button_layout, ButtonLayout::Stacked);
    assert_eq!(it.card.background_color, None);
    assert_eq!(it.border_radius, 0.0);
    let [button] = &it.card.buttons[..] else {
        panic!("{:?}", it.card.buttons);
    };
    assert_eq!(button.identifier, "good");
    assert_eq!(button.behavior, ButtonBehavior::Dismiss);
    assert_eq!(button.background_color, None);
}

/// How well one colour shows on another, from 1 to 21, as WCAG measures it.
fn contrast(one: Rgba, other: Rgba) -> f32 {
    let light = |color: Rgba| {
        let [red, green, blue] = [color.red, color.green, color.blue].map(|part| {
            let part = f32::from(part) / 255.;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
    };
    let ratio = light(one) / light(other);
    ratio.max(1. / ratio)
}

fn over(top: Rgba, below: Rgba) -> Rgba {
    let mix = |top_part: u8, below_part: u8| {
        let mixed = f32::from(top_part) * top.alpha + f32::from(below_part) * (1. - top.alpha);
        mixed.round() as u8
    };
    Rgba::opaque(
        mix(top.red, below.red),
        mix(top.green, below.green),
        mix(top.blue, below.blue),
    )
}

#[test]
fn the_close_icon_shows_over_any_picture() {
    let picture = json!({ "media": { "url": "photo", "type": "image" } });
    let messages = [
        ("modal", message(picture.clone())),
        ("fullscreen", message(picture)),
        ("html", json!({ "url": "https://example.com" })),
    ];
    for (display_type, display) in messages {
        for icon_color in [None, Some("#FFFFFF")] {
            let extra = json!({ "dismiss_button_color": icon_color });
            let layout = converted(display_type, merged(display.clone(), extra));
            let plate = first(&layout, |view| matches!(view.kind, ViewKind::Empty));
            let button = first(&layout, |view| matches!(view.kind, ViewKind::IconView(_)));
            let scene = Shown::new(layout).scene;
            let icon_color = scene.color(&scene.icon(button.id).unwrap().color);
            let plate = scene.background_color(plate.id).unwrap();
            for picture in [Rgba::BLACK, Rgba::WHITE] {
                let ratio = contrast(icon_color, over(plate, picture));
                assert!(ratio > 4.5, "{display_type} over {picture:?}: {ratio}");
            }
        }
    }
}

#[test]
fn a_message_with_nothing_to_show_is_an_error() {
    let parse = |display_type, display| DisplayContent::parse(display_type, display).unwrap_err();
    for display_type in ["banner", "modal", "fullscreen"] {
        let empty = json!({ "heading": { "text": "" }, "buttons": [] });
        assert_eq!(parse(display_type, empty), DisplayError::NoText);
        let malformed = parse(display_type, json!("text"));
        assert!(matches!(malformed, DisplayError::Malformed(_)));
    }
    let buttons: Vec<_> = ["a", "b", "c"].map(|id| button(id, json!({}))).into();
    assert_eq!(
        parse("banner", message(json!({ "buttons": buttons }))),
        DisplayError::TooManyButtons(3)
    );
    assert_eq!(parse("html", json!({})), DisplayError::NoUrl);
    assert_eq!(
        parse("sticker", json!({})),
        DisplayError::UnknownType("sticker".into())
    );
    assert_eq!(
        parse("layout", json!({ "layout": { "version": 99 } })),
        DisplayError::Layout(LayoutError::UnsupportedVersion(99))
    );
    assert!(matches!(
        parse("layout", json!({})),
        DisplayError::Layout(LayoutError::Malformed(_))
    ));
}

#[test]
fn a_custom_message_is_left_to_the_app() {
    let display = json!({ "anything": [1, 2] });
    let content = DisplayContent::parse("custom", display.clone()).unwrap();
    assert_eq!(content, DisplayContent::Custom(display));
    assert_eq!(content.into_layout(), None);
}
