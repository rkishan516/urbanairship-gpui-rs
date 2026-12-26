//! Where the words of a label and of a button are drawn.

use airship_layout::environment::LayoutDirection;
use gpui::{Hsla, Modifiers, MouseButton, TestAppContext, point, px, rgb};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full};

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

/// The lines under the rows of a text, from its first row. The blank at which a row wraps has a
/// line of its own, which is left out.
fn rows(scene: &mut Scene<'_>) -> Vec<(f32, f32)> {
    let (lines, scale) = scene
        .cx
        .update(|window, _| (window.painted_underlines(), window.scale_factor()));
    let ends = |it: gpui::Bounds<gpui::ScaledPixels>| {
        (it.left().as_f32() / scale, it.right().as_f32() / scale)
    };
    let lines = lines.iter().map(|line| ends(line.bounds));
    lines.filter(|(left, right)| right - left > 10.).collect()
}

/// A label that takes more than one row.
fn long(alignment: Option<&str>) -> Value {
    let text = "a text of words that is a good deal longer than one row of the window is wide, \
        so that it goes on in a second row and then ends"
        .repeat(3);
    json!({ "type": "label", "text": text, "text_appearance": appearance(alignment) })
}

#[gpui::test]
fn one_row_that_states_no_alignment_is_in_the_middle(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(column(vec![underlined(None)])));
    let (left, right, width) = line(&mut scene);
    assert!(
        (left - (width - right)).abs() <= 1.,
        "{left} to {right} of {width}"
    );
}

#[gpui::test]
fn rows_that_state_no_alignment_are_at_the_start(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(column(vec![long(None)])));
    let rows = rows(&mut scene);
    assert!(
        rows.len() > 1 && rows.iter().all(|it| it.0 <= 1.),
        "{rows:?}"
    );
}

/// A browser centres the words in a button, and the Web SDK makes one of these layouts.
#[gpui::test]
fn rows_in_a_layout_to_press_that_state_no_alignment_are_in_the_middle(cx: &mut TestAppContext) {
    let button = |label| json!({ "type": "label_button", "identifier": "in", "label": label });
    for kind in ["button_layout", "basic_toggle_layout"] {
        for words in [long(None), button(long(None))] {
            let around = json!({
                "type": kind, "identifier": "go", "view": column(vec![words]),
                "on_toggle_on": {}, "on_toggle_off": {},
            });
            let mut cx = cx.clone();
            let mut scene = Scene::open(&mut cx, full(column(vec![around])));
            let width = scene.at("panel").size.width.as_f32();
            let rows = rows(&mut scene);
            assert!(rows.len() > 1, "{kind}: {rows:?}");
            for (left, right) in rows {
                assert!(
                    (left - (width - right)).abs() <= 1.,
                    "{kind}: {left} to {right} of {width}"
                );
            }
        }
    }
}

/// A label in a scene that is laid out from right to left.
fn from_the_right(cx: &mut TestAppContext, label: Value) -> Scene<'_> {
    Scene::with(cx, full(column(vec![label])), Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    })
}

#[gpui::test]
fn from_right_to_left_a_row_starts_at_the_right(cx: &mut TestAppContext) {
    let mut scene = from_the_right(cx, underlined(Some("start")));
    let (left, right, width) = line(&mut scene);
    assert!(
        left > width / 2. && width - right <= 1.,
        "start: {left} to {right}"
    );

    let mut scene = from_the_right(cx, underlined(Some("end")));
    let (left, right, width) = line(&mut scene);
    assert!(left <= 1. && right < width / 2., "end: {left} to {right}");

    let mut scene = from_the_right(cx, underlined(None));
    let (left, right, width) = line(&mut scene);
    assert!(
        (left - (width - right)).abs() <= 1.,
        "none: {left} to {right} of {width}"
    );

    let mut scene = from_the_right(cx, long(None));
    let width = scene.at("panel").size.width.as_f32();
    let rows = rows(&mut scene);
    assert!(
        rows.len() > 1 && rows.iter().all(|it| width - it.1 <= 1.),
        "{rows:?} of {width}"
    );
}

