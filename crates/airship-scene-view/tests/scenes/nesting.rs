//! Views of automatic size in each other. The places are the ones that the Web SDK gives to the
//! same scenes, with the letters of the test font, which are 0.6 of the font size wide.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, layout};

const RED: u32 = 0xff0000;
const BLUE: u32 = 0x0000ff;

fn auto(view: Value) -> Value {
    sized(json!("auto"), json!("auto"), view)
}

fn filled(color: &str, view: Value) -> Value {
    merged(view, json!({ "background_color": hex(color) }))
}

fn block(width: Value, height: Value, color: &str) -> Value {
    sized(width, height, empty(color))
}

fn container(items: Vec<Value>) -> Value {
    json!({ "type": "container", "items": items })
}

fn at_start(item: Value) -> Value {
    let start = json!({ "horizontal": "start", "vertical": "top" });
    merged(item, json!({ "position": start }))
}

/// Where the red and the blue boxes are, for `item` at the start of a message of 300 by 200.
fn seen(cx: &mut TestAppContext, item: Value) -> [Vec<[f32; 4]>; 2] {
    let size = json!({ "size": { "width": 300, "height": 200 } });
    let scene = modal(size, json!({}), container(vec![at_start(item)]));
    let mut scene = Scene::settled(cx, layout(&scene));
    [RED, BLUE].map(|color| scene.boxes("panel", color))
}

#[track_caller]
fn assert_near(boxes: &[[f32; 4]], wanted: &[[f32; 4]]) {
    let near = |(a, b): (&[f32; 4], &[f32; 4])| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 0.5);
    let are_near = boxes.len() == wanted.len() && boxes.iter().zip(wanted).all(near);
    assert!(are_near, "{boxes:?}, not {wanted:?}");
}

/// A text of 126 counts with its words, though it is told to be as wide as the row. A container
/// whose own size is known gives a row of automatic width all of its room.
#[gpui::test]
fn a_row_of_automatic_width_ends_after_its_words(cx: &mut TestAppContext) {
    let words = filled("#0000FF", label("Some words here"));
    let row = list(
        "horizontal",
        vec![
            block(json!(80), json!(18), "#FF0000"),
            sized(json!("100%"), json!("auto"), words),
        ],
    );
    let [red, blue] = seen(cx, auto(container(vec![at_start(auto(row.clone()))])));
    assert_near(&red, &[[0., 0., 80., 18.]]);
    assert_near(&blue, &[[80., 0.5, 126., 17.]]);

    let [_, blue] = seen(cx, auto(row.clone()));
    assert_near(&blue, &[[80., 0.5, 220., 17.]]);

    let size = json!({ "width": "auto", "height": "auto" });
    let banner = banner(
        "bottom",
        json!({ "default_placement": { "size": size, "position": { "vertical": "bottom", "horizontal": "center" } } }),
        row,
    );
    let mut scene = Scene::settled(cx, layout(&banner));
    assert_eq!(f32::from(scene.at("panel").size.width), 206.);
}

/// The browser takes the room for a scroll bar only from what is as wide as the scroll area.
#[gpui::test]
fn a_scroll_area_of_automatic_size_is_as_wide_as_its_words(cx: &mut TestAppContext) {
    let words = button(
        "words",
        json!({ "label": label("Ok"), "background_color": hex("#0000FF") }),
    );
    let column = list(
        "vertical",
        vec![block(json!("100%"), json!(20), "#FF0000"), auto(words)],
    );
    let row = list("horizontal", vec![auto(column)]);
    let area = json!({ "type": "scroll_layout", "direction": "vertical", "view": row });
    let [red, blue] = seen(cx, auto(area));
    assert_near(&red, &[[0., 0., 41., 20.]]);
    assert_near(&blue, &[[0., 20., 41., 41.]]);
}

/// 45, 45 and 79 share the 79 that the margins leave of 90, each by its own size.
#[gpui::test]
fn parts_of_a_row_in_a_row_give_way_by_their_sizes(cx: &mut TestAppContext) {
    let long = merged(
        sized(json!("100%"), json!("auto"), label("Donaudampfschifffahrt")),
        json!({ "margin": { "start": 3, "end": 8 } }),
    );
    let inner = list(
        "horizontal",
        vec![
            block(json!("50%"), json!(26), "#FF0000"),
            sized(json!("50%"), json!("auto"), filled("#0000FF", label("Ok"))),
            long,
        ],
    );
    let row = list(
        "horizontal",
        vec![
            block(json!("100%"), json!(20), "#FFFFFF"),
            merged(
                sized(json!(90), json!("auto"), inner),
                json!({ "margin": { "start": 3, "end": 8 } }),
            ),
        ],
    );
    let [red, blue] = seen(cx, sized(json!("100%"), json!("auto"), row));
    let columns =
        |boxes: &[[f32; 4]]| -> Vec<_> { boxes.iter().map(|it| [it[0], it[2]]).collect() };
    assert_eq!(columns(&red), [[202., 21.]]);
    assert_eq!(columns(&blue), [[223., 21.]]);
}

