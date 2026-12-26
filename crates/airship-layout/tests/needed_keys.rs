//! What a view without one of its keys does to the scene, wherever the view is.
//!
//! `fixtures/needed_keys.json` holds one view of every kind and what the Web SDK 2.25.2 does once a
//! key of it is missing, null or of a wrong kind. `web` has one letter for each [`Place`]: `o` if
//! the scene opens and stays, `n` if it never shows, `g` if it opens and goes away when the user
//! gets to the view.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use airship_layout::environment::Environment;
use airship_layout::model::AirshipLayout;
use airship_layout::scene::{SceneEvent, SceneState};
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use support::stage::{button, column, find, key_equals, label, setter, with_state};

#[derive(Deserialize)]
struct Table {
    bases: IndexMap<String, Base>,
    cases: Vec<Case>,
}

#[derive(Clone, Deserialize)]
struct Base {
    /// The view in the controllers that it needs.
    view: Value,
    /// A JSON pointer to the view itself.
    at: String,
}

#[derive(Debug, Deserialize)]
struct Case {
    base: String,
    /// A JSON pointer from the view to the key. Absent in a control.
    at: Option<String>,
    /// What stands there instead. Absent if the key is missing.
    #[serde(default, deserialize_with = "stated")]
    to: Option<Value>,
    web: String,
}

/// Tells null from absent.
fn stated<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Clone, Copy)]
enum Place {
    Open,
    /// Until a tap switches the view on.
    Hidden,
    /// On the third page, which the Web SDK builds with the second.
    Later,
    /// The same, and nothing switches it on.
    LaterHidden,
}

const PLACES: [Place; 4] = [Place::Open, Place::Hidden, Place::Later, Place::LaterHidden];

fn changed(mut base: Base, case: &Case, place: Place) -> Value {
    let view = base.view.pointer_mut(&base.at).unwrap();
    if let Some(at) = &case.at {
        let (parent, key) = at.rsplit_once('/').unwrap();
        match (view.pointer_mut(parent).unwrap(), &case.to) {
            (Value::Object(parent), Some(to)) => {
                parent.insert(key.into(), to.clone());
            }
            (Value::Array(parent), Some(to)) => parent[key.parse::<usize>().unwrap()] = to.clone(),
            (Value::Object(parent), None) => {
                parent.remove(key).unwrap();
            }
            _ => panic!("nothing to change: {case:?}"),
        }
    }
    if matches!(place, Place::Hidden | Place::LaterHidden) {
        view["visibility"] = json!({
            "default": false,
            "invert_when_state_matches": key_equals("shown", json!(true)),
        });
    }
    base.view
}

fn outcome(base: &Base, case: &Case, place: Place) -> char {
    let words = || label("Beside", json!({}));
    let bad = changed(base.clone(), case, place);
    let (view, taps) = match place {
        Place::Open | Place::Hidden => {
            let view = column(vec![words(), bad, setter("show", "shown", json!(true))]);
            (view, &["show"][..])
        }
        Place::Later | Place::LaterHidden => {
            let pages: Vec<_> = [words(), words(), bad]
                .into_iter()
                .enumerate()
                .map(
                    |(index, view)| json!({ "identifier": format!("outer {index}"), "view": view }),
                )
                .collect();
            let view = json!({
                "type": "pager_controller", "identifier": "outer",
                "view": column(vec![
                    words(),
                    json!({ "type": "pager", "items": pages }),
                    button("go", json!({ "button_click": ["pager_next"] })),
                ]),
            });
            (view, &["go", "go"][..])
        }
    };
    let layout = AirshipLayout::from_value(json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "100%", "height": "100%" } },
        },
        "view": with_state(view),
    }))
    .unwrap();
    if !layout.stopping_views().is_empty() {
        return 'n';
    }
    let mut scene = SceneState::new(Arc::new(layout), Environment::default(), "");
    scene.apply(SceneEvent::Displayed);
    assert!(!scene.is_broken(), "right after it opened: {case:?}");
    for name in taps {
        let button = find(&scene.layout().view, name).unwrap();
        scene.apply(SceneEvent::Tapped(button));
        if scene.is_broken() {
            return 'g';
        }
    }
    'o'
}

#[test]
fn a_view_without_a_needed_key_ends_the_scene_when_the_web_does() {
    let table: Table = serde_json::from_str(include_str!("fixtures/needed_keys.json")).unwrap();
    assert!(table.cases.len() > 390);
    let mut different = Vec::new();
    for case in &table.cases {
        let base = &table.bases[&case.base];
        let here: String = PLACES.map(|it| outcome(base, case, it)).iter().collect();
        if case.at.is_none() {
            assert_eq!(case.web, "oooo", "a control: {case:?}");
        }
        if here != case.web {
            different.push(format!("here {here}: {case:?}"));
        }
    }
    assert_eq!(different.len(), 0, "{}", different.join("\n"));
}