/// A browser moves the full stop of an English sentence to the left there.
#[gpui::test]
fn from_right_to_left_the_mark_at_the_end_of_a_text_is_at_its_left(cx: &mut TestAppContext) {
    let label = json!({
        "type": "label", "text": "Read [this](https://example.com).",
        "text_appearance": {
            "font_size": 20, "color": hex("#000000"), "alignment": "start",
        },
        "markdown": { "appearance": { "anchor": { "styles": ["underlined"] } } },
    });
    let mut scene = from_the_right(cx, label);
    let (left, right, width) = line(&mut scene);
    assert!(
        width - right <= 1. && width - left < 5. * 12.,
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

#[gpui::test]
fn words_of_automatic_width_wrap_in_a_box_with_room_for_two_rows(cx: &mut TestAppContext) {
    let label = json!({
        "type": "label", "text": "many small words that go on", "text_appearance": {
            "font_size": 10, "color": hex("#000000"), "styles": ["underlined"],
        },
    });
    let button = json!({ "type": "label_button", "identifier": "go", "label": label });
    for view in [label, button] {
        let count = [json!("auto"), json!(24), json!(60), json!(23)].map(|height| {
            let words = sized(json!("auto"), height, view.clone());
            let words = merged(
                words,
                json!({ "position": { "horizontal": "center", "vertical": "center" } }),
            );
            let around = json!({ "type": "container", "items": [words] });
            let narrow = sized(json!(124), json!(100), around);
            rows(&mut Scene::open(cx, full(list("vertical", vec![narrow])))).len()
        });
        assert_eq!(count, [2, 2, 2, 1], "{view}");
    }
}

/// Unlike the rows of a label in a `button_layout`.
#[gpui::test]
fn the_rows_of_a_button_that_states_no_alignment_are_at_the_start(cx: &mut TestAppContext) {
    let button = json!({ "type": "label_button", "identifier": "go", "label": long(None) });
    let mut left_to_right = cx.clone();
    let mut scene = Scene::open(&mut left_to_right, full(column(vec![button.clone()])));
    let shown = rows(&mut scene);
    assert!(
        shown.len() > 1 && shown.iter().all(|it| it.0 <= 1.),
        "{shown:?}"
    );

    let mut scene = from_the_right(cx, button);
    let width = scene.at("panel").size.width.as_f32();
    let shown = rows(&mut scene);
    assert!(
        shown.len() > 1 && shown.iter().all(|it| width - it.1 <= 1.),
        "{shown:?} of {width}"
    );
}

/// Characters are 6 points wide in tests, and a row is 12 high.
fn small(text: &str, look: Value) -> Value {
    let style = json!({ "font_size": 10, "color": hex("#000000"), "styles": ["underlined"] });
    json!({ "type": "label", "text": text, "text_appearance": merged(style, look) })
}

/// How high a label of these lines is, and how far below its top the line
/// under the first words is.
fn height(cx: &mut TestAppContext, text: &str, look: Value) -> (f32, f32) {
    let mut scene = Scene::open(cx, full(column(vec![small(text, look)])));
    let area = scene.at(Box::leak(text.to_owned().into_boxed_str()));
    let line = scene.cx.update(|window, _| {
        let line = window.painted_underlines()[0].bounds.top();
        line.as_f32() / window.scale_factor()
    });
    (area.size.height.as_f32(), line - area.top().as_f32())
}

#[gpui::test]
fn a_row_of_words_is_as_high_as_on_the_web(cx: &mut TestAppContext) {
    let (one, _) = height(cx, "Hello", json!({}));
    let (ten, _) = height(cx, &["Hello"; 10].join("\n"), json!({ "font_size": 14 }));
    assert_eq!([one, ten], [12., 168.]);
}

#[gpui::test]
fn a_line_height_adds_its_room_below_the_words(cx: &mut TestAppContext) {
    let mut look = |multiplier: f32| {
        let look = json!({ "line_height_multiplier": multiplier });
        height(cx, "Hello\nyou", look)
    };
    let (single, words) = look(1.);
    assert_eq!(single, 20.);
    assert_eq!(look(1.5), (30., words));
    assert_eq!(look(3.), (60., words));
}

/// The lines under the words that show of `view` in a box of 100 by `height`
/// points: how far each is below the top of the box, and how long it is.
fn rows_in(cx: &mut TestAppContext, height: u32, view: &Value) -> Vec<(f32, f32)> {
    let item = sized(json!(100), json!(height), view.clone());
    let scene = Scene::open(cx, full(list("vertical", vec![item])));
    let (lines, scale) = scene
        .cx
        .update(|window, _| (window.painted_underlines(), window.scale_factor()));
    let mut rows: Vec<(f32, f32)> = Vec::new();
    for line in lines {
        let seen = line.bounds.intersect(&line.content_mask.bounds);
        let (top, length) = (seen.top().as_f32(), seen.size.width.as_f32());
        match rows.last_mut() {
            // The three dots have a line of their own.
            Some(row) if row.0 == top / scale => row.1 += length / scale,
            _ if !seen.is_empty() => rows.push((top / scale, length / scale)),
            _ => {}
        }
    }
    rows
}

#[gpui::test]
fn a_label_of_a_stated_height_shows_the_rows_that_fit(cx: &mut TestAppContext) {
    let label = small("first\nsecond\nthird", json!({}));
    let button = json!({ "type": "label_button", "identifier": "go", "label": label });
    let whole = sized(json!("100%"), json!("100%"), label.clone());
    let middle = json!({ "horizontal": "center", "vertical": "center" });
    let boxed =
        json!({ "type": "container", "items": [merged(whole, json!({ "position": middle }))] });
    let (_, words) = height(cx, "first", json!({}));

    for view in [&label, &button, &boxed] {
        let two = [(words + 3., 30.), (words + 15., 42.)];
        assert_eq!(
            rows_in(cx, 30, view),
            two,
            "the second row ends in three dots"
        );
        let three = [(words + 2., 30.), (words + 14., 36.), (words + 26., 30.)];
        assert_eq!(rows_in(cx, 40, view), three);
        assert_eq!(rows_in(cx, 8, view), [], "the line is below the box");
    }
}

/// Measured with Segoe UI: a text whose first line is short has its ellipsis beside it.
#[gpui::test]
fn an_ellipsis_stands_beside_a_line_that_is_not_the_last_one(cx: &mut TestAppContext) {
    let (_, words) = height(cx, "first", json!({}));
    for alignment in ["start", "center", "end"] {
        let look = json!({ "alignment": alignment });
        let label = small("first\nsecond", look);
        // At the end of the room the ellipsis has no place, and the word is still whole.
        let shown = if alignment == "end" { 30. } else { 36. };
        assert_eq!(rows_in(cx, 12, &label), [(words, shown)], "{alignment}");
    }
}

/// In a box of 100 by 60 Edge shows a button that is 30% high 24 high, which is its padding. All
/// rows of its text show, with their middle in the middle of the button. With a stated height the
/// rows are cut, and a button that is a part of the box wide has its padding beside them.
#[gpui::test]
fn a_label_button_that_is_a_part_of_a_container_keeps_its_padding(cx: &mut TestAppContext) {
    let (_, words) = height(cx, "first", json!({}));
    let text = "first\nsecond\nthird";
    let button = |look: Value| {
        let label = merged(small(text, json!({})), look);
        json!({ "type": "label_button", "identifier": "go", "label": label })
    };
    let boxed = |width: Value, height: Value, view: Value| {
        let place = json!({ "position": { "horizontal": "start", "vertical": "top" } });
        json!({ "type": "container", "items": [merged(sized(width, height, view), place)] })
    };
    let filled = json!({ "background_color": hex("#FFE08A") });
    let rows = [(words - 6., 30.), (words + 6., 36.), (words + 18., 30.)];
    for look in [json!({}), filled] {
        for width in [json!(90), json!("90%"), json!("auto")] {
            let view = boxed(width.clone(), json!("30%"), button(look.clone()));
            assert_eq!(rows_in(cx, 60, &view), rows, "{width} {look}");
        }
        let long = json!({ "type": "label_button", "identifier": "go",
            "label": merged(small("many small words", json!({})), look.clone()) });
        let part = boxed(json!("50%"), json!(12), long.clone());
        assert_eq!(
            rows_in(cx, 60, &part),
            [(words, 24.)],
            "50 less 24 of padding"
        );
        let stated = boxed(json!(50), json!(12), long);
        assert_eq!(rows_in(cx, 60, &stated), [(words, 48.)], "no padding");
    }
}

/// In a cell of 100 Edge leaves 76 to the words of a button that is as wide as the cell. That is room
/// for nine letters of 8.
#[gpui::test]
fn a_label_button_as_wide_as_its_cell_keeps_its_padding(cx: &mut TestAppContext) {
    let (_, words) = height(cx, "first", json!({}));
    let label = small("many small words and many more", json!({}));
    let button = json!({ "type": "label_button", "identifier": "go", "label": label });
    for (width, room) in [(json!("100%"), 72.), (json!(100), 96.)] {
        let grid = json!({ "type": "grid_layout",
            "config": { "columns": { "type": "fixed", "count": 1 } },
            "items": [sized(width.clone(), json!(12), button.clone())] });
        assert_eq!(rows_in(cx, 60, &grid), [(words, room)], "{width}");
    }
}

/// The border and the padding take all 40 of its width. In Edge the button is then as high as three
/// rows of one letter each, and none of them shows.
#[gpui::test]
fn letters_without_room_do_not_show(cx: &mut TestAppContext) {
    let button = json!({ "type": "label_button", "identifier": "go",
        "border": { "stroke_width": 8, "stroke_color": hex("#30304F") },
        "label": small("Yes", json!({})) });
    let grid = json!({ "type": "grid_layout",
        "config": { "columns": { "type": "fixed", "count": 1 } },
        "items": [sized(json!("40%"), json!("auto"), button)] });
    let shown: f32 = rows_in(cx, 60, &grid).iter().map(|(_, width)| width).sum();
    assert_eq!(shown, 0.);
}

#[gpui::test]
fn a_row_higher_than_its_label_starts_at_the_top(cx: &mut TestAppContext) {
    let high = json!({ "line_height_multiplier": 3 });
    let (_, words) = height(cx, "first", high.clone());
    let label = small("first\nsecond", high);
    assert_eq!(rows_in(cx, 20, &label), [(words, 36.)]);
}

/// Where the first line under the words of `view` may show in a box of 100 by `height` points:
/// the top and the bottom.
fn room_of_words(cx: &mut TestAppContext, height: Value, view: &Value) -> (f32, f32) {
    let item = sized(json!(100), height, view.clone());
    let scene = Scene::open(cx, full(list("vertical", vec![item])));
    let (lines, scale) = scene
        .cx
        .update(|window, _| (window.painted_underlines(), window.scale_factor()));
    let room = lines[0].content_mask.bounds;
    (room.top().as_f32() / scale, room.bottom().as_f32() / scale)
}

/// Measured with letters of 24 pixels and a multiplier of 0.4: only 9.6 pixels of them show.
#[gpui::test]
fn rows_lower_than_their_letters_cut_them(cx: &mut TestAppContext) {
    let low = json!({ "line_height_multiplier": 0.4 });
    let label = small("first\nsecond", low);
    let button = json!({ "type": "label_button", "identifier": "go", "label": label });
    assert_eq!(room_of_words(cx, json!("auto"), &label), (0., 8.));
    for view in [&label, &button] {
        assert_eq!(room_of_words(cx, json!(40), view), (16., 24.), "the middle");
        assert_eq!(room_of_words(cx, json!(6), view), (0., 6.));
    }
}

/// Two texts of 24 share 36. As in the Web SDK, each starts at the top of its 18, and its last row
/// is cut there.
#[gpui::test]
fn a_label_lower_than_its_words_shows_the_top_of_them(cx: &mut TestAppContext) {
    let (_, first_line) = height(cx, "first\nsecond", json!({}));
    for width in [json!("100%"), json!("auto")] {
        let texts = ["first\nsecond", "third\nfourth"].map(|text| {
            let label = small(text, json!({}));
            sized(width.clone(), json!("auto"), label)
        });
        let low = sized(json!(100), json!(36), list("vertical", texts.into()));
        let scene = Scene::open(cx, full(list("vertical", vec![low])));
        let lines = scene.cx.update(|window, _| {
            let scale = window.scale_factor();
            let lines = window.painted_underlines().into_iter().map(|line| {
                let room = line.content_mask.bounds;
                [line.bounds.top(), room.top(), room.bottom()].map(|it| it.as_f32() / scale)
            });
            lines.collect::<Vec<_>>()
        });
        let expected = [[first_line, 0., 18.], [18. + first_line, 18., 36.]];
        assert_eq!(lines, expected, "labels of a width of {width}");
    }
}

#[gpui::test]
fn a_text_without_a_size_has_16_pixels(cx: &mut TestAppContext) {
    let look = json!({ "color": hex("#000000"), "styles": ["underlined"], "alignment": "start" });
    let label = json!({ "type": "label", "text": "Ten chars.", "text_appearance": look });
    let mut scene = Scene::open(cx, full(column(vec![label])));
    let (left, right, _) = line(&mut scene);
    assert_eq!((left, right), (0., 96.), "a character is 0.6 of the size");
}

/// Asks for 15 points in a field, in an app that writes with 13.
fn field_in_a_small_app<'a>(cx: &'a mut TestAppContext, kind: Value) -> Scene<'a> {
    let field = json!({
        "identifier": "field", "input_type": "text", "place_holder": "Your words",
        "options": [{ "reporting_value": "a", "label": "First" }],
        "text_appearance": {
            "font_size": 15, "color": hex("#ff0000"), "styles": ["underlined"],
        },
    });
    let mut scene = Scene::open(cx, full(form(vec![merged(field, kind)])));
    scene.page.update(scene.cx, |page, cx| {
        page.text_size = px(13.);
        cx.notify();
    });
    scene.cx.run_until_parked();
    scene.wait(0.5);
    scene
}

