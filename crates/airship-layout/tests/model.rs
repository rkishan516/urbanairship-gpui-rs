//! Decoding, selectors, predicates and versions.

#![allow(clippy::unwrap_used)]

mod support;

use airship_layout::VersionMatcher;
use airship_layout::environment::{Environment, Extent, Orientation, WindowSize};
use airship_layout::model::{
    AirshipLayout, Dimension, ItemRole, LayoutColor, LayoutError, LayoutRole, Presentation, Rgba,
    Unsupported, View, ViewKind,
};
use airship_layout::predicate::Predicate;
use serde_json::{Value, json};
use support::form::{checkbox, form, score};
use support::stage::{column, label, with_state};

fn document(view: Value) -> Value {
    json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "80%", "height": 400 } },
        },
        "view": view,
    })
}

fn window(width: f64, height: f64) -> Environment {
    Environment {
        window: Extent { width, height },
        ..Environment::default()
    }
}

/// The Web SDK does not look at it.
#[test]
fn a_layout_of_any_version_is_read() {
    let mut layout = document(json!({ "type": "empty_view" }));
    for version in [0, 1, 2, 3, 99].map(Value::from) {
        layout["version"] = version.clone();
        let read = AirshipLayout::from_value(layout.clone()).unwrap();
        assert_eq!(json!(read.version), version);
    }
    for unreadable in [json!(null), json!("odd"), json!(1.5), json!([]), json!({})] {
        layout["version"] = unreadable.clone();
        let read = AirshipLayout::from_value(layout.clone()).unwrap();
        assert_eq!(read.version, 1, "{unreadable}");
    }
}

#[test]
fn a_layout_without_presentation_or_view_is_malformed() {
    for key in ["presentation", "view"] {
        let mut layout = document(json!({ "type": "empty_view" }));
        layout.as_object_mut().unwrap().remove(key);
        let result = AirshipLayout::from_value(layout);
        assert!(
            matches!(result, Err(LayoutError::Malformed(_))),
            "{key}: {result:?}"
        );
    }
    assert!(AirshipLayout::from_value(json!("text")).is_err());
}

#[test]
fn one_bad_view_leaves_its_neighbours() {
    let layout = AirshipLayout::from_value(document(column(vec![
        label("before", json!({ "border": "thick", "unknown": 1 })),
        json!({ "type": "hologram" }),
        json!({ "type": "media", "media_type": "image" }),
        label("after", json!({})),
    ])))
    .unwrap();
    let ViewKind::LinearLayout(list) = &layout.view.kind else {
        panic!()
    };
    assert_eq!(list.items.len(), 4);
    let types: Vec<_> = layout
        .unsupported_views()
        .iter()
        .map(|it| it.view_type.clone())
        .collect();
    assert_eq!(types, ["hologram", "media"]);
}

