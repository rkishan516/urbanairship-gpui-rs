//! What the user sees and does with each kind of view.

use airship_layout::environment::LayoutDirection;
use airship_scene_view::can_display;
use gpui::{Pixels, TestAppContext, point, px, size};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Host, Scene, full};

/// `view` in a form, above a button that hands the form in.
fn asked(view: Value) -> airship_layout::model::AirshipLayout {
    full(with_state(form(vec![view, submit()])))
}

fn option(kind: &str, value: &str) -> Value {
    json!({
        "type": kind, "identifier": value, "reporting_value": value, "style": box_style(),
        "content_description": value,
    })
}

#[gpui::test]
fn a_button_sets_state_and_the_scene_follows(cx: &mut TestAppContext) {
    let view = with_state(column(vec![
        setter("open", "is_open", json!(true)),
        visible_when(label("Secret"), "is_open", json!(true)),
    ]));
    let mut scene = Scene::open(cx, full(view));
    assert!(!scene.has("Secret"));
    scene.click("open");
    assert!(scene.has("Secret"));
}

#[gpui::test]
fn a_button_works_with_the_keyboard(cx: &mut TestAppContext) {
    let view = with_state(column(vec![
        setter("one", "chosen", json!(1)),
        setter("two", "chosen", json!(2)),
        visible_when(label("Second"), "chosen", json!(2)),
    ]));
    let mut scene = Scene::open(cx, full(view));
    scene.press("tab tab enter");
    assert!(scene.has("Second"));
}

#[gpui::test]
fn image_and_layout_buttons_are_buttons_too(cx: &mut TestAppContext) {
    let tap = |key: &str| json!([{ "type": "tap", "state_actions": [{ "type": "set", "key": key, "value": true }] }]);
    let icon = json!({
        "type": "image_button", "identifier": "icon",
        "image": { "type": "icon", "icon": "close", "color": hex("#000000") },
        "content_description": "Hide",
        "event_handlers": tap("icon"),
    });
    let picture = json!({
        "type": "image_button", "identifier": "picture",
        "image": { "type": "url", "url": "https://example.com/a.png" },
        "event_handlers": tap("picture"),
    });
    let layers = json!([{
        "type": "shape", "shape": { "type": "ellipse", "color": hex("#FF0000") },
    }]);
    let stack = json!({
        "type": "stack_image_button", "identifier": "stack", "items": layers,
        "event_handlers": tap("stack"),
    });
    let nested = json!({
        "type": "button_layout", "identifier": "nested", "view": label("All of this"),
        "event_handlers": tap("nested"),
    });
    let mut items = Vec::new();
    for view in [icon, picture, stack, nested] {
        items.push(sized(json!(100), json!(40), view));
    }
    for key in ["icon", "picture", "stack", "nested"] {
        let sign = visible_when(label(&format!("{key} works")), key, json!(true));
        items.push(sized(json!("100%"), json!("auto"), sign));
    }
    let mut scene = Scene::open(cx, full(with_state(list("vertical", items))));
    for (button, sign) in [
        ("icon", "icon works"),
        ("picture", "picture works"),
        ("stack", "stack works"),
        ("nested", "nested works"),
    ] {
        assert_eq!(scene.at(button).size, size(px(100.), px(40.)));
        assert!(!scene.has(sign));
        scene.click(button);
        assert!(scene.has(sign), "{button}");
    }
    assert_eq!(
        scene.names_of("Button"),
        ["Host", "Hide", "", "", "All of this"]
    );
}

#[gpui::test]
fn a_disabled_button_does_nothing(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({ "required": true }));
    let next = merged(
        setter("next", "is_open", json!(true)),
        json!({ "enabled": ["form_validation"] }),
    );
    let secret = visible_when(label("Secret"), "is_open", json!(true));
    let mut scene = Scene::open(cx, full(with_state(form(vec![name, next, secret]))));
    scene.click("next");
    assert!(!scene.has("Secret"));
    scene.fill("name", "Ada");
    scene.click("next");
    assert!(scene.has("Secret"));
}