#[gpui::test]
fn a_field_takes_the_size_of_the_app_and_the_colour_of_the_layout(cx: &mut TestAppContext) {
    for kind in ["text_input", "dropdown_input"] {
        let mut scene = field_in_a_small_app(cx, json!({ "type": kind }));
        let (left, right, _) = line(&mut scene);
        assert_eq!((left, right), (5., 83.), "ten letters of 13 px in a {kind}");
        let lines = scene.cx.update(|window, _| window.painted_underlines());
        assert_eq!(
            lines[0].color,
            rgb(0xff0000).into(),
            "the placeholder of a {kind}"
        );
    }
}

/// A field for one line is as high as the letters of the font, the others are 1.15 of its size.
#[gpui::test]
fn a_field_is_as_high_as_one_row_and_the_room_around_it(cx: &mut TestAppContext) {
    for (kind, wanted) in [
        (json!({ "type": "text_input" }), 27.),
        (
            json!({ "type": "text_input", "input_type": "text_multiline" }),
            24.95,
        ),
        (json!({ "type": "dropdown_input" }), 24.95),
    ] {
        let mut scene = field_in_a_small_app(cx, kind.clone());
        let height = scene.at("field").size.height.as_f32();
        assert!((height - wanted).abs() <= 0.5, "{height} of {kind}");
    }
}