#[test]
fn every_view_type_decodes() {
    let binding = json!({ "shapes": [] });
    let mut look = binding.clone();
    look["text_appearance"] = json!({});
    let bindings = json!({ "selected": binding, "unselected": look });
    let inner = || label("x", json!({}));
    let icon = json!({ "type": "icon", "icon": "checkmark", "color": {
        "default": { "hex": "#000000" } }, "scale": 1 });
    let image = json!({ "type": "icon", "icon": "close", "color": {
        "default": { "hex": "#000000" } } });
    let samples = [
        json!({ "type": "container", "items": [
            { "position": { "horizontal": "center", "vertical": "center" },
              "size": { "width": "100%", "height": "100%" }, "view": inner() } ] }),
        column(vec![inner()]),
        json!({ "type": "grid_layout", "identifier": "g", "items": [],
            "config": { "columns": { "type": "fit", "max": 3,
                "min_width": { "type": "text_scaled", "size": 100 } } } }),
        json!({ "type": "scroll_layout", "direction": "vertical", "view": inner() }),
        json!({ "type": "media", "media_type": "image", "url": "u", "media_fit": "center_crop" }),
        inner(),
        json!({ "type": "label_button", "identifier": "b", "label": inner() }),
        json!({ "type": "image_button", "identifier": "b", "image": image }),
        json!({ "type": "button_layout", "identifier": "b", "view": inner() }),
        json!({ "type": "stack_image_button", "identifier": "b", "items": [] }),
        json!({ "type": "stack_image_view", "items": [] }),
        json!({ "type": "icon_view", "icon": icon }),
        json!({ "type": "web_view", "url": "u" }),
        json!({ "type": "custom_view", "name": "map", "properties": {} }),
        json!({ "type": "empty_view" }),
        json!({ "type": "pager", "items": [] }),
        json!({ "type": "pager_controller", "identifier": "p", "view": inner() }),
        json!({ "type": "pager_indicator", "bindings": bindings, "spacing": 4 }),
        json!({ "type": "story_indicator", "source": { "type": "pager" }, "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal",
            "progress_color": { "default": { "hex": "#FFFFFF" } },
            "track_color": { "default": { "hex": "#000000" } } } }),
        json!({ "type": "form_controller", "identifier": "f", "view": inner() }),
        json!({ "type": "nps_form_controller", "identifier": "f", "nps_identifier": "s",
            "view": inner() }),
        json!({ "type": "state_controller", "view": inner() }),
        json!({ "type": "video_controller", "identifier": "v", "view": inner() }),
        json!({ "type": "async_view_controller", "identifier": "a",
            "request": { "type": "content", "url": "u" }, "placeholder": inner() }),
        json!({ "type": "checkbox_controller", "identifier": "c", "view": inner() }),
        json!({ "type": "radio_input_controller", "identifier": "c", "view": inner() }),
        json!({ "type": "score_controller", "identifier": "c", "view": inner() }),
        json!({ "type": "checkbox", "reporting_value": "c",
            "style": { "type": "checkbox", "bindings": bindings } }),
        json!({ "type": "radio_input", "reporting_value": "c",
            "style": { "type": "checkbox", "bindings": bindings } }),
        json!({ "type": "toggle", "identifier": "t",
            "style": { "type": "checkbox", "bindings": bindings } }),
        json!({ "type": "basic_toggle_layout", "identifier": "t", "view": inner() }),
        json!({ "type": "checkbox_toggle_layout", "identifier": "t", "reporting_value": 1,
            "view": inner() }),
        json!({ "type": "radio_input_toggle_layout", "identifier": "t", "reporting_value": 1,
            "view": inner() }),
        json!({ "type": "score_toggle_layout", "identifier": "t", "reporting_value": 1,
            "view": inner() }),
        json!({ "type": "score", "identifier": "s", "style": { "type": "number_range",
            "start": 0, "end": 5, "bindings": bindings } }),
        json!({ "type": "text_input", "identifier": "i", "input_type": "text_multiline",
            "text_appearance": {} }),
        json!({ "type": "dropdown_input", "identifier": "d", "text_appearance": {},
            "options": { "type": "preset", "preset": "us_states" } }),
    ];
    for sample in samples {
        let view: View = serde_json::from_value(sample).unwrap();
        assert!(
            !matches!(view.kind, ViewKind::Unsupported(_)),
            "{:?}",
            view.kind
        );
    }
}

#[test]
fn a_placement_follows_the_window() {
    let mut layout = document(json!({ "type": "empty_view" }));
    layout["presentation"]["placement_selectors"] = json!([
        { "window_size": "gigantic", "placement": { "size": { "width": 1, "height": 1 } } },
        { "window_size": "large", "placement": { "size": { "width": 900, "height": 1 } } },
        { "window_size": "medium", "orientation": "portrait",
          "placement": { "size": { "width": 500, "height": 1 } } },
    ]);
    let layout = AirshipLayout::from_value(layout).unwrap();
    let Presentation::Modal(modal) = &layout.presentation else {
        panic!()
    };
    let width = |environment: &Environment| {
        let placement = modal.placements.resolve(environment);
        format!("{:?}", placement.size.width)
    };
    let expected = |value: Value| {
        let mut size = document(json!({ "type": "empty_view" }));
        size["presentation"]["default_placement"]["size"]["width"] = value;
        let layout = AirshipLayout::from_value(size).unwrap();
        let Presentation::Modal(modal) = layout.presentation else {
            panic!()
        };
        format!("{:?}", modal.placements.default.size.width)
    };
    assert_eq!(width(&window(2000.0, 1000.0)), expected(json!(900)));
    assert_eq!(width(&window(1100.0, 1500.0)), expected(json!(500)));
    assert_eq!(width(&window(1100.0, 600.0)), expected(json!("80%")));
    let mut wide = window(1100.0, 600.0);
    wide.breakpoints.large = 1000.0;
    assert_eq!(wide.window_size(), WindowSize::Large);
    assert_eq!(width(&wide), expected(json!(900)));
}