/// Two boxes of 33.3 do not fill a column of 66.6, which counts as 67, and two of 11.1 do fill one
/// of 22.2, which counts as 22. Only a full column shows its text. With a button in the sum it is
/// full from more than one pixel over, so 57.3 fill 56.4, and 60.9 do not fill 60.
#[gpui::test]
fn a_column_is_full_by_its_height_in_whole_pixels(cx: &mut TestAppContext) {
    let button = auto(button("words", json!({ "label": label("Ok") })));
    let mut start_of_boxes = |first: Option<&Value>, height: f64, room: f64| {
        let block = block(json!("100%"), json!(height), "#FF0000");
        let words = sized(json!("100%"), json!("auto"), label("Some words"));
        let items = vec![words, first.unwrap_or(&block).clone(), block];
        let [red, _] = seen(
            cx,
            sized(json!("100%"), json!(room), list("vertical", items)),
        );
        red[0][1]
    };
    assert_eq!(start_of_boxes(None, 33.3, 66.6), 0.);
    assert_eq!(start_of_boxes(None, 33.4, 66.6), 0.);
    assert_eq!(start_of_boxes(None, 33.5, 66.6), 17.);
    assert_eq!(start_of_boxes(None, 11.1, 22.2), 17.);
    assert_eq!(start_of_boxes(Some(&button), 33.9, 57.4), 24.);
    assert_eq!(start_of_boxes(Some(&button), 33., 56.4), 24.);
    assert_eq!(start_of_boxes(Some(&button), 33.3, 56.4), 41.);
    assert_eq!(start_of_boxes(Some(&button), 34.4, 57.4), 41.);
    assert_eq!(start_of_boxes(Some(&button), 36.9, 60.), 24.);
}

/// The Web SDK keeps words in one row where the height in points has no room for two, here of
/// 5.6 each, though the row ends behind the edge of what is around it.
#[gpui::test]
fn words_in_a_low_box_stay_in_one_row(cx: &mut TestAppContext) {
    let mut width_in = |height: Value| {
        let text = "Some words that go on for longer";
        let mut words = label(text);
        words["text_appearance"]["line_height_multiplier"] = json!(0.4);
        let area = container(vec![at_start(sized(json!("auto"), height, words))]);
        let size = json!({ "size": { "width": 150, "height": 100 } });
        let mut scene = Scene::settled(cx, layout(&modal(size, json!({}), area)));
        f32::from(scene.at(text).size.width).round()
    };
    assert_eq!(width_in(json!(10)), 269.);
    assert_eq!(width_in(json!(40)), 150.);
}

/// What is in a button too low for it keeps its height and starts at the top. The column cuts it.
#[gpui::test]
fn the_view_in_a_button_that_gives_way_keeps_its_height(cx: &mut TestAppContext) {
    let button = |id: &str| {
        let words = json!({ "horizontal": "center", "vertical": "center" });
        let words = merged(auto(label("Some words")), json!({ "position": words }));
        auto(json!({
            "type": "button_layout",
            "identifier": id,
            "view": filled("#0000FF", container(vec![words])),
        }))
    };
    let column = list("vertical", vec![button("one"), button("two")]);
    let [_, blue] = seen(cx, sized(json!(100), json!(20), column));
    assert_near(&blue, &[[8., 0., 84., 17.], [8., 10., 84., 10.]]);
}

/// A button in the corner makes the message no lower than what lies under it.
#[gpui::test]
fn a_message_under_a_close_button_is_as_high_as_its_content(cx: &mut TestAppContext) {
    let close = json!({
        "type": "image_button", "identifier": "close", "button_click": ["dismiss"],
        "image": { "type": "icon", "icon": "close", "color": hex("#000000"), "scale": 0.4 },
    });
    let mut high = |lines: usize| {
        let text = vec!["row"; lines].join("\n");
        let inner = list(
            "vertical",
            vec![
                block(json!("100%"), json!(120), "#FF0000"),
                sized(json!("100%"), json!("auto"), label(&text)),
            ],
        );
        let area = json!({ "type": "scroll_layout", "direction": "vertical", "view": inner });
        let column = list(
            "vertical",
            vec![
                sized(json!("100%"), json!("100%"), area),
                block(json!("100%"), json!(50), "#0000FF"),
            ],
        );
        let corner = json!({ "position": { "horizontal": "end", "vertical": "top" } });
        let view = container(vec![
            at_start(sized(json!("100%"), json!("100%"), column)),
            merged(sized(json!(40), json!(40), close.clone()), corner),
        ]);
        let size = json!({ "size": { "width": "90%", "height": "auto" } });
        let mut scene = Scene::open(cx, layout(&modal(size, json!({}), view)));
        scene.resize_window(480., 640.);
        scene.wait(0.5);
        let high = f32::from(scene.at("panel").size.height);
        let below = scene.boxes("panel", BLUE);
        assert_near(&below, &[[0., high - 50., 432., 50.]]);
        high
    };
    let low = high(4);
    assert!((low - 237.2).abs() <= 0.5, "120, 67.2 and 50, not {low}");
    assert_eq!(high(60), 640.);
}