#[gpui::test]
fn a_link_in_a_label_opens_its_address(cx: &mut TestAppContext) {
    let view = column(vec![label("[Read more](https://example.com/more)")]);
    let mut scene = Scene::open(cx, full(view));
    let text = scene.at("[Read more](https://example.com/more)");
    scene.click_at(text.origin + point(px(20.), px(8.)));
    assert_eq!(scene.urls(), ["https://example.com/more"]);
    scene.press("tab enter");
    assert_eq!(scene.urls(), ["https://example.com/more"], "by keyboard");
}

#[gpui::test]
fn a_translated_label_shows_the_words_of_the_host(cx: &mut TestAppContext) {
    let text = merged(label("Hello"), json!({ "ref": "greeting" }));
    let host = crate::support::Host {
        words: [("greeting", "Guten Tag")].into(),
        ..Default::default()
    };
    let mut scene = Scene::with(cx, full(column(vec![text])), host, |_| {});
    assert_eq!(scene.names_of("Dialog"), ["Guten Tag"]);
}

#[gpui::test]
fn checkboxes_choose_several_up_to_a_limit(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(json!({
            "type": "checkbox_controller", "identifier": "foods",
            "min_selection": 1, "max_selection": 2,
            "view": column(vec![
                option("checkbox", "fish"), option("checkbox", "rice"), option("checkbox", "beans"),
            ]),
        })),
    );
    scene.click("fish");
    scene.click("rice");
    scene.click("beans");
    scene.click("fish");
    scene.click("beans");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "foods": ["rice", "beans"] }));
}

#[gpui::test]
fn radio_buttons_choose_one(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(json!({
            "type": "radio_input_controller", "identifier": "color",
            "view": column(vec![option("radio_input", "red"), option("radio_input", "blue")]),
        })),
    );
    scene.click("red");
    scene.press("tab space");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "color": "blue" }));
}

#[gpui::test]
fn a_switch_turns_on_and_off(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(json!({
            "type": "toggle", "identifier": "news", "content_description": "News",
            "style": {
                "type": "switch",
                "toggle_colors": { "on": hex("#00AA00"), "off": hex("#AAAAAA") },
            },
        })),
    );
    let is_on = |scene: &mut Scene<'_>| scene.named("News")["toggled"].clone();
    let off = is_on(&mut scene);
    scene.click("news");
    assert_ne!(is_on(&mut scene), off);
    scene.click("news");
    assert_eq!(is_on(&mut scene), off);
    scene.click("news");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "news": true }));
}

#[gpui::test]
fn toggle_layouts_choose_with_a_view_of_their_own(cx: &mut TestAppContext) {
    let plan = |name: &str| {
        json!({
            "type": "radio_input_toggle_layout", "identifier": name, "reporting_value": name,
            "view": label(&format!("{name} plan")),
        })
    };
    let news = json!({
        "type": "basic_toggle_layout", "identifier": "news", "view": label("News, please"),
    });
    let plans = json!({
        "type": "radio_input_controller", "identifier": "plan",
        "view": column(vec![plan("basic"), plan("pro")]),
    });
    let mut scene = Scene::open(cx, asked(column(vec![news, plans])));
    scene.click("News, please");
    scene.click("basic");
    scene.click("pro");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "news": true, "plan": "pro" }));
}

/// A score with numbers from 0 to 2, unless `style` says otherwise.
fn rating(style: Value) -> Value {
    let plain = json!({
        "type": "number_range", "start": 0, "end": 2, "spacing": 4, "bindings": bindings(),
    });
    json!({ "type": "score", "identifier": "rating", "required": true, "style": merged(plain, style) })
}

#[gpui::test]
fn a_score_takes_the_last_number_that_was_chosen(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(rating(json!({ "end": 10 }))));
    scene.click("score-3");
    scene.click("score-9");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "rating": 9 }));
}