/// Fonts such as Segoe UI are 1.33 times their size high, more than the row.
#[gpui::test]
fn a_field_shows_the_letters_that_reach_out_of_the_row(cx: &mut TestAppContext) {
    let mut scene = field_in_a_small_app(cx, json!({ "type": "text_input" }));
    let field = scene.at("field");
    let clip = scene.cx.update(|window, _| {
        let clip = window.painted_underlines()[0].content_mask.bounds;
        let scale = window.scale_factor();
        [clip.top(), clip.bottom()].map(|edge| edge.as_f32() / scale)
    });
    let above = field.center().y.as_f32() - clip[0];
    let below = clip[1] - field.center().y.as_f32();
    assert!(
        above >= 13. * 1.33 / 2. && below >= 13. * 1.33 / 2.,
        "{above} above and {below} below the middle"
    );
}

/// A label with one link, whose look the layout gives as `anchor`.
fn linked<'a>(cx: &'a mut TestAppContext, anchor: Value, look: Value) -> Scene<'a> {
    let label = json!({
        "type": "label", "text": LINK,
        "text_appearance": merged(json!({ "font_size": 10, "color": hex("#000000") }), look),
        "markdown": { "appearance": anchor },
    });
    Scene::settled(cx, full(column(vec![label])))
}

const LINK: &str = "[Read more](https://example.com/more)";

