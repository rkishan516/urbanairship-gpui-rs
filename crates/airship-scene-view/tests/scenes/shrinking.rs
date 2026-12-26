//! How the items of rows and columns share the room that they have, and give way when there is too
//! little. The numbers were measured in the Web SDK, in a window of 480 by 640.

use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

const RED: u32 = 0xFF0000;

fn scene(cx: &mut TestAppContext, view: Value) -> Scene<'_> {
    let mut scene = Scene::open(cx, full(view));
    scene.resize_window(480., 640.);
    scene.wait(0.5);
    scene
}

/// The top and the bottom of what shows of each red box in a column that fills the window.
fn down(cx: &mut TestAppContext, items: Vec<Value>) -> Vec<[f32; 2]> {
    let boxes = scene(cx, list("vertical", items)).boxes("panel", RED);
    boxes.iter().map(|it| [it[1], it[1] + it[3]]).collect()
}

/// The left and the right of what shows of each red box in a row that fills the window.
fn across(cx: &mut TestAppContext, items: Vec<Value>) -> Vec<[f32; 2]> {
    let boxes = scene(cx, list("horizontal", items)).boxes("panel", RED);
    boxes.iter().map(|it| [it[0], it[0] + it[2]]).collect()
}

fn block(height: Value, color: &str) -> Value {
    sized(json!("100%"), height, empty(color))
}

fn hugged(view: Value) -> Value {
    sized(json!("100%"), json!("auto"), view)
}

fn red(view: Value) -> Value {
    merged(view, json!({ "background_color": hex("#FF0000") }))
}

fn rows(count: usize) -> String {
    vec!["One row of words"; count].join("\n")
}

#[gpui::test]
fn fixed_heights_stay_and_the_rest_is_cut(cx: &mut TestAppContext) {
    let items = vec![block(json!(400), "#0000FF"), block(json!(400), "#FF0000")];
    assert_eq!(down(cx, items), [[400., 640.]]);
}

/// 60 rows of 16.8 share 640.
#[gpui::test]
fn texts_in_a_column_give_way_together(cx: &mut TestAppContext) {
    let mut items = vec![hugged(label(&rows(1))); 60];
    items[1] = hugged(red(label(&rows(1))));
    items[59] = items[1].clone();
    assert_eq!(down(cx, items), [[10.5, 21.5], [629.5, 640.]]);
}

/// 50% of 640 becomes 48.81, and nothing else gives way.
#[gpui::test]
fn a_part_of_the_height_gives_way_first(cx: &mut TestAppContext) {
    let items = vec![
        block(json!(200), "#0000FF"),
        hugged(label(&rows(2))),
        block(json!(300), "#0000FF"),
        hugged(button("go", json!({}))),
        block(json!("50%"), "#FF0000"),
        hugged(label(&rows(1))),
    ];
    assert_eq!(down(cx, items), [[574.5, 623.]]);
}

/// The text of 336 has 192 left, because the gap of 8 and four margins of 10 stay.
#[gpui::test]
fn gaps_and_margins_stay(cx: &mut TestAppContext) {
    let margin = json!({ "margin": { "top": 10, "bottom": 10 } });
    let items = vec![
        merged(block(json!(400), "#0000FF"), margin.clone()),
        merged(hugged(red(label(&rows(20)))), margin),
    ];
    let column = merged(list("vertical", items), json!({ "spacing": 8 }));
    let boxes = scene(cx, column).boxes("panel", RED);
    assert_eq!(boxes, [[0., 438., 480., 192.]]);
}

/// 20 rows in a column of their own take 10.91 each beside a box of 400 and a text of two rows.
#[gpui::test]
fn a_column_in_a_column_passes_the_lack_of_room_on(cx: &mut TestAppContext) {
    let mut inner = vec![hugged(label(&rows(1))); 20];
    inner[19] = hugged(red(label(&rows(1))));
    let place = json!({ "position": { "horizontal": "center", "vertical": "center" } });
    let stack = json!({
        "type": "container",
        "items": [merged(hugged(label(&rows(2))), place)],
    });
    let items = vec![
        block(json!(400), "#0000FF"),
        hugged(list("vertical", inner)),
        hugged(stack),
    ];
    assert_eq!(down(cx, items), [[607.5, 618.]]);
}