/// Compares a score with the one that the Web SDK 2.25.2 shows, which has this
/// area and squares of this side. Each line is the number of its squares and
/// the place of the first one.
fn expect_squares(
    cx: &mut TestAppContext,
    [width, height]: [Value; 2],
    style: Value,
    [area_width, area_height, side]: [f32; 3],
    lines: &[(usize, f32, f32)],
) {
    let score = sized(width, height, rating(style.clone()));
    let mut scene = Scene::open(cx, full(list("vertical", vec![score])));
    let area = scene.at("rating");
    let near = |found: Pixels, wanted: f32| (f32::from(found) - wanted).abs() < 0.6;
    assert!(
        near(area.size.width, area_width) && near(area.size.height, area_height),
        "{style}: {area:?}"
    );
    let places = lines.iter().flat_map(|(count, left, top)| {
        (0..*count).map(move |index| (left + index as f32 * (side + 4.), *top))
    });
    for (number, (left, top)) in NUMBERS.into_iter().zip(places) {
        let found = scene.at(number) - area.origin;
        assert!(
            near(found.left(), left)
                && near(found.top(), top)
                && near(found.size.width, side)
                && near(found.size.height, side),
            "{style}: {number} is at {found:?} instead of {left}, {top}"
        );
    }
}

const NUMBERS: [&str; 11] = [
    "score-0", "score-1", "score-2", "score-3", "score-4", "score-5", "score-6", "score-7",
    "score-8", "score-9", "score-10",
];

fn digits(font_size: f64) -> Value {
    let look = json!({ "shapes": [], "text_appearance": { "font_size": font_size } });
    json!({ "bindings": { "selected": look, "unselected": look } })
}

fn wrapped(last: i64, most: Value) -> Value {
    json!({ "end": last, "wrapping": { "line_spacing": 6, "max_items_per_line": most } })
}

#[gpui::test]
fn the_numbers_of_a_score_are_squares_in_the_middle_of_their_line(cx: &mut TestAppContext) {
    let auto = || [json!(464), json!("auto")];
    expect_squares(cx, auto(), json!({}), [464., 44., 44.], &[(3, 162., 0.)]);
    let high = [json!(464), json!(100)];
    expect_squares(cx, high, json!({}), [464., 100., 44.], &[(3, 162., 0.)]);
    let flat = [json!(464), json!(20)];
    expect_squares(cx, flat, json!({}), [464., 20., 20.], &[(3, 198., 0.)]);
    let many = json!({ "end": 10 });
    expect_squares(cx, auto(), many, [464., 38.5, 38.5], &[(11, 0., 0.)]);
    let larger = [464., 57.6, 57.6];
    expect_squares(cx, auto(), digits(24.), larger, &[(3, 141.6, 0.)]);
    expect_squares(cx, auto(), digits(40.), [464., 66., 66.], &[(3, 129., 0.)]);
    let mut mixed = digits(14.);
    mixed["bindings"]["selected"] = digits(40.)["bindings"]["selected"].clone();
    expect_squares(cx, auto(), mixed, [464., 66., 66.], &[(3, 129., 0.)]);
}

#[gpui::test]
fn the_numbers_of_a_score_that_wraps_do_not_shrink(cx: &mut TestAppContext) {
    let narrow = [json!(200), json!("auto")];
    let lines = [(4, 6., 0.), (4, 6., 50.), (3, 30., 100.)];
    let free = json!(null);
    expect_squares(cx, narrow, wrapped(10, free), [200., 144., 44.], &lines);
    let high = [json!(400), json!(200)];
    let lines = [(6, 58., 53.), (2, 154., 103.)];
    expect_squares(cx, high, wrapped(7, json!(6)), [400., 200., 44.], &lines);
    let flat = [json!(400), json!(40)];
    let line = [(8, 10., -2.)];
    expect_squares(cx, flat, wrapped(7, json!(0)), [400., 40., 44.], &line);
    let large = merged(digits(40.), wrapped(7, json!(null)));
    let auto = [json!(400), json!("auto")];
    let lines = [(4, 2., 0.), (4, 2., 102.)];
    expect_squares(cx, auto, large, [400., 198., 96.], &lines);
    let hugging = [json!("auto"), json!("auto")];
    let lines = [(3, 74., 0.), (3, 74., 50.)];
    expect_squares(cx, hugging, wrapped(5, json!(3)), [288., 94., 44.], &lines);
}