/// What scrolls is as high as its content, and the rest goes to the lower edge.
#[gpui::test]
fn a_low_column_of_automatic_height_fills_the_window(cx: &mut TestAppContext) {
    let inner = list(
        "vertical",
        vec![block(json!("100%"), json!(120), "#FF0000")],
    );
    let area = json!({ "type": "scroll_layout", "direction": "vertical", "view": inner });
    let column = list(
        "vertical",
        vec![
            sized(json!("100%"), json!("100%"), filled("#FF0000", area)),
            block(json!("100%"), json!(50), "#0000FF"),
        ],
    );
    let [red, blue] = seen(cx, sized(json!("90%"), json!("auto"), column));
    assert_near(&red, &[[0., 0., 270., 120.]]);
    assert_near(&blue, &[[0., 150., 270., 50.]]);
}

/// A column without a length of its own is no flex box on the web, where a height counts for
/// nothing but the words in it.
#[gpui::test]
fn words_in_a_column_without_lengths_are_as_high_as_their_rows(cx: &mut TestAppContext) {
    let words = label("Some words here");
    let button = button("words", json!({ "label": words.clone() }));
    for low in [words, button] {
        let column = list(
            "vertical",
            vec![
                sized(json!("auto"), json!(24), filled("#FF0000", low)),
                auto(filled("#0000FF", label("Ok"))),
            ],
        );
        let row = list("horizontal", vec![auto(column)]);
        let [red, blue] = seen(cx, sized(json!(110), json!("auto"), row));
        assert_near(&red, &[[0., 0., 110., 33.6]]);
        assert_near(&blue, &[[46.6, 33.6, 16.8, 16.8]]);
    }
}

/// Only the larger one of two margins counts between items of a column that is no flex box.
#[gpui::test]
fn margins_meet_in_a_column_without_lengths(cx: &mut TestAppContext) {
    let word = |color, margin| {
        let margin = json!({ "margin": margin });
        merged(auto(filled(color, label("Ok"))), margin)
    };
    let column = list(
        "vertical",
        vec![
            word("#FF0000", json!({ "top": 3, "bottom": 8 })),
            word("#0000FF", json!({ "top": 3, "bottom": 5 })),
            word("#FF0000", json!({})),
        ],
    );
    let row = list("horizontal", vec![auto(column)]);
    let [red, blue] = seen(cx, sized(json!(110), json!("auto"), row));
    assert_near(&red, &[[0., 3., 16.8, 16.8], [0., 49.6, 16.8, 16.8]]);
    assert_near(&blue, &[[0., 27.8, 16.8, 16.8]]);
}

fn columns(items: Vec<Value>) -> Value {
    let gap = json!({ "type": "fixed", "space": 4 });
    let columns = json!({ "type": "fixed", "count": 2 });
    let config = json!({ "columns": columns, "column_spacing": gap });
    json!({ "type": "grid_layout", "config": config, "items": items })
}

/// Edge shows nothing of an item of 90 in a grid of 2, which has no room for two columns and what is
/// between them. In one of 40 each has 18.
#[gpui::test]
fn an_item_is_no_wider_than_its_column(cx: &mut TestAppContext) {
    let item = || block(json!(90), json!(10), "#FF0000");
    let plain = columns(vec![item()]);
    let headed = merged(
        plain.clone(),
        json!({ "header": block(json!(0), json!(0), "#00FF00") }),
    );
    for grid in [plain, headed] {
        for (wide, seen_wide) in [(2, vec![]), (40, vec![18.])] {
            let [red, _] = seen(cx, sized(json!(wide), json!("auto"), grid.clone()));
            let red: Vec<f32> = red.iter().map(|it| it[2]).collect();
            assert_eq!(red, seen_wide, "in a grid {wide} wide");
        }
    }
}