/// Read in Chromium from a scene with a selector for each class of the Web SDK 2.25.2.
#[test]
fn the_longer_side_of_a_window_is_its_size() {
    use Orientation::{Landscape, Portrait};
    use WindowSize::{Large, Medium, Small};
    let rows = [
        (600., 1023., Small, Portrait),
        (600., 1024., Medium, Portrait),
        (1023., 600., Small, Landscape),
        (1024., 600., Medium, Landscape),
        (1919., 900., Medium, Landscape),
        (1920., 900., Large, Landscape),
        (900., 1920., Large, Portrait),
        (700., 700., Small, Portrait),
        (701., 700., Small, Landscape),
    ];
    for (width, height, size, orientation) in rows {
        let environment = window(width, height);
        assert_eq!(environment.window_size(), size, "{width} x {height}");
        assert_eq!(environment.orientation(), orientation, "{width} x {height}");
    }
}

#[test]
fn named_conditions_come_from_the_window_and_feed_selectors() {
    let mut layout = document(json!({ "type": "empty_view" }));
    layout["environment_state"] = json!({ "conditions": { "room": [
        { "window_width": { "at_most": 500 }, "value": "tight" },
        { "value": "ample" },
    ] } });
    let layout = AirshipLayout::from_value(layout).unwrap();
    let color: LayoutColor = serde_json::from_value(json!({
        "default": { "hex": "#FFFFFF" },
        "selectors": [{
            "environment_conditions": { "room": "tight" }, "color": { "hex": "#80FF0000" },
        }],
    }))
    .unwrap();
    let at = |width: f64| {
        layout
            .references
            .colors
            .resolve(&color, &layout.environment(window(width, 500.0)))
    };
    assert_eq!(at(501.0), Rgba::WHITE);
    assert_eq!(
        at(500.0),
        Rgba::opaque(255, 0, 0).with_opacity(128.0 / 255.0)
    );
}

#[test]
fn a_colour_can_be_a_name() {
    let mut layout = document(json!({ "type": "empty_view" }));
    layout["references"] = json!({ "colors": {
        "brand": { "default": { "hex": "#010203", "alpha": 1 } },
        "broken": { "default": { "hex": "blue" } },
    } });
    let layout = AirshipLayout::from_value(layout).unwrap();
    let named = |name: &str| {
        let color: LayoutColor =
            serde_json::from_value(json!({ "type": "reference", "name": name })).unwrap();
        layout
            .references
            .colors
            .resolve(&color, &Environment::default())
    };
    assert_eq!(named("brand"), Rgba::opaque(1, 2, 3));
    assert_eq!(named("broken"), Rgba::BLACK);
}

fn holds(predicate: Value, value: Value) -> bool {
    Predicate::from_value(&predicate).unwrap().matches(&value)
}