#[gpui::test]
fn the_numbers_of_a_score_begin_where_the_text_does(cx: &mut TestAppContext) {
    let layout = full(column(vec![rating(json!({}))]));
    let mut scene = Scene::with(cx, layout, Host::default(), |options| {
        options.environment.direction = LayoutDirection::RightToLeft;
    });
    assert!(scene.at("score-0").left() > scene.at("score-1").right());
    assert!(scene.at("score-1").left() > scene.at("score-2").right());
}

/// The Web SDK shows such a scene with an empty score.
#[gpui::test]
fn a_score_without_a_first_or_last_number_is_empty(cx: &mut TestAppContext) {
    for missing in ["start", "end"] {
        let mut score = rating(json!({}));
        score["style"].as_object_mut().unwrap().remove(missing);
        let layout = full(column(vec![label("Rate us"), score]));
        assert_eq!(can_display(&layout, &Host::default()), Ok(()), "{missing}");
        let mut scene = Scene::open(cx, layout);
        assert!(scene.has("Rate us") && scene.has("rating"), "{missing}");
        assert!(!scene.has("score-0") && !scene.has("score-2"), "{missing}");
    }
}

/// A dropdown that asks for a size.
fn sizes(extra: Value) -> Value {
    let sizes = json!({
        "type": "dropdown_input", "identifier": "size", "place_holder": "Pick one",
        "content_description": "Size",
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
        "options": { "type": "default", "options": [
            { "reporting_value": "s", "label": "Small" },
            { "reporting_value": "m", "label": "Medium" },
            { "reporting_value": "l", "label": "Large" },
        ] },
    });
    merged(sizes, extra)
}

#[gpui::test]
fn a_dropdown_offers_its_options(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({ "required": true }))));
    scene.click("size");
    assert_eq!(
        scene.names_of("ListBoxOption"),
        ["Small", "Medium", "Large"],
        "the list is open"
    );
    scene.press("down down enter");
    scene.click("send");
    let answer = scene.answers();
    assert!(
        ["m", "l"].contains(&answer["size"].as_str().unwrap()),
        "{answer}"
    );
}

#[gpui::test]
fn the_first_entry_of_a_dropdown_takes_the_answer_back(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({}))));
    scene.click("size");
    assert_eq!(
        scene.names_of("ListBoxOption"),
        ["Pick one", "Small", "Medium", "Large"]
    );
    scene.press("end enter");
    assert_eq!(scene.named("Size")["value"], "Large");
    scene.click("size");
    scene.press("home enter");
    assert_eq!(scene.named("Size")["value"], Value::Null);
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "size": "" }));
}

#[gpui::test]
fn a_dropdown_without_a_placeholder_starts_with_an_empty_entry(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, asked(sizes(json!({ "place_holder": null }))));
    scene.click("size");
    assert_eq!(
        scene.names_of("ListBoxOption"),
        ["", "Small", "Medium", "Large"]
    );
}

#[gpui::test]
fn text_inputs_take_text_of_every_kind(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(column(vec![
            text_input("name", "text", json!({ "place_holder": "Your name" })),
            text_input("age", "number", json!({})),
            text_input("story", "text_multiline", json!({})),
        ])),
    );
    let story = scene.at("story");
    assert!(story.size.height > scene.at("name").size.height * 1.5);
    scene.fill("name", "Ada");
    scene.press("tab");
    scene.cx.simulate_input("36");
    scene.fill("story", "Once");
    scene.press("enter");
    scene.cx.simulate_input("upon");
    scene.click("send");
    let answers = scene.answers();
    assert_eq!(answers["name"], "Ada");
    assert_eq!(answers["story"], "Once\nupon");
    assert_eq!(answers["age"], "36");
}