/// Such a grid is as wide as the nearest box whose width is known, here the message.
#[gpui::test]
fn a_grid_in_a_box_of_unknown_width_is_as_wide_as_the_message(cx: &mut TestAppContext) {
    let grid = || {
        columns(vec![
            auto(filled("#FF0000", label("Ok"))),
            auto(filled("#0000FF", label("Ok"))),
        ])
    };
    let whole = |view| sized(json!("100%"), json!("auto"), view);
    let part = list(
        "horizontal",
        vec![whole(container(vec![at_start(whole(grid()))]))],
    );
    let button = json!({ "type": "button_layout", "identifier": "grid", "view": grid() });
    let button = list("horizontal", vec![auto(button)]);
    for view in [auto(part), whole(button)] {
        let [red, blue] = seen(cx, view);
        assert_near(&red, &[[65.6, 0., 16.8, 16.8]]);
        assert_near(&blue, &[[217.6, 0., 16.8, 16.8]]);
    }
}

/// The words want many rows, but the grid around them is told to be 24 high.
#[gpui::test]
fn a_part_keeps_the_height_that_its_grid_is_told(cx: &mut TestAppContext) {
    let words = || label("A much longer line of words that surely has to wrap in here");
    let grid = columns(vec![
        sized(json!(90), json!("auto"), words()),
        sized(json!(90), json!(24), words()),
    ]);
    let grid = sized(json!("auto"), json!(24), grid);
    let part = filled("#FF0000", container(vec![at_start(grid)]));
    let column = list("vertical", vec![sized(json!("50%"), json!("auto"), part)]);
    let [red, _] = seen(cx, sized(json!(150), json!("auto"), column));
    assert_near(&red, &[[37.5, 0., 75., 24.]]);
}

/// The inner column keeps its borders, the least height of the button and the room between its
/// items, 36 in all. The rows of the button and the text under it add nothing.
#[gpui::test]
fn a_low_column_keeps_a_button_and_the_room_after_it(cx: &mut TestAppContext) {
    let text = "A much longer line of words that surely has to wrap in here";
    let button = button("words", json!({ "label": label(text) }));
    let border = json!({ "border": { "stroke_width": 4, "stroke_color": hex("#000000") } });
    let mut inner = list(
        "vertical",
        vec![
            sized(json!(90), json!("auto"), button),
            auto(label("Some more words here")),
        ],
    );
    inner["spacing"] = json!(4);
    let inner = sized(
        json!(90),
        json!("auto"),
        merged(filled("#FF0000", inner), border),
    );
    let after = block(json!(40), json!(40), "#0000FF");
    let outer = list("vertical", vec![inner, after]);
    let [_, blue] = seen(cx, sized(json!("auto"), json!(60), outer));
    assert_eq!(blue[0][1], 36.);
}

/// The column in the row has only a part in it, so it has no width of its own that the whole part
/// next to it could leave room for. The row keeps its margin then and is 292 wide.
#[gpui::test]
fn a_box_of_parts_is_no_rest_of_a_row(cx: &mut TestAppContext) {
    let words = label("A much longer line of words that surely has to wrap in here");
    let part = list(
        "horizontal",
        vec![sized(json!("50%"), json!("auto"), label("Some words"))],
    );
    let whole = sized(
        json!("100%"),
        json!(24),
        container(vec![at_start(auto(words))]),
    );
    let row = list("horizontal", vec![auto(part), whole]);
    let margin = json!({ "margin": { "end": 8 } });
    let row = merged(auto(filled("#FF0000", row)), margin);
    let column = list("vertical", vec![row]);
    let [red, _] = seen(cx, sized(json!("100%"), json!("auto"), column));
    assert_eq!((red[0][0], red[0][2]), (0., 292.));
}

/// The words are wider than the message, but the block alone says how wide the column is.
#[gpui::test]
fn a_part_of_a_column_adds_nothing_to_its_width(cx: &mut TestAppContext) {
    let words = label("A much longer line of words that surely has to wrap in here");
    let part = sized(json!("90%"), json!("auto"), filled("#0000FF", words));
    let column = list(
        "vertical",
        vec![block(json!(100), json!(10), "#FF0000"), part],
    );
    let [red, blue] = seen(cx, auto(column));
    assert_eq!((red[0][2], blue[0][2]), (100., 90.));
}

/// The word in the row has 17 and margins of 6, and that is half of the row.
#[gpui::test]
fn a_row_that_is_a_part_of_a_column_is_as_wide_as_its_words_need(cx: &mut TestAppContext) {
    let margins = json!({ "margin": { "start": 3, "end": 3 } });
    let word = merged(auto(label("Ok")), margins);
    let rest = block(json!("50%"), json!(18), "#0000FF");
    let row = filled("#FF0000", list("horizontal", vec![word, rest]));
    let row = sized(json!("50%"), json!("auto"), row);
    let column = list(
        "vertical",
        vec![block(json!(134), json!(10), "#00FF00"), row],
    );
    let [red, blue] = seen(cx, auto(column));
    assert_near(&red, &[[43.9, 10., 46.2, 18.]]);
    assert_near(&blue, &[[67., 10., 23.1, 18.]]);
}