fn line_colors(scene: &mut Scene<'_>) -> Vec<Hsla> {
    let lines = scene.cx.update(|window, _| window.painted_underlines());
    lines.iter().map(|line| line.color).collect()
}

#[gpui::test]
fn a_link_is_blue_and_has_a_line_only_when_its_look_asks_for_one(cx: &mut TestAppContext) {
    let red = json!({ "color": hex("#ff0000"), "styles": ["underlined"] });
    for (anchor, look, expected) in [
        (json!({}), json!({}), vec![]),
        (json!({ "anchor": {} }), json!({}), vec![]),
        (
            json!({ "anchor": { "styles": ["bold"] } }),
            json!({}),
            vec![],
        ),
        (
            json!({}),
            json!({ "styles": ["underlined"] }),
            vec![0x0000ee],
        ),
        (
            json!({ "anchor": { "styles": ["underlined"] } }),
            json!({}),
            vec![0x0000ee],
        ),
        (json!({ "anchor": red }), json!({}), vec![0xff0000]),
    ] {
        let mut scene = linked(cx, anchor.clone(), look.clone());
        let expected: Vec<Hsla> = expected.into_iter().map(|it| rgb(it).into()).collect();
        assert_eq!(line_colors(&mut scene), expected, "{anchor} in {look}");
    }
}