#[test]
fn predicates_test_values_at_a_path() {
    let person =
        json!({ "name": { "first": "José" }, "age": 36.0, "tags": ["a", "b"], "none": null });
    for (predicate, expected) in [
        (json!({ "key": "age", "value": { "equals": 36 } }), true),
        (
            json!({ "key": "age", "value": { "at_least": 36, "at_most": 40 } }),
            true,
        ),
        (
            json!({ "key": "age", "value": { "at_least": 36.5 } }),
            false,
        ),
        (
            json!({ "scope": ["name"], "key": "first", "value": { "equals": "jose" } }),
            false,
        ),
        (
            json!({ "scope": ["name"], "key": "first", "ignore_case": true,
            "value": { "equals": "jose" } }),
            true,
        ),
        (
            json!({ "scope": ["name", "first"], "value": { "is_present": true } }),
            true,
        ),
        (
            json!({ "key": "none", "value": { "is_present": true } }),
            false,
        ),
        (
            json!({ "key": "gone", "value": { "is_present": false } }),
            true,
        ),
        (
            json!({ "scope": ["gone", "deep"], "key": "x", "value": { "at_least": 0 } }),
            false,
        ),
        (
            json!({ "key": "tags", "value": { "array_contains": { "value": { "equals": "b" } } } }),
            true,
        ),
        (
            json!({ "key": "tags", "value": { "index": 0,
            "array_contains": { "value": { "equals": "b" } } } }),
            false,
        ),
        (
            json!({ "key": "age", "value": { "array_contains": { "value": { "equals": 3 } } } }),
            false,
        ),
        (
            json!({ "key": "tags", "value": { "array_length": { "value": { "equals": 2 } } } }),
            true,
        ),
        (
            json!({ "scope": ["name"], "key": "first", "value": { "string_begins": "Jo" } }),
            true,
        ),
        (
            json!({ "scope": ["name"], "key": "first", "value": { "string_ends": "x" } }),
            false,
        ),
    ] {
        assert_eq!(
            holds(predicate.clone(), person.clone()),
            expected,
            "{predicate}"
        );
    }
}

#[test]
fn predicates_combine() {
    let is = |key: &str| json!({ "key": key, "value": { "equals": true } });
    let state = json!({ "a": true, "b": false });
    assert!(!holds(json!({ "and": [is("a"), is("b")] }), state.clone()));
    assert!(holds(json!({ "or": [is("a"), is("b")] }), state.clone()));
    assert!(holds(json!({ "not": [is("b")] }), state.clone()));
    assert!(holds(json!({ "not": is("b") }), state.clone()));
    assert!(holds(json!({ "and": [] }), state.clone()));
    assert!(!holds(json!({ "or": [] }), state));
}

#[test]
fn a_predicate_that_does_not_parse_is_an_error() {
    for predicate in [
        json!([]),
        json!({ "key": "a" }),
        json!({ "key": "a", "value": {} }),
        json!({ "and": { "key": "a" } }),
        json!({ "not": [] }),
        json!({ "value": { "version_matches": "nonsense" } }),
    ] {
        assert!(Predicate::from_value(&predicate).is_err(), "{predicate}");
    }
}

#[test]
fn versions_match_exactly_by_prefix_and_by_range() {
    for (constraint, version, expected) in [
        ("1.2", "1.2", true),
        ("1.2", "1.2.0", false),
        ("1.2.+", "1.2.9", true),
        ("1.2.+", "1.20", false),
        ("+", "anything", true),
        ("[1.0,2.0]", "2.0", true),
        ("[1.0,2.0[", "2.0", false),
        ("]1.0,2.0]", "1.0", false),
        ("[1.0,)", "99.1.2", true),
        ("(,2.0]", "2.0.1", false),
        ("[1.0, 2.0]", "1.5-beta", true),
        ("[1.0,2.0]", "x", false),
    ] {
        let matcher = VersionMatcher::parse(constraint).unwrap();
        assert_eq!(matcher.matches(version), expected, "{constraint} {version}");
    }
    for constraint in ["", "(,)", "[1.0", "[a,b]", "beta"] {
        assert_eq!(VersionMatcher::parse(constraint), None, "{constraint}");
    }
}

/// `view` inside `depth` others.
fn nested(depth: usize, view: Value) -> Value {
    (0..depth).fold(view, |view, _| with_state(view))
}

