//! Which placement a scene gets, and which scenes get none. What the Web SDK 2.25.2 shows of each
//! of them was measured.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use airship_layout::environment::{Environment, Extent};
use airship_layout::model::{AirshipLayout, Dimension, Presentation};
use airship_layout::scene::{SceneEvent, SceneState};
use serde_json::{Value, json};
use support::stage::label;

fn placement(width: u32) -> Value {
    json!({ "size": { "width": width, "height": 50 }, "position": {} })
}

fn sizeless() -> Value {
    json!({ "position": {} })
}

/// For a window of the default size, which is wide.
fn matching(placement: Value) -> Value {
    json!({ "orientation": "landscape", "placement": placement })
}

fn other(placement: Value) -> Value {
    json!({ "orientation": "portrait", "placement": placement })
}

fn layout(kind: &str, default: Value, selectors: Value) -> Option<AirshipLayout> {
    AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": {
            "type": kind, "embedded_id": "home",
            "default_placement": default, "placement_selectors": selectors,
        },
        "view": label("Hello", json!({})),
    }))
    .ok()
}

/// The width of the scene, or none if nothing of it shows.
fn width(kind: &str, default: Value, selectors: Value) -> Option<Dimension> {
    let environment = Environment::default();
    let layout = layout(kind, default, selectors)?;
    if !layout.stopping_views_in(&environment, "").is_empty() {
        return None;
    }
    Some(match &layout.presentation {
        Presentation::Banner(it) => it.placements.resolve(&environment).size.width,
        Presentation::Modal(it) => it.placements.resolve(&environment).size.width,
        Presentation::Embedded(it) => it.placements.resolve(&environment).size.width,
    })
}

const KINDS: [&str; 3] = ["banner", "modal", "embedded"];
const DEFAULT: Option<Dimension> = Some(Dimension::Points(300.));
const SELECTED: Option<Dimension> = Some(Dimension::Points(100.));

#[test]
fn a_placement_that_applies_needs_a_size() {
    for kind in KINDS {
        let shown = |selectors: Value| width(kind, placement(300), selectors);
        assert_eq!(shown(json!([matching(placement(100))])), SELECTED);
        for odd in [
            sizeless(),
            json!({ "size": null, "position": {} }),
            json!(5),
            json!("odd"),
            json!([]),
        ] {
            assert_eq!(shown(json!([matching(odd.clone())])), None, "{kind} {odd}");
            assert_eq!(shown(json!([other(odd.clone())])), DEFAULT, "{kind} {odd}");
        }
    }
    let homeless = json!({ "size": { "width": 100, "height": 50 } });
    let shown = |kind| width(kind, placement(300), json!([matching(homeless.clone())]));
    assert_eq!(shown("banner"), None);
    assert_eq!(shown("modal"), SELECTED);
    assert_eq!(shown("embedded"), SELECTED);
}

#[test]
fn a_selector_without_a_placement_stands_for_the_default() {
    let good = matching(placement(100));
    for kind in KINDS {
        for first in [
            json!({ "orientation": "landscape" }),
            matching(json!(null)),
            json!(5),
            json!("odd"),
        ] {
            let selectors = json!([first, good]);
            assert_eq!(width(kind, placement(300), selectors), DEFAULT, "{first}");
        }
    }
}

#[test]
fn placement_selectors_that_are_no_list_stop_the_scene() {
    for kind in KINDS {
        let shown = |selectors: Value| width(kind, placement(300), selectors);
        for odd in [
            json!(0),
            json!(5),
            json!(true),
            json!(""),
            json!("odd"),
            json!({}),
        ] {
            assert_eq!(shown(odd.clone()), None, "{kind} {odd}");
        }
        assert_eq!(shown(json!(null)), DEFAULT);
        assert_eq!(shown(json!([])), DEFAULT);
        assert_eq!(shown(json!([null])), None);
        assert_eq!(shown(json!([other(placement(100)), null])), None);
        assert_eq!(shown(json!([matching(placement(100)), null])), SELECTED);
    }
}

#[test]
fn only_a_modal_needs_its_default_placement_while_a_selector_applies() {
    for odd in [json!(null), json!(5), sizeless()] {
        for kind in KINDS {
            let shown = |selectors: Value| width(kind, odd.clone(), selectors);
            let expected = if kind == "modal" { None } else { SELECTED };
            assert_eq!(shown(json!([matching(placement(100))])), expected, "{kind}");
            assert_eq!(shown(json!([other(placement(100))])), None, "{kind}");
            assert_eq!(shown(json!([])), None, "{kind}");
        }
    }
}

#[test]
fn a_scene_goes_away_when_the_window_gets_a_size_without_a_placement() {
    let narrow = Environment {
        window: Extent {
            width: 480.,
            height: 640.,
        },
        ..Environment::default()
    };
    for (selected, is_broken) in [(placement(100), false), (sizeless(), true)] {
        let layout = layout("modal", placement(300), json!([other(selected)])).unwrap();
        let mut scene = SceneState::new(Arc::new(layout), Environment::default(), "s");
        assert!(!scene.is_broken());
        scene.apply(SceneEvent::EnvironmentChanged(narrow.clone()));
        assert_eq!(scene.is_broken(), is_broken);
    }
}
