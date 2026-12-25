//! Where the words of a label and of a button are drawn.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

fn appearance(alignment: Option<&str>) -> Value {
    let mut appearance = json!({
        "font_size": 14, "color": hex("#000000"), "styles": ["underlined"],
    });
    if let Some(alignment) = alignment {
        appearance["alignment"] = json!(alignment);
    }
    appearance
}

fn underlined(alignment: Option<&str>) -> Value {
    json!({ "type": "label", "text": "Hello", "text_appearance": appearance(alignment) })
}

/// The left and the right end of the line under the only underlined words,
/// and the width of the window. Words are not painted without a screen, the
/// line under them is.
fn line(scene: &mut Scene<'_>) -> (f32, f32, f32) {
    let width = scene.at("panel").size.width.as_f32();
    let (lines, scale) = scene
        .cx
        .update(|window, _| (window.painted_underlines(), window.scale_factor()));
    assert_eq!(lines.len(), 1, "one text is underlined: {lines:?}");
    let left = lines[0].bounds.left().as_f32() / scale;
    let right = lines[0].bounds.right().as_f32() / scale;
    assert!(
        right - left > 10.,
        "the words have a width: {left} to {right}"
    );
    (left, right, width)
}

#[gpui::test]
fn a_label_that_states_no_alignment_is_in_the_middle(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(column(vec![underlined(None)])));
    let (left, right, width) = line(&mut scene);
    assert!(
        (left - (width - right)).abs() <= 1.,
        "{left} to {right} of {width}"
    );
}

#[gpui::test]
fn a_label_is_where_its_alignment_says(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(column(vec![underlined(Some("start"))])));
    let (left, right, width) = line(&mut scene);
    assert!(left <= 1. && right < width / 2., "{left} to {right}");

    let mut scene = Scene::open(cx, full(column(vec![underlined(Some("end"))])));
    let (left, right, width) = line(&mut scene);
    assert!(
        left > width / 2. && width - right <= 1.,
        "{left} to {right}"
    );

    let mut scene = Scene::open(cx, full(column(vec![underlined(Some("center"))])));
    let (left, right, width) = line(&mut scene);
    assert!(
        (left - (width - right)).abs() <= 1.,
        "{left} to {right} of {width}"
    );
}

#[gpui::test]
fn the_words_of_a_button_that_states_no_alignment_are_in_the_middle(cx: &mut TestAppContext) {
    let label = json!({ "type": "label", "text": "Hello", "text_appearance": appearance(None) });
    let button = json!({
        "type": "label_button", "identifier": "go", "label": label,
    });
    let mut scene = Scene::open(cx, full(column(vec![button])));
    let (left, right, width) = line(&mut scene);
    assert!(
        (left - (width - right)).abs() <= 1.,
        "{left} to {right} of {width}"
    );
}