/// The last box starts at 539.8. What scrolls gave way.
#[gpui::test]
fn nothing_gives_way_in_a_scroll_area(cx: &mut TestAppContext) {
    let mut inner = vec![hugged(label(&rows(1))); 60];
    inner[1] = hugged(red(label(&rows(1))));
    let items = vec![
        block(json!(100), "#0000FF"),
        hugged(scrolling(list("vertical", inner))),
        block(json!(140.8), "#FF0000"),
    ];
    assert_eq!(down(cx, items), [[117., 133.5], [499., 640.]]);
}

fn scrolling(view: Value) -> Value {
    json!({ "type": "scroll_layout", "direction": "vertical", "view": view })
}

/// A text of 168 and a box of 40.8 leave 431 for 60 rows that scroll.
#[gpui::test]
fn what_scrolls_gives_way_before_a_text(cx: &mut TestAppContext) {
    let items = vec![
        hugged(red(label(&rows(10)))),
        hugged(scrolling(label(&rows(60)))),
        block(json!(40.8), "#FF0000"),
    ];
    assert_eq!(down(cx, items), [[0., 168.], [599., 640.]]);
}

/// The texts are 33.6 and 50.4 high, wherever the scroll area is.
#[gpui::test]
fn what_scrolls_inside_other_views_gives_way_before_a_text(cx: &mut TestAppContext) {
    let inner = vec![
        hugged(red(label(&rows(3)))),
        hugged(scrolling(label(&rows(60)))),
    ];
    let stack = json!({ "type": "container", "items": [
        merged(hugged(list("vertical", inner)), json!({ "position": {
            "horizontal": "center", "vertical": "center",
        } })),
    ] });
    let items = vec![
        hugged(red(label(&rows(2)))),
        hugged(stack),
        block(json!(50), "#FF0000"),
    ];
    assert_eq!(down(cx, items), [[0., 33.5], [33.5, 84.], [590., 640.]]);
}

/// 50% of 640 becomes 0.4, as what scrolls takes whole numbers: 606 of the 606.4 that are left.
#[gpui::test]
fn a_part_of_the_height_gives_way_before_what_scrolls(cx: &mut TestAppContext) {
    let items = vec![
        hugged(red(label(&rows(2)))),
        hugged(scrolling(label(&rows(60)))),
        block(json!("50%"), "#FF0000"),
    ];
    assert_eq!(down(cx, items), [[0., 33.5], [639.5, 640.]]);
}

/// 60 rows of 16.8 are 1007.8 high, as a browser counts in 64ths. The message starts on a whole
/// pixel here, a tenth higher than in the browser, where the row is 17 high.
#[gpui::test]
fn a_message_as_high_as_its_texts_grows_past_the_window(cx: &mut TestAppContext) {
    let mut items = vec![hugged(label(&rows(1))); 60];
    items[30] = hugged(red(label(&rows(1))));
    let size = json!({ "size": { "width": "100%", "height": "auto" } });
    let layout = modal(size, json!({}), list("vertical", items));
    let mut scene = Scene::open(cx, crate::support::layout(&layout));
    scene.resize_window(480., 640.);
    scene.wait(0.5);
    let boxes = scene.boxes("panel", RED);
    assert_eq!(boxes, [[0., 504., 480., 16.5]]);
}

#[gpui::test]
fn a_part_of_the_width_gives_way_first(cx: &mut TestAppContext) {
    let items = vec![
        sized(json!("50%"), json!(40), empty("#0000FF")),
        sized(json!(200), json!(40), empty("#FF0000")),
        sized(json!(270), json!(40), empty("#0000FF")),
    ];
    assert_eq!(across(cx, items), [[10., 210.]]);
}