#[test]
fn a_view_that_is_too_deep_is_left_out() {
    let deepest = View::MAX_DEPTH - 1;
    let words = label("deep", json!({}));
    let layout = AirshipLayout::from_value(document(nested(deepest, words.clone()))).unwrap();
    assert_eq!(layout.unsupported_views(), Vec::<&_>::new());

    // As deep as JSON text can get, with the stack of a main thread on Windows.
    let decode = move || {
        let layout = AirshipLayout::from_value(document(nested(120, words))).unwrap();
        let left_out = layout.unsupported_views();
        assert_eq!(left_out.len(), 1);
        assert_eq!(left_out[0].view_type, "state_controller");
        // The next one starts at the top again.
        let layout = AirshipLayout::from_value(document(nested(deepest, json!({}))));
        assert_eq!(layout.unwrap().unsupported_views()[0].view_type, "");
    };
    let thread = std::thread::Builder::new().stack_size(1024 * 1024);
    thread.spawn(decode).unwrap().join().unwrap();
}

#[test]
fn decoding_a_deep_scene_takes_little_of_the_stack() {
    let grid = |view: Value| {
        let size = json!({ "width": "100%", "height": "100%" });
        json!({
            "type": "grid_layout", "identifier": "cards",
            "config": { "columns": { "type": "fixed", "count": 1 } },
            "items": [{ "size": size, "view": view }],
        })
    };
    let deepest = (1..View::MAX_DEPTH).fold(label("deep", json!({})), |view, _| grid(view));
    // Grids took 1 MB in a debug build, which is all that a main thread on Windows has.
    let thread = std::thread::Builder::new().stack_size(512 * 1024);
    let decode = move || AirshipLayout::from_value(document(deepest)).unwrap();
    let layout = thread.spawn(decode).unwrap().join().unwrap();

    let mut texts = 0;
    layout.view.walk(&mut |view| {
        texts += usize::from(matches!(view.kind, ViewKind::Label(_)));
    });
    assert_eq!(texts, 1);
}