#[gpui::test]
fn a_link_without_a_colour_of_its_own_is_red_while_the_mouse_is_down(cx: &mut TestAppContext) {
    for (color, pressed) in [(None, 0xff0000), (Some("#008000"), 0x008000)] {
        let mut anchor = json!({ "styles": ["underlined"] });
        if let Some(color) = color {
            anchor["color"] = hex(color);
        }
        let mut scene = linked(
            cx,
            json!({ "anchor": anchor }),
            json!({ "alignment": "center" }),
        );
        let free = line_colors(&mut scene);
        let middle = scene.at(LINK).center();
        let button = MouseButton::Left;
        scene
            .cx
            .simulate_mouse_down(middle, button, Modifiers::none());
        assert_eq!(line_colors(&mut scene), [rgb(pressed).into()], "{color:?}");
        let away = scene.at("panel").bottom_right() - point(px(5.), px(5.));
        scene.cx.simulate_mouse_up(away, button, Modifiers::none());
        assert_eq!(line_colors(&mut scene), free, "{color:?} let go elsewhere");
        assert_eq!(scene.urls(), [] as [&str; 0]);
    }
}

#[gpui::test]
fn a_highlight_has_the_corners_that_the_layout_gives_it(cx: &mut TestAppContext) {
    let label = json!({
        "type": "label", "text": "a ==marked== word",
        "text_appearance": { "font_size": 20, "color": hex("#000000"), "alignment": "start" },
        "markdown": { "appearance": { "highlight": {
            "color": hex("#ffee00"), "corner_radius": 4,
        } } },
    });
    let scene = Scene::settled(cx, full(column(vec![label])));
    let (quads, scale) = scene
        .cx
        .update(|window, _| (window.painted_quads(), window.scale_factor()));
    let radii = quads
        .iter()
        .map(|it| it.corner_radii.top_left.as_f32() / scale);
    assert_eq!(radii.fold(0., f32::max), 4.);
}

/// Of 20 px, raised words are 15 px large and 7.5 px higher, and lowered ones
/// 3.75 px lower.
#[gpui::test]
fn raised_and_lowered_words_are_where_a_browser_puts_them(cx: &mut TestAppContext) {
    let mut line_of = |text: &str| {
        let label = json!({
            "type": "label", "text": text,
            "text_appearance": {
                "font_size": 20, "color": hex("#000000"), "alignment": "start",
                "styles": ["underlined"],
            },
        });
        let scene = Scene::settled(cx, full(column(vec![label])));
        let (lines, scale) = scene
            .cx
            .update(|window, _| (window.painted_underlines(), window.scale_factor()));
        let line = lines.last().expect("the words have a line").bounds;
        [line.top(), line.size.width].map(|it| it.as_f32() / scale)
    };
    let [level, width] = line_of("x");
    assert_eq!(width, 12.);
    // The line of smaller words is nearer to the letters.
    let nearer = 5. * -0.275 * 0.618;
    for (text, down) in [("a^^x^^", -7.5), ("a,{x},", 3.75)] {
        let [top, width] = line_of(text);
        assert_eq!(width, 9., "{text}");
        let expected = level + down - nearer;
        assert!(
            (top - expected).abs() <= 0.5,
            "{top} and not {expected} of {text}"
        );
    }
}