/// The longest word of the label and the longest word of the button have to fit.
#[gpui::test]
fn texts_in_a_row_wrap_down_to_their_longest_word(cx: &mut TestAppContext) {
    let auto = |view| sized(json!("auto"), json!("auto"), view);
    let press = |words: &str| {
        red(merged(
            button("press", json!({})),
            json!({ "label": label(words) }),
        ))
    };
    let own = |cx: &mut TestAppContext, view: Value| {
        let mut scene = scene(cx, list("horizontal", vec![auto(view)]));
        let shown = scene.boxes("panel", RED);
        px(shown[0][2])
    };
    let word = own(cx, red(label("Afternoon")));
    let word_button = own(cx, press("Afternoon"));
    let items = vec![
        sized(json!(260), json!(40), empty("#0000FF")),
        auto(red(label("Good Afternoon to you all of the world"))),
        auto(press("Good Afternoon to you all of the world")),
        sized(json!(40), json!(40), empty("#0000FF")),
    ];
    let shown = across(cx, items);
    assert_eq!(shown.len(), 2, "{shown:?}");
    assert_eq!([shown[0][0], shown[1][0]], [260., shown[0][1]]);
    for (shown, word) in shown.iter().zip([word, word_button]) {
        let width = px(shown[1] - shown[0]);
        assert!(width >= word - px(0.5), "{width} is less than {word}");
    }
}

fn hugging(view: Value) -> Value {
    sized(json!("auto"), json!("auto"), view)
}

fn score(end: i64) -> Value {
    let look = json!({ "shapes": [], "text_appearance": { "font_size": 12 } });
    json!({
        "type": "score", "identifier": "rating",
        "style": {
            "type": "number_range", "start": 0, "end": end, "spacing": 2,
            "bindings": { "selected": look, "unselected": look },
        },
    })
}

const LONG: &str = "Rate the visit to the shop that you made on the first day of this week";

const LONGER: &str = "Rate the visit to the shop that you made on the first day of this week, \
    and then the visit to the shop that you made on the last day of the week before it";

/// In a row where all are as wide as their content, each gets the same, and what one does not
/// need goes to the others.
#[gpui::test]
fn items_without_a_width_share_the_row(cx: &mut TestAppContext) {
    let items = [LONG, LONGER].map(|words| hugging(label(words)));
    let mut scene = scene(cx, list("horizontal", items.to_vec()));
    let found = [LONG, LONGER].map(|words| scene.at(words));
    let found = found.map(|it| [it.left(), it.right()].map(f32::from));
    assert_eq!(found, [[0., 240.], [240., 480.]]);
}

#[gpui::test]
fn a_score_takes_the_room_that_a_label_leaves(cx: &mut TestAppContext) {
    for (end, last) in [(2, "score-2"), (10, "score-10")] {
        let items = vec![hugging(label("Rate it")), hugging(score(end))];
        let mut scene = scene(cx, list("horizontal", items));
        let (label, score) = (scene.at("Rate it"), scene.at("rating"));
        assert!(
            label.left() == px(0.) && label.size.width < px(80.) && label.size.height < px(20.),
            "{label:?}"
        );
        assert_eq!([score.left(), score.right()], [label.right(), px(480.)]);
        let middle = (scene.at("score-0").left() + scene.at(last).right()) / 2.;
        assert!((middle - score.center().x).abs() <= px(0.5), "{middle}");
    }
}

#[gpui::test]
fn a_score_takes_the_room_between_fixed_widths(cx: &mut TestAppContext) {
    let block = || sized(json!(100), json!(30), empty("#0000FF"));
    let items = vec![block(), hugging(score(2)), block()];
    let score = scene(cx, list("horizontal", items)).at("rating");
    assert_eq!([score.left(), score.right()], [px(100.), px(380.)]);
}

#[gpui::test]
fn items_that_share_a_row_stand_where_they_say(cx: &mut TestAppContext) {
    let high = sized(json!("auto"), json!(100), label("High"));
    let mut row = list("horizontal", vec![high, hugging(label("Low"))]);
    row["items"][1]["position"] = json!({ "horizontal": "center", "vertical": "bottom" });
    let items = vec![hugged(row)];
    let mut scene = scene(cx, list("vertical", items));
    assert_eq!(scene.at("Low").bottom(), scene.at("High").bottom());
}

