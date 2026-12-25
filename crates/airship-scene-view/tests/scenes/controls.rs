//! What the user sees and does with each kind of view.

use gpui::{TestAppContext, point, px, size};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{BROWSER_RING, Scene, full};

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

/// A button that only works where there is a next page.
fn off(button: Value) -> Value {
    merged(button, json!({ "enabled": ["pager_next"] }))
}

fn on_the_last_page(view: Value) -> airship_layout::model::AirshipLayout {
    full(tour(
        json!({}),
        vec![page("last", json!({ "view": view }))],
        vec![],
    ))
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
    let mut scene = Scene::open(cx, asked(name));
    scene.reports();
    scene.click("send");
    assert_eq!(scene.reports(), [] as [Value; 0]);
    scene.fill("name", "Ada");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "name": "Ada" }));
}

#[gpui::test]
fn the_keyboard_reaches_a_disabled_button(cx: &mut TestAppContext) {
    let name = text_input("name", "text", json!({ "required": true }));
    let mut scene = Scene::settled(cx, asked(name));
    scene.reports();
    scene.press("tab tab");
    assert_eq!(scene.focused(), "send label");
    assert_eq!(scene.lines_around("send"), BROWSER_RING);
    scene.press("enter space");
    assert_eq!(scene.reports(), [] as [Value; 0]);
}

#[gpui::test]
fn a_button_keeps_its_look_under_the_pointer(cx: &mut TestAppContext) {
    let red = json!({ "background_color": hex("#FF0000") });
    let mut scene = Scene::settled(cx, full(column(vec![button("go", red)])));
    let at_rest = scene.background_of("go");
    assert_eq!(at_rest, Some(gpui::rgb(0xFF0000).into()));
    let middle = scene.at("go").center();
    scene.hover(middle);
    assert_eq!(scene.background_of("go"), at_rest);
    scene.start_drag(middle, Default::default());
    assert_eq!(scene.background_of("go"), at_rest, "while it is held");
}

/// The colours are the ones that the Web SDK shows on the same yellow page.
#[gpui::test]
fn a_button_that_is_off_is_pale_as_a_whole(cx: &mut TestAppContext) {
    let grey = json!({ "background_color": hex("#CCCCCC") });
    let icon = json!({ "type": "icon", "icon": "close", "color": hex("#000000") });
    let blue = json!({ "type": "rectangle", "color": hex("#0000FF"), "aspect_ratio": 1 });
    let red = sized(json!(50), json!(20), empty("#FF0000"));
    let frame = json!({ "border": { "stroke_width": 4, "stroke_color": hex("#0000FF") } });
    let buttons = [
        button("label", grey.clone()),
        button("bare", json!({})),
        merged(
            json!({ "type": "image_button", "identifier": "icon", "image": icon }),
            grey,
        ),
        json!({ "type": "stack_image_button", "identifier": "stack", "items": [
            { "type": "shape", "shape": blue },
        ] }),
        json!({
            "type": "button_layout", "identifier": "nested", "background_color": hex("#00AA00"),
            "view": { "type": "container", "items": [red] },
        }),
        button("framed", frame),
    ];
    let items = buttons.map(|button| sized(json!(100), json!(40), off(button)));
    let yellow = json!({ "background_color": hex("#FFFF00") });
    let view = merged(list("vertical", items.into()), yellow);
    let mut scene = Scene::settled(cx, on_the_last_page(view));
    let mut color = |button: &'static str, x: f32, y: f32| {
        let corner = scene.at(button).origin;
        scene.color_at(corner + point(px(x), px(y)))
    };
    assert_eq!(color("label", 2., 2.), 0xECEC4E);
    assert_eq!(color("bare", 2., 2.), 0xFFFF61, "on white");
    assert_eq!(color("icon", 2., 2.), 0xFFFF61, "white, not its colour");
    assert_eq!(color("stack", 50., 20.), 0x9E9E61);
    assert_eq!(
        color("stack", 2., 2.),
        0xFFFF00,
        "nothing around the picture"
    );
    assert_eq!(color("nested", 2., 2.), 0x9EDF00);
    assert_eq!(color("nested", 50., 20.), 0xFF9E00, "a box in a box");
    assert_eq!(color("framed", 2., 2.), 0x9E9E61, "the border");
}

#[gpui::test]
fn a_button_that_is_off_shows_what_lies_below_it(cx: &mut TestAppContext) {
    let blue = sized(json!(100), json!(40), empty("#0000FF"));
    let above = sized(json!(100), json!(40), off(button("go", json!({}))));
    let view = json!({ "type": "container", "items": [blue, above] });
    let mut scene = Scene::settled(cx, on_the_last_page(view));
    let corner = scene.at("go").origin;
    assert_eq!(scene.color_at(corner + point(px(2.), px(2.))), 0x6161FF);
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

#[gpui::test]
fn a_score_is_a_row_of_numbers(cx: &mut TestAppContext) {
    let mut scene = Scene::open(
        cx,
        asked(json!({
            "type": "score", "identifier": "rating", "required": true,
            "style": {
                "type": "number_range", "start": 0, "end": 10, "spacing": 2, "bindings": bindings(),
            },
        })),
    );
    let first = scene.at("score-0");
    let last = scene.at("score-10");
    assert_eq!(first.origin.y, last.origin.y);
    assert_eq!(last.right(), scene.at("panel").right());
    scene.click("score-3");
    scene.click("score-9");
    scene.click("send");
    assert_eq!(scene.answers(), json!({ "rating": 9 }));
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
    scene.fill("name", "Ada");
    scene.press("tab");
    scene.cx.simulate_input("36");
    scene.fill("story", "Once");
    let one_row = scene.at("story").size.height;
    scene.press("enter");
    scene.cx.simulate_input("upon");
    let grown = (scene.at("story").size.height - one_row).as_f32();
    assert!((grown - 18.4).abs() <= 1., "a second row of {grown}");
    scene.click("send");
    let answers = scene.answers();
    assert_eq!(answers["name"], "Ada");
    assert_eq!(answers["story"], "Once\nupon");
    assert_eq!(answers["age"], "36");
}

#[gpui::test]
fn a_grid_puts_more_beside_each_other_when_it_is_wide(cx: &mut TestAppContext) {
    let grid = json!({
        "type": "grid_layout", "identifier": "cards",
        "config": { "columns": { "type": "fixed", "count": 1 }, "column_spacing": 10 },
        "grid_state": { "conditions": { "size": [
            { "width": { "at_least": 600 }, "value": "wide" }, { "value": "narrow" },
        ] } },
        "view_overrides": { "config": [{
            "when_state_matches": {
                "scope": ["$grids", "current", "conditions"], "key": "size",
                "value": { "equals": "wide" },
            },
            "value": { "columns": { "type": "fixed", "count": 2 }, "column_spacing": 10 },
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

/// The server decides about the number, and each place in a line is an element.
#[gpui::test]
fn a_line_of_scores_has_a_limited_number_of_places(cx: &mut TestAppContext) {
    let rating = json!({
        "type": "score", "identifier": "rating",
        "style": {
            "type": "number_range", "start": 0, "end": 10, "spacing": 0, "bindings": bindings(),
            "wrapping": { "line_spacing": 2, "max_items_per_line": u32::MAX },
        },
    });
    let mut scene = Scene::open(cx, asked(rating));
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