/// The letters of the label and of the button are 8.4 px wide.
#[gpui::test]
fn kerning_is_added_after_each_letter_of_labels_and_buttons(cx: &mut TestAppContext) {
    let mut look = appearance(Some("start"));
    look["kerning"] = json!(1);
    let label = json!({ "type": "label", "text": "ten letter", "text_appearance": look });
    let button = json!({
        "type": "label_button", "identifier": "go", "label": label, "button_click": ["dismiss"],
    });
    for view in [label, button] {
        let mut scene = Scene::open(cx, full(column(vec![view])));
        let (left, right, _) = line(&mut scene);
        assert!((right - left - 94.).abs() < 0.6, "{left} to {right}");
    }
}

/// The heights that the web SDK gives to the same views, at a font size of 20.
#[gpui::test]
fn a_label_without_words_has_no_row(cx: &mut TestAppContext) {
    let blue = json!({ "background_color": hex("#0000FF") });
    let border = json!({ "border": { "stroke_width": 3, "stroke_color": hex("#0000FF") } });
    let icon = json!({ "icon_start": {
        "type": "floating", "space": 8,
        "icon": { "type": "icon", "icon": "checkmark", "scale": 1, "color": hex("#0000FF") },
    } });
    let words = |text: &str, extra: &Value| {
        let label = json!({
            "type": "label", "text": text,
            "text_appearance": { "font_size": 20, "color": hex("#000000"), "alignment": "start" },
        });
        merged(label, extra.clone())
    };
    let in_button = |label: Value| {
        json!({
            "type": "label_button", "identifier": "go", "label": label, "button_click": ["dismiss"],
        })
    };
    let none = json!({});
    let auto = || json!("auto");
    for (name, view, height, expected) in [
        ("plain", words("", &none), auto(), 0.),
        ("background", words("", &blue), auto(), 0.),
        ("border", words("", &border), auto(), 6.),
        ("icon", words("", &icon), auto(), 20.),
        ("fixed", words("", &blue), json!(30), 30.),
        (
            "markdown",
            words("[](https://example.com)", &none),
            auto(),
            0.,
        ),
        ("space", words(" ", &none), auto(), 24.),
        ("line breaks", words("one\n\n", &none), auto(), 48.),
        ("button", in_button(words("", &none)), auto(), 24.),
        (
            "button with an icon",
            in_button(words("", &icon)),
            auto(),
            44.,
        ),
        ("fixed button", in_button(words("", &none)), json!(40), 40.),
    ] {
        let items = vec![
            sized(json!("100%"), height, view),
            sized(json!("100%"), json!(10), empty("#FF0000")),
        ];
        let mut scene = Scene::settled(cx, full(list("vertical", items)));
        let marks = scene.boxes("panel", 0xFF0000);
        assert_eq!(marks.len(), 1, "{name}");
        assert!((marks[0][1] - expected).abs() <= 0.5, "{name}: {marks:?}");
    }
}

/// As in the Web SDK, where a click in the middle puts the caret into the field.
#[gpui::test]
fn a_field_over_a_button_takes_the_press(cx: &mut TestAppContext) {
    let field = json!({
        "type": "text_input", "identifier": "field", "input_type": "text_multiline",
        "text_appearance": { "font_size": 16, "color": hex("#000000") },
    });
    let place = json!({ "position": { "horizontal": "center", "vertical": "center" } });
    let button = sized(json!(40), json!(20), button("go", json!({})));
    let field = sized(json!("auto"), json!("auto"), field);
    let items = [button, field].map(|item| merged(item, place.clone()));
    let stack = json!({ "type": "container", "items": items });
    let stack = sized(json!(260), json!("auto"), stack);
    let mut scene = Scene::open(cx, full(form(vec![list("vertical", vec![stack])])));
    let empty = scene.at("field").size.width;
    scene.click("field");
    scene.cx.simulate_input("words");
    scene.wait(0.2);
    let written = scene.at("field").size.width;
    assert!(written > empty, "{empty:?} wide before, {written:?} after");
}