/// The web view shows the short label in one row, although the long one lacks room.
#[gpui::test]
fn a_short_label_beside_a_long_one_stays_in_one_row(cx: &mut TestAppContext) {
    let items = [LONGER, "right side"].map(|words| hugging(label(words)));
    let mut scene = scene(cx, list("horizontal", items.to_vec()));
    let height = scene.at("right side").size.height;
    assert!(height < px(20.), "{height}");
}

/// Two views of a kind stand over a label of 20 in a column of 30. The numbers are where that
/// label begins. What gives way to nothing leaves it at 10.
#[gpui::test]
fn what_holds_a_control_keeps_the_room_for_it_in_a_low_column(cx: &mut TestAppContext) {
    let block = || sized(json!(30), json!(30), empty("#0000FF"));
    let words = || hugging(label("Words"));
    let press = || hugging(button("press", json!({ "label": label("Go") })));
    let field = || {
        let looks = json!({ "text_appearance": { "font_size": 14 } });
        hugged(text_input("name", "text", looks))
    };
    let column = |items| list("vertical", items);
    let row = |items| list("horizontal", items);
    let middle = json!({ "position": { "horizontal": "center", "vertical": "center" } });
    let stack = |items: Vec<Value>| {
        let items = items.into_iter().map(|item| merged(item, middle.clone()));
        json!({ "type": "container", "items": items.collect::<Vec<_>>() })
    };
    let kinds = [
        ("a text", words(), 10.),
        ("a button", press(), 48.),
        ("a field", field(), 20.),
        ("a stack of a box", hugging(stack(vec![block()])), 60.),
        ("a stack of a button", hugging(stack(vec![press()])), 48.),
        ("a stack of a text", hugging(stack(vec![words()])), 10.),
        (
            "a row with a box",
            hugging(row(vec![words(), block()])),
            60.,
        ),
        ("a row of a text", hugging(row(vec![words()])), 10.),
        ("texts", hugging(column(vec![words(), words()])), 10.),
        ("one box", hugging(column(vec![block()])), 10.),
        ("boxes", hugging(column(vec![block(), block()])), 120.),
        ("buttons", hugging(column(vec![press(), press()])), 96.),
        (
            "text, button",
            hugging(column(vec![words(), press()])),
            81.6,
        ),
        ("button, text", hugging(column(vec![press(), words()])), 48.),
        (
            "a list, button",
            hugging(column(vec![hugging(scrolling(label(&rows(9)))), press()])),
            48.,
        ),
    ];
    let mut wrong = Vec::new();
    for (name, view, begins) in kinds {
        let end = sized(json!(50), json!(20), label("end"));
        let low = sized(json!(200), json!(30), column(vec![view.clone(), view, end]));
        let top = f32::from(scene(cx, column(vec![low])).at("end").top());
        if (top - begins).abs() > 1. {
            wrong.push(format!("{name}: {top}, not {begins}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A button under a text, with a long label, in a column of 90 that is itself in a low column.
#[gpui::test]
fn a_long_button_in_a_low_column_is_no_wider_than_its_column(cx: &mut TestAppContext) {
    let words = label("several words that take some rows");
    let press = button("press", json!({ "label": words }));
    let press = sized(json!("100%"), json!("auto"), press);
    let inner = list("vertical", vec![hugging(label("Words")), press]);
    let inner = sized(json!(90), json!("auto"), inner);
    let end = sized(json!(50), json!(20), label("end"));
    let low = sized(json!(200), json!(30), list("vertical", vec![inner, end]));
    let mut scene = scene(cx, list("vertical", vec![low]));
    assert_eq!(scene.at("press").size.width, px(90.));
}

/// The first button does not get lower than 24, so nothing of it lies over the one below.
#[gpui::test]
fn a_press_in_a_column_that_is_too_low_is_for_one_button(cx: &mut TestAppContext) {
    let margin = json!({ "margin": { "top": 4, "bottom": 4 } });
    let first = merged(hugged(button("first", json!({}))), margin);
    let second =
        json!({ "type": "button_layout", "identifier": "second", "view": empty("#FF0000") });
    let second = sized(json!("100%"), json!(20), second);
    let column = list("vertical", vec![first, second]);
    let low = sized(json!("100%"), json!(40), column);
    let mut scene = scene(cx, list("vertical", vec![low]));
    let mut taps = Vec::new();
    for y in 0..40 {
        scene.reports();
        scene.click_at(point(px(240.), px(y as f32 + 0.5)));
        let reports = scene.reports().into_iter();
        taps.push(reports.filter(|it| it[0] == "in_app_button_tap").count());
    }
    assert!(taps.contains(&1));
    assert!(taps.iter().all(|taps| *taps <= 1), "{taps:?}");
}

/// A text has nothing left once boxes of fixed height fill the column. Then it shows in full, but
/// no higher than the column.
#[gpui::test]
fn a_text_that_has_no_room_left_shows_in_full(cx: &mut TestAppContext) {
    let red_height = |scene: &mut Scene<'_>| {
        let boxes = scene.boxes("panel", RED);
        boxes.iter().map(|it| it[3]).collect::<Vec<_>>()
    };
    let text = |count| hugged(red(label(&rows(count))));
    for (room, count, expected) in [
        (json!(30), 1, 16.8),
        (json!(30), 4, 30.),
        (json!(41), 4, 1.),
        (json!("5%"), 1, 16.8),
        (json!("10%"), 4, 24.),
    ] {
        let column = list("vertical", vec![text(count), block(json!(40), "#0000FF")]);
        let low = sized(json!("100%"), room.clone(), column);
        let stack = json!({ "type": "container", "items": [merged(low, json!({
            "position": { "horizontal": "start", "vertical": "top" },
        }))] });
        let shown = red_height(&mut scene(cx, stack));
        assert!(
            shown.len() == 1 && (shown[0] - expected).abs() <= 0.5,
            "{count} rows in {room}: {shown:?}, not {expected}"
        );
    }
}

/// The margins alone fill these columns, so the texts show in full. The margins do not count for
/// what is no higher than the column.
#[gpui::test]
fn a_text_between_margins_that_fill_the_column_shows_in_full(cx: &mut TestAppContext) {
    for (room, count, margin, expected) in [(40, 1, 14, 16.8), (20, 2, 6, 20.), (20, 1, 10, 16.8)] {
        for width in ["100%", "auto"] {
            let text = |text: &str| {
                let text = sized(json!(width), json!("auto"), label(text));
                merged(
                    text,
                    json!({ "margin": { "top": margin, "bottom": margin } }),
                )
            };
            let first: &'static str = rows(count).leak();
            let second: &'static str = first.replace("One", "Another").leak();
            let column = list("vertical", vec![text(first), text(second)]);
            let low = sized(json!(300), json!(room), column);
            let mut scene = scene(cx, list("vertical", vec![low]));
            let shown = [first, second].map(|text| scene.at(text));
            let step = expected + 2. * margin as f32;
            for (text, top) in shown.iter().zip([margin as f32, margin as f32 + step]) {
                let is_there = (text.top().as_f32() - top).abs() <= 0.6;
                let is_as_high = (text.size.height.as_f32() - expected).abs() <= 0.6;
                assert!(
                    is_there && is_as_high,
                    "{count} rows between {margin} in {room}: {shown:?}, not {expected} at {top}"
                );
            }
        }
    }
}

/// The fixed heights fill these columns to the pixel. The Web SDK then shows the text in full,
/// unless something of `auto` height keeps a part of its own, here the button.
#[gpui::test]
fn a_text_gives_way_to_a_button_that_just_fits(cx: &mut TestAppContext) {
    let fixed = |height: u32| sized(json!("100%"), json!(height), empty("#FFFFFF"));
    let go = || sized(json!("100%"), json!("auto"), button("go", json!({})));
    let around = || {
        let column = list("vertical", vec![fixed(24)]);
        sized(json!("100%"), json!("auto"), column)
    };
    for (what, items, expected) in [
        ("fixed heights", vec![fixed(24), fixed(36)], 16.8),
        ("a button", vec![go(), fixed(36)], 0.),
        ("a button one pixel over", vec![go(), fixed(37)], 0.),
        ("a button that does not fit", vec![go(), fixed(38)], 16.8),
        ("a column", vec![around(), fixed(36)], 0.),
    ] {
        let text = sized(json!("100%"), json!("auto"), label("One"));
        let items = [vec![text], items].concat();
        let low = sized(json!(300), json!(60), list("vertical", items));
        let mut scene = scene(cx, list("vertical", vec![low]));
        let height = scene.at("One").size.height.as_f32();
        let is_as_high = (height - expected).abs() <= 0.6;
        assert!(is_as_high, "beside {what}: {height}, not {expected}");
    }
}

/// Each gives way by a part of its whole height, the padding of the buttons included, until the
/// buttons are down to their padding. The Web SDK shows a text of 22 above buttons of 24.
#[gpui::test]
fn a_text_and_buttons_give_way_in_proportion_to_their_heights(cx: &mut TestAppContext) {
    let mut high = |room: f64| {
        let items = vec![
            hugged(red(label(&rows(4)))),
            hugged(button("up", json!({}))),
            hugged(button("down", json!({}))),
        ];
        let column = sized(json!(300), json!(room), list("vertical", items));
        let boxes = scene(cx, list("vertical", vec![column])).boxes("panel", RED);
        boxes.iter().map(|it| it[3]).collect::<Vec<_>>()
    };
    assert_eq!(high(70.), [22.]);
    // 148.8 has to become 100, of which the text is 67.2.
    assert_eq!(high(100.), [45.]);
}

/// A label button in a container keeps its padding at the sides also where its width is a part of
/// the container, so 6 of its 30 are left for the text. In a column the text has all of the 30.
#[gpui::test]
fn a_label_button_of_partial_width_keeps_its_padding_in_a_container(cx: &mut TestAppContext) {
    let go = |width: Value| {
        let label = json!({ "label": label("Aa Bb") });
        sized(width, json!("auto"), button("go", label))
    };
    let placed = |item: Value| {
        merged(
            item,
            json!({ "position": { "horizontal": "center", "vertical": "center" } }),
        )
    };
    let stack = |width| json!({ "type": "container", "items": [placed(go(width))] });
    let mut high = |view: Value| {
        let view = sized(json!(60), json!(200), view);
        let mut scene = scene(cx, list("vertical", vec![view]));
        let place = scene.at("go");
        [place.size.width, place.size.height].map(f32::from)
    };
    for (view, width, height) in [
        (stack(json!("50%")), 30., 24. + 4. * 16.8),
        (stack(json!("100%")), 60., 24. + 2. * 16.8),
        (stack(json!(40)), 40., 24. + 2. * 16.8),
        (
            list("vertical", vec![go(json!("50%"))]),
            30.,
            24. + 2. * 16.8,
        ),
    ] {
        let shown = high(view);
        assert!(
            (shown[0] - width).abs() <= 1. && (shown[1] - height).abs() <= 1.,
            "{shown:?}, not {width} by {height}"
        );
    }
}

/// A label button in a column in a column that is too low has room for its padding only, but shows
/// in full from there down. The next one lies over it and takes the press.
#[gpui::test]
fn label_buttons_in_a_nested_low_column_lie_over_each_other(cx: &mut TestAppContext) {
    let items = ["up", "down"].map(|it| hugged(button(it, json!({}))));
    let nested = hugged(list("vertical", items.to_vec()));
    let column = sized(json!(200), json!(30), list("vertical", vec![nested]));
    let mut scene = scene(cx, list("vertical", vec![column]));
    let [up, down] = ["up", "down"].map(|it| scene.at(it));
    let close = |it: gpui::Pixels, expected: f32| (f32::from(it) - expected).abs() <= 1.;
    assert!(close(down.top() - up.top(), 24.), "{up:?} {down:?}");
    for place in [up, down] {
        assert!(close(place.size.height, 40.8), "{place:?}");
    }
    scene.click_at(point(up.center().x, up.top() + px(27.)));
    let reports = scene.reports().into_iter();
    let taps: Vec<_> = reports
        .filter(|it| it[0] == "in_app_button_tap")
        .map(|it| it[1]["button_identifier"].clone())
        .collect();
    assert_eq!(taps, ["down"]);
}

/// Where the width of that column comes from its items, its buttons give way.
#[gpui::test]
fn label_buttons_in_a_nested_low_column_of_automatic_width_shrink(cx: &mut TestAppContext) {
    let items = ["up", "down"].map(|it| hugged(button(it, json!({}))));
    let nested = json!({
        "size": { "width": "auto", "height": "auto" },
        "view": list("vertical", items.to_vec()),
    });
    let column = sized(json!(200), json!(30), list("vertical", vec![nested]));
    let mut scene = scene(cx, list("vertical", vec![column]));
    for it in ["up", "down"] {
        let place = scene.at(it);
        assert!(
            (f32::from(place.size.height) - 24.).abs() <= 1.,
            "{place:?}"
        );
    }
}

/// The row gets the 30 that the box leaves of 70. The buttons in it are higher. One without a place
/// is centred, like in a row with room.
#[gpui::test]
fn items_too_high_for_a_low_row_go_past_the_edges_that_they_are_not_placed_at(
    cx: &mut TestAppContext,
) {
    let items = ["top", "center", "bottom"].map(|place| {
        let position = json!({ "position": { "horizontal": "center", "vertical": place } });
        merged(
            sized(json!(100), json!("auto"), button(place, json!({}))),
            position,
        )
    });
    let unplaced = sized(json!(100), json!("auto"), button("unplaced", json!({})));
    let row = list("horizontal", [items.to_vec(), vec![unplaced]].concat());
    let rest = sized(json!("100%"), json!(40), empty("#FF0000"));
    let column = list("vertical", vec![rest, hugged(row)]);
    let column = sized(json!(400), json!(70), column);
    let mut scene = scene(cx, list("vertical", vec![column]));
    let [top, center, bottom, unplaced] =
        ["top", "center", "bottom", "unplaced"].map(|it| scene.at(it));
    let row = top.top();
    let middle = f32::from(center.center().y - row);
    let end = f32::from(bottom.bottom() - row);
    assert!((middle - 15.).abs() <= 1., "{middle}");
    assert!((end - 30.).abs() <= 1., "{end}");
    let unplaced = f32::from(unplaced.center().y - row);
    assert!((unplaced - 15.).abs() <= 1., "{unplaced}");
}

/// Without a spacing and with items of automatic size only, but as wide as its parent.
#[gpui::test]
fn label_buttons_of_automatic_width_in_a_nested_low_column_lie_over_each_other(
    cx: &mut TestAppContext,
) {
    let items = ["up", "down"].map(|it| {
        let size = json!({ "width": "auto", "height": "auto" });
        json!({ "size": size, "view": button(it, json!({})) })
    });
    let nested = hugged(list("vertical", items.to_vec()));
    let column = sized(json!(200), json!(30), list("vertical", vec![nested]));
    let mut scene = scene(cx, list("vertical", vec![column]));
    let [up, down] = ["up", "down"].map(|it| f32::from(scene.at(it).top()));
    assert!((down - up - 24.).abs() <= 1., "{up} {down}");
}

/// Where the row has a stated height, an item of automatic height is at most as high, and what is
/// in it starts at its top. Items of other sizes stay in the middle.
#[gpui::test]
fn only_items_of_automatic_height_start_at_the_top_of_a_row_that_is_too_low(
    cx: &mut TestAppContext,
) {
    let text = |name: &str| merged(label(&rows(6)), json!({ "identifier": name }));
    let row = list(
        "horizontal",
        vec![
            sized(
                json!(70),
                json!("auto"),
                button("auto", json!({ "label": text("words") })),
            ),
            sized(
                json!("50%"),
                json!("auto"),
                list(
                    "vertical",
                    vec![sized(json!("100%"), json!(80), button("part", json!({})))],
                ),
            ),
            sized(json!(50), json!(80), button("stated", json!({}))),
        ],
    );
    let column = list("vertical", vec![sized(json!("100%"), json!(40), row)]);
    let mut scene = scene(cx, column);
    let [auto, part, stated] = ["auto", "part", "stated"].map(|it| scene.at(it));
    assert_eq!(f32::from(auto.top()), 0.);
    assert_eq!(f32::from(part.top()), -20.);
    assert_eq!(f32::from(stated.top()), -20.);
}

/// A dialog of automatic height over the window: content that scrolls, and a button below it.
fn dialog(rows: usize, height: Value) -> Value {
    let boxes = (0..rows).map(|_| block(json!(40), "#00FF00")).collect();
    let scroll = json!({
        "type": "scroll_layout",
        "direction": "vertical",
        "view": list("vertical", boxes),
    });
    let items = vec![
        sized(json!("100%"), height, scroll),
        sized(json!("100%"), json!(48), button("go", json!({}))),
    ];
    let middle = json!({ "position": { "horizontal": "center", "vertical": "center" } });
    let column = merged(
        sized(json!("90%"), json!("auto"), list("vertical", items)),
        middle,
    );
    json!({ "type": "container", "items": [column] })
}

#[gpui::test]
fn a_button_below_long_content_in_a_container_stays_in_the_window(cx: &mut TestAppContext) {
    let mut scene = scene(cx, dialog(30, json!("100%")));
    let go = scene.at("go");
    assert_eq!([go.top(), go.bottom()], [px(592.), px(640.)]);
    let first = |scene: &mut Scene| scene.boxes("panel", 0x00FF00)[0];
    assert_eq!(first(&mut scene)[1], 0.);
    scene.wheel(point(px(200.), px(300.)), point(px(0.), px(-20.)));
    scene.wait(0.5);
    assert_eq!(first(&mut scene)[3], 20.);
    scene.click("go");
    let taps = scene.reports().into_iter();
    assert_eq!(taps.filter(|it| it[0] == "in_app_button_tap").count(), 1);
}

/// With 100% and more in it, the column takes the whole height of its place.
#[gpui::test]
fn a_button_below_short_content_in_a_container_is_at_the_end_of_the_window(
    cx: &mut TestAppContext,
) {
    let go = scene(cx, dialog(2, json!("100%"))).at("go");
    assert_eq!([go.top(), go.bottom()], [px(592.), px(640.)]);
}

/// Content that scrolls takes no more of the window than what is below it leaves.
#[gpui::test]
fn a_button_below_long_content_of_automatic_height_stays_in_the_window(cx: &mut TestAppContext) {
    let mut scene = scene(cx, dialog(30, json!("auto")));
    let go = scene.at("go");
    assert_eq!([go.top(), go.bottom()], [px(592.), px(640.)]);
    let first = |scene: &mut Scene| scene.boxes("panel", 0x00FF00)[0];
    assert_eq!(first(&mut scene)[1], 0.);
}

/// The Web SDK does not see a button as too low yet where one pixel is missing at its padding.
#[gpui::test]
fn a_label_button_one_pixel_under_its_padding_shows_in_full(cx: &mut TestAppContext) {
    for (height, apart) in [(72., 24.), (69., 40.8), (66., 24.)] {
        let items = ["one", "two", "three"].map(|it| hugged(button(it, json!({}))));
        let column = sized(json!(200), json!(height), list("vertical", items.to_vec()));
        let mut scene = scene(cx, list("vertical", vec![column]));
        let [one, two] = ["one", "two"].map(|it| f32::from(scene.at(it).top()));
        assert!((two - one - apart).abs() <= 1., "in {height}: {one} {two}");
    }
}