#[test]
fn no_known_layout_comes_near_the_deepest_view() {
    fn depth(view: &View) -> usize {
        let children = view.children().into_iter();
        1 + children.map(|child| depth(child)).max().unwrap_or(0)
    }
    for path in support::fixture_paths("scenes") {
        let document = support::read(&path);
        for layout in [
            &document["display"]["layout"],
            &document["layout"],
            &document,
        ] {
            if let Ok(layout) = AirshipLayout::from_value(layout.clone()) {
                let depth = depth(&layout.view);
                assert!(
                    depth * 3 < View::MAX_DEPTH * 2,
                    "{depth}: {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn a_banner_can_count_in_milliseconds() {
    let seconds = |extra: Value| {
        let mut layout = document(json!({ "type": "empty_view" }));
        layout["presentation"] = json!({
            "type": "banner",
            "default_placement": {
                "position": { "horizontal": "center", "vertical": "top" },
                "size": { "width": "100%", "height": "auto" },
            },
        });
        let presentation = layout["presentation"].as_object_mut().unwrap();
        presentation.extend(extra.as_object().unwrap().clone());
        match AirshipLayout::from_value(layout).unwrap().presentation {
            Presentation::Banner(banner) => banner.duration_seconds,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(seconds(json!({})), None);
    assert_eq!(seconds(json!({ "duration_milliseconds": 7500 })), Some(7.5));
    assert_eq!(seconds(json!({ "duration_milliseconds": "7500" })), None);
    let both = json!({ "duration_seconds": 3, "duration_milliseconds": 7500 });
    assert_eq!(seconds(both), Some(3.));
    let broken = json!({ "duration_seconds": "3", "duration_milliseconds": 7500 });
    assert_eq!(seconds(broken), Some(7.5));
    let zero = json!({ "duration_seconds": 0, "duration_milliseconds": 7500 });
    assert_eq!(seconds(zero), Some(7.5));
    assert_eq!(seconds(json!({ "duration_seconds": -5 })), None);
}

#[test]
fn a_whole_number_can_be_written_with_a_point() {
    let mut foods = json!({
        "type": "checkbox_controller", "identifier": "foods",
        "min_selection": 1, "max_selection": 2,
        "view": column(vec![checkbox("fish"), checkbox("rice")]),
    });
    let mut rating = score("rating");
    let mut layout = document(form("on_demand", vec![foods.clone(), rating.clone()]));
    let expected = kinds(&AirshipLayout::from_value(layout.clone()).unwrap());

    foods["min_selection"] = json!(1.0);
    foods["max_selection"] = json!(2.0);
    rating["style"]["start"] = json!(0.0);
    rating["style"]["end"] = json!(10.0);
    layout["view"] = form("on_demand", vec![foods, rating]);
    layout["version"] = json!(1.0);
    let read = AirshipLayout::from_value(layout).unwrap();
    assert_eq!(read.version, 1);
    assert_eq!(read.unsupported_views(), Vec::<&Unsupported>::new());
    assert_eq!(kinds(&read), expected);
}

/// The inputs of a layout, without the identities that every view gets anew.
fn kinds(layout: &AirshipLayout) -> Vec<String> {
    let mut found = Vec::new();
    layout.view.walk(&mut |view| match &view.kind {
        ViewKind::CheckboxController(it) => {
            found.push(format!("{:?} {:?}", it.min_selection, it.max_selection));
        }
        ViewKind::Score(it) => found.push(format!("{:?}", it.style)),
        _ => {}
    });
    found
}

/// The Web SDK hands a text on to CSS, which takes no length without a unit.
#[test]
fn a_size_reads_as_in_css() {
    let points = Dimension::Points;
    let percent = Dimension::Percent;
    for (size, expected) in [
        (json!(10), points(10.0)),
        (json!(10.5), points(10.5)),
        (json!(0), points(0.0)),
        (json!("0"), points(0.0)),
        (json!("10px"), points(10.0)),
        (json!("80%"), percent(80.0)),
        (json!(" 50% "), percent(50.0)),
        (json!("+50%"), percent(50.0)),
        (json!(".5%"), percent(0.5)),
        (json!("1e2%"), percent(100.0)),
        (json!("150%"), percent(150.0)),
        (json!("10PX"), points(10.0)),
        (json!("10Px"), points(10.0)),
        (json!("1in"), points(96.0)),
        (json!("1IN"), points(96.0)),
        (json!(" +1in"), points(96.0)),
        (json!("0in"), points(0.0)),
        (json!("2.54cm"), points(96.0)),
        (json!("25.4MM"), points(96.0)),
        (json!("72pt"), points(96.0)),
        (json!("36Pt"), points(48.0)),
        (json!("6pc"), points(96.0)),
        (json!("101.6Q"), points(96.0)),
        (json!("101.6q"), points(96.0)),
    ] {
        let read = serde_json::from_value::<Dimension>(size.clone()).unwrap();
        let is_close = match (read, expected) {
            (Dimension::Points(read), Dimension::Points(expected)) => {
                (read - expected).abs() < 1e-9
            }
            _ => read == expected,
        };
        assert!(is_close, "{size} is {read:?}");
    }
    for size in [
        json!("auto"),
        json!(" auto"),
        json!("AUTO"),
        json!("10"),
        json!("10.5"),
        json!("-10"),
        json!(-10),
        json!(-0.5),
        json!("-10%"),
        json!("-10px"),
        json!("-1in"),
        json!("10 pt"),
        json!("1in2"),
        json!("1inch"),
        json!("in"),
        json!("10\u{fc}"),
        json!("50 %"),
        json!("50.%"),
        json!("50%%"),
        json!("%"),
        json!("NaN%"),
        json!("inf"),
        json!("inf%"),
        json!("odd"),
        json!(""),
    ] {
        let read = serde_json::from_value::<Dimension>(size.clone());
        assert!(matches!(read, Ok(Dimension::Auto)), "{size} is {read:?}");
    }
}

/// Edge has no length above 33,554,428.
#[test]
fn a_size_without_measure_is_the_longest_length() {
    for size in [
        json!(33_554_428),
        json!(33_554_429),
        json!(u64::MAX),
        json!(1e39),
        json!(1e300),
        json!("1e39px"),
        json!("1e400px"),
        json!("1e38in"),
    ] {
        let read = serde_json::from_value::<Dimension>(size.clone()).unwrap();
        assert_eq!(read, Dimension::Points(33_554_428.0), "{size}");
    }
    for size in ["1e39%", "1e400%"] {
        let read = serde_json::from_value::<Dimension>(json!(size)).unwrap();
        assert_eq!(read, Dimension::Percent(33_554_428.0), "{size}");
    }
}

#[test]
fn a_role_that_nobody_knows_leaves_the_view_as_it_is() {
    let roles = |layout: &str, item: &str| {
        let view = json!({
            "type": "linear_layout",
            "direction": "vertical",
            "accessibility_role": { "type": layout, "hierarchical": true },
            "items": [{
                "size": { "width": "auto", "height": "auto" },
                "accessibility_role": { "type": item },
                "view": label("a", json!({})),
            }],
        });
        let layout = AirshipLayout::from_value(document(view)).unwrap();
        let ViewKind::LinearLayout(linear) = &layout.view.kind else {
            panic!()
        };
        (
            linear.accessibility_role,
            linear.items[0].accessibility_role,
        )
    };
    let list = (Some(LayoutRole::ListView), Some(ItemRole::ListItem));
    assert_eq!(roles("list_view", "list_item"), list);
    assert_eq!(roles("table", "row"), (None, None));
}

#[test]
fn a_scene_opens_with_the_pictures_of_its_views() {
    let media = |kind: &str, url: &str| json!({ "type": "media", "media_type": kind, "media_fit": "center_inside", "url": url });
    let image_url = |url: &str| json!({ "type": "image_url", "url": url });
    let url = |url: &str| json!({ "type": "url", "url": url });
    let behind = |view: Value, url: &str| {
        let mut view = view;
        view["backgrounds"] = json!([
            { "type": "color", "color": { "default": { "type": "hex", "hex": "#FFFFFF" } } },
            media("image", url),
        ]);
        view
    };
    let mut dark = media("image", "light");
    dark["url_selectors"] = json!([
        { "platform": "web", "dark_mode": true, "url": "dark" },
    ]);
    let mut later = media("image", "now");
    later["view_overrides"] = json!({ "url": [{ "value": "later" }] });
    let empty = json!({ "type": "empty_view" });
    let toggle = json!({
        "type": "basic_toggle_layout",
        "identifier": "toggle",
        "view": empty,
    });
    let cases = [
        (media("image", "a"), vec!["a"]),
        (media("video", "a"), vec![]),
        (media("youtube", "a"), vec![]),
        (dark, vec!["dark"]),
        (later, vec!["now"]),
        (
            column(vec![
                media("image", "a"),
                media("image", "b"),
                media("image", "a"),
            ]),
            vec!["a", "b"],
        ),
        (
            json!({ "type": "stack_image_view", "items": [image_url("a"), image_url("b")] }),
            vec!["a", "b"],
        ),
        (
            json!({ "type": "image_button", "identifier": "it", "image": url("a") }),
            vec!["a"],
        ),
        (
            json!({ "type": "stack_image_button", "identifier": "it", "items": [image_url("a")] }),
            vec!["a"],
        ),
        (
            behind(
                json!({ "type": "button_layout", "identifier": "it", "view": media("image", "b") }),
                "a",
            ),
            vec!["a", "b"],
        ),
        (behind(column(vec![]), "a"), vec!["a"]),
        (
            behind(json!({ "type": "container", "items": [] }), "a"),
            vec!["a"],
        ),
        (
            behind(json!({ "type": "scroll_layout", "view": empty }), "a"),
            vec!["a"],
        ),
        (behind(toggle, "a"), vec!["a"]),
        (
            behind(
                json!({ "type": "pager", "items": [
                    { "identifier": "one", "view": label("One", json!({})) },
                    { "identifier": "two", "view": media("image", "b") },
                ] }),
                "a",
            ),
            vec!["a", "b"],
        ),
    ];
    for (view, pictures) in cases {
        let layout = AirshipLayout::from_value(document(view.clone())).unwrap();
        assert!(layout.unsupported_views().is_empty(), "{view}");
        let environment = layout.environment(Environment {
            dark_mode: true,
            ..Environment::default()
        });
        assert_eq!(layout.pictures(&environment), pictures, "{view}");
    }
}
