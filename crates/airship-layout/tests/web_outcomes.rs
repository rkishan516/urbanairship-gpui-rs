//! Which incomplete scenes open. `fixtures/web_outcomes.json` holds, for one view of every kind and
//! each of its parts, whether the Web SDK 2.25.2 shows a scene in which that part is wrong. The
//! row of each kind without a change is the control: it shows. A `full_` scene has nearly every part
//! that its kind can have.

#![allow(clippy::unwrap_used)]

use airship_layout::model::AirshipLayout;
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

/// What opens here although the Web SDK shows nothing. Each of them can be shown without the
/// broken part, or was accepted by the Android SDK.
const SHOWN_ALL_THE_SAME: &[(&str, &str)] = &[
    ("container", "/items/0"),
    ("container", "/items/0/size"),
    ("linear", "/items/0"),
    ("label", "/text_appearance/color/default"),
    ("pager_indicator", "/view/items/1/view/bindings"),
    ("dropdown", "/view/items/0/view/options"),
    ("checkbox", "/view/items/0"),
    ("full_banner", "/presentation/default_placement/shadow"),
    ("full_ib_url", "/items/0/view/button_click"),
    ("full_image", "/items/0/view/url_selectors"),
    ("full_label", "/border/stroke_color"),
    ("full_label", "/icon_start/icon/color/selectors"),
    ("full_label", "/labels/type"),
    (
        "full_label",
        "/shadow/selectors/0/shadow/box_shadow/color/default/hex",
    ),
    ("full_label", "/text_appearance/color/default"),
    ("full_label", "/view_overrides/border/0"),
    ("full_label", "/view_overrides/icon_start"),
    ("full_label", "/visibility/invert_when_state_matches"),
    ("full_pager", "/branching"),
    (
        "full_pager",
        "/view/items/0/view/items/0/automated_actions/0",
    ),
    (
        "full_pager",
        "/view/items/0/view/items/0/branching/next_page",
    ),
    ("full_pager", "/view/items/0/view/items/0/state_actions/0"),
    ("full_sms", "/view/items/0/view/locales/0"),
    ("full_stack_view", "/items/0/view/items/2/url"),
    (
        "full_stack_view",
        "/items/0/view/view_overrides/items/0/value",
    ),
    (
        "full_stack_view",
        "/items/0/view/view_overrides/items/0/when_state_matches",
    ),
    (
        "pager_indicator",
        "/view/items/1/view/bindings/selected/shapes",
    ),
    (
        "radio",
        "/view/items/0/view/view/items/0/view/style/bindings",
    ),
    (
        "score",
        "/view/items/0/view/style/bindings/unselected/shapes/0/color",
    ),
    ("score_tl", "/view/items/0/view/view/items"),
    ("story", "/view/items/0/view/items/0/view"),
];

#[derive(Deserialize)]
struct Outcomes {
    bases: IndexMap<String, Value>,
    /// Bases that are a whole layout.
    layouts: IndexMap<String, Value>,
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct Case {
    base: String,
    /// A JSON pointer to the part that is wrong. Absent in a control.
    at: Option<String>,
    /// What stands there instead. Absent if the part is missing.
    #[serde(default, deserialize_with = "stated")]
    to: Option<Value>,
    shows: bool,
}

/// Tells null from absent.
fn stated<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

fn changed(mut view: Value, case: &Case) -> Value {
    let Some(at) = &case.at else {
        return view;
    };
    let (parent, key) = at.rsplit_once('/').unwrap();
    match (view.pointer_mut(parent), &case.to) {
        (Some(Value::Object(parent)), Some(to)) => {
            parent.insert(key.into(), to.clone());
        }
        (Some(Value::Array(parent)), Some(to)) => {
            parent[key.parse::<usize>().unwrap()] = to.clone();
        }
        (Some(Value::Object(parent)), None) => {
            parent.remove(key).unwrap();
        }
        _ => panic!("nothing to change: {case:?}"),
    }
    view
}

fn beside_words(view: Value) -> Value {
    let words = json!({
        "type": "label", "text": "Beside",
        "text_appearance": { "font_size": 14, "color": { "default": { "hex": "#000000" } } },
    });
    let row = |view: Value| json!({ "size": { "width": "100%", "height": "auto" }, "view": view });
    json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "100%", "height": "100%" } },
        },
        "view": {
            "type": "linear_layout", "direction": "vertical", "items": [row(words), row(view)],
        },
    })
}

fn opens(outcomes: &Outcomes, case: &Case) -> bool {
    let layout = match outcomes.layouts.get(&case.base) {
        Some(layout) => changed(layout.clone(), case),
        None => beside_words(changed(outcomes.bases[&case.base].clone(), case)),
    };
    AirshipLayout::from_value(layout).is_ok_and(|it| it.stopping_views().is_empty())
}

#[test]
fn a_scene_opens_wherever_the_web_shows_it() {
    let outcomes: Outcomes =
        serde_json::from_str(include_str!("fixtures/web_outcomes.json")).unwrap();
    assert!(outcomes.cases.len() > 1000);
    let mut refused = Vec::new();
    let mut shown = Vec::new();
    for case in &outcomes.cases {
        let opens = opens(&outcomes, case);
        if case.at.is_none() {
            assert!(case.shows && opens, "a control: {case:?}");
        }
        match (case.shows, opens) {
            (true, false) => refused.push(format!("{case:?}")),
            (false, true) => shown.push((case.base.as_str(), case.at.as_deref().unwrap())),
            _ => {}
        }
    }
    assert_eq!(refused.len(), 0, "{}", refused.join("\n"));
    shown.sort_unstable();
    shown.dedup();
    let mut expected = SHOWN_ALL_THE_SAME.to_vec();
    expected.sort_unstable();
    assert_eq!(shown, expected);
}