#[gpui::test]
fn a_grid_puts_more_beside_each_other_when_it_is_wide(cx: &mut TestAppContext) {
    let space = json!({ "type": "fixed", "space": 10 });
    let grid = json!({
        "type": "grid_layout", "identifier": "cards",
        "config": { "columns": { "type": "fixed", "count": 1 }, "column_spacing": space },
        "grid_state": { "conditions": { "size": [
            { "width": { "at_least": 600 }, "value": "wide" }, { "value": "narrow" },
        ] } },
        "view_overrides": { "config": [{
            "when_state_matches": {
                "scope": ["$grids", "current", "conditions"], "key": "size",
                "value": { "equals": "wide" },
            },
            "value": { "columns": { "type": "fixed", "count": 2 }, "column_spacing": space },
        }] },
        "items": [{ "view": label("a") }, { "view": label("b") }],
    });
    let mut scene = Scene::open(cx, full(column(vec![grid])));
    scene.resize_window(800., 600.);
    assert_eq!(scene.at("a").origin.y, scene.at("b").origin.y);
    assert_eq!(scene.at("b").left() - scene.at("a").right(), px(10.));
    scene.resize_window(500., 600.);
    assert!(scene.at("a").origin.y < scene.at("b").origin.y);
    assert_eq!(scene.at("a").size.width, px(500.));
}

#[gpui::test]
fn a_scroll_layout_scrolls(cx: &mut TestAppContext) {
    let tall = list(
        "vertical",
        vec![
            sized(json!("100%"), json!(2000), empty("#00FF00")),
            sized(json!("100%"), json!(40), button("last", json!({}))),
        ],
    );
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": tall });
    let mut scene = Scene::open(cx, full(scroll));
    let before = scene.at("last").origin.y;
    let middle = scene.at("panel").center();
    scene.wheel(middle, point(px(0.), px(-300.)));
    assert_eq!(scene.at("last").origin.y, before - px(300.));
}

/// The server decides about the numbers, and each one is an element.
#[gpui::test]
fn a_score_draws_a_limited_number_of_numbers(cx: &mut TestAppContext) {
    let wrapping = json!({ "line_spacing": 2, "max_items_per_line": u32::MAX });
    let endless = rating(json!({ "end": i64::MAX, "wrapping": wrapping }));
    let mut scene = Scene::open(cx, asked(endless));
    scene.click("score-7");
    scene.click("send");
    assert_eq!(scene.answers()["rating"], 7);
}

/// Sizes that no screen has.
#[gpui::test]
fn huge_sizes_do_no_harm(cx: &mut TestAppContext) {
    for huge in [1e6, 1e39, 1e308] {
        let mut big = label("Hi");
        big["text_appearance"]["font_size"] = json!(huge);
        big["text_appearance"]["line_height_multiplier"] = json!(huge);
        let icon = json!({
            "type": "icon_view",
            "icon": { "type": "icon", "icon": "close", "color": hex("#000000"), "scale": huge },
        });
        let mut edged = empty("#ff0000");
        let edge = json!({ "radius": huge, "stroke_width": huge, "stroke_color": hex("#000000") });
        edged["border"] = edge;
        for view in [big, icon, edged] {
            let views = vec![
                sized(json!(huge), json!(huge), view.clone()),
                sized(json!("100%"), json!("auto"), view),
            ];
            let mut scene = Scene::open(cx, full(list("vertical", views)));
            scene.wait(0.1);
        }
    }
}

#[gpui::test]
fn letters_have_a_largest_size(cx: &mut TestAppContext) {
    let mut big = label("Hi");
    big["text_appearance"]["font_size"] = json!(1e6);
    let view = list("vertical", vec![sized(json!("100%"), json!("auto"), big)]);
    let mut scene = Scene::open(cx, full(view));
    let height = scene.at("Hi").size.height;
    assert!(height > px(400.) && height < px(3000.), "{height:?}");
}
