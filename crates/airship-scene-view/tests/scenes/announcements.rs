//! What a screen reader says by itself, without the user going there.

use gpui::{TestAppContext, point, px};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full};

/// Everything that tells assistive technology these words.
fn saying(scene: &mut Scene<'_>, words: &str) -> Vec<Value> {
    let nodes = scene.spoken().into_iter();
    nodes
        .filter(|node| node["label"] == words || node["value"] == words)
        .collect()
}

fn alert(text: &str) -> Value {
    merged(label(text), json!({ "is_accessibility_alert": true }))
}

#[gpui::test]
fn a_label_that_the_layout_calls_an_alert_is_read_out_when_it_shows(cx: &mut TestAppContext) {
    let complaint = visible_when(alert("Enter a name"), "wrong", json!(true));
    let views = vec![
        label("Name"),
        complaint,
        setter("check", "wrong", json!(true)),
    ];
    let mut scene = Scene::open(cx, full(with_state(column(views))));
    assert_eq!(scene.names_of("Alert"), [] as [&str; 0]);

    scene.click("check");
    assert_eq!(scene.names_of("Alert"), ["Enter a name"]);
    let said = saying(&mut scene, "Enter a name");
    assert_eq!(said.len(), 1, "it is read once: {said:?}");
}

#[gpui::test]
fn an_alert_is_read_out_with_its_description(cx: &mut TestAppContext) {
    let described = merged(
        alert("!"),
        json!({ "content_description": "The name is missing" }),
    );
    let mut scene = Scene::open(cx, full(column(vec![described])));
    assert_eq!(scene.names_of("Alert"), ["The name is missing"]);
    let said = saying(&mut scene, "The name is missing");
    assert_eq!(said.len(), 1, "it is read once: {said:?}");
}

#[gpui::test]
fn a_label_that_is_no_alert_is_not_read_out(cx: &mut TestAppContext) {
    // The first text is also what the scene is called.
    let views = vec![label("Sign up"), label("Name")];
    let mut scene = Scene::open(cx, full(column(views)));
    assert_eq!(scene.names_of("Alert"), [] as [&str; 0]);
    assert_eq!(saying(&mut scene, "Name").len(), 1);
}

/// A page with words, turned to by buttons below the pager, and `marks`
/// between them.
fn two_pages(marks: Value) -> Value {
    let words = column(vec![label("Your name"), button("send", json!({}))]);
    let pages = vec![
        page("one", json!({})),
        page("two", json!({ "view": words })),
    ];
    let turn = |name: &str, behavior: &str| button(name, json!({ "button_click": [behavior] }));
    let below = vec![
        marks,
        turn("next", "pager_next"),
        turn("back", "pager_previous"),
    ];
    tour(json!({}), pages, below)
}

fn dots() -> Value {
    json!({ "type": "pager_indicator", "spacing": 4, "bindings": bindings() })
}

fn bars() -> Value {
    json!({
        "type": "story_indicator", "source": { "type": "pager" },
        "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal",
            "progress_color": hex("#003366"), "track_color": hex("#DDDDDD"),
        },
    })
}

fn announcing(marks: Value) -> Value {
    let actions = json!({ "automated_accessibility_actions": [{ "type": "announce" }] });
    merged(marks, actions)
}

/// Turns the page by a drag, so that the focus is on the old one before.
fn turn_by_a_drag(scene: &mut Scene<'_>, by: f32) {
    let start = scene.at("pages").center();
    scene.drag(start, point(px(by), px(0.)));
    scene.wait(0.4);
}

/// Lets one frame go by.
fn next_frame(scene: &mut Scene<'_>) {
    scene.wait(0.1);
}

/// The page that a scene opens with is not news. Its dialog has a name.
#[gpui::test]
fn a_new_page_is_read_out_in_one_piece(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(two_pages(dots())));
    assert_eq!(scene.names_of("Status"), [] as [&str; 0]);

    scene.click("next");
    scene.wait(0.4);
    assert_eq!(scene.names_of("Status"), ["Your name send label"]);

    scene.click("back");
    scene.wait(0.4);
    assert_eq!(scene.names_of("Status"), ["one text"]);
}

/// A screen reader cuts them off when the focus moves. It hears of that one frame after the turn.
#[gpui::test]
fn the_words_of_a_new_page_come_after_the_focus(cx: &mut TestAppContext) {
    for has_motion in [true, false] {
        let mut cx = cx.clone();
        cx.update(|cx| cx.set_reduce_motion(!has_motion));
        let mut scene = Scene::open(&mut cx, full(two_pages(dots())));
        scene.click("next");
        next_frame(&mut scene);
        assert_eq!(scene.stop(), "page: Your name");
        assert_eq!(scene.names_of("Status"), [] as [&str; 0]);
        next_frame(&mut scene);
        assert_eq!(scene.names_of("Status"), ["Your name send label"]);
    }
}

/// A key that is held down can turn a page in each frame.
#[gpui::test]
fn the_words_wait_for_the_last_of_several_quick_turns(cx: &mut TestAppContext) {
    let pages = ["one", "two", "three"].map(|name| page(name, json!({})));
    let next = button("next", json!({ "button_click": ["pager_next"] }));
    let mut scene = Scene::open(cx, full(tour(json!({}), pages.to_vec(), vec![next])));
    scene.click("next");
    next_frame(&mut scene);
    scene.click("next");
    next_frame(&mut scene);
    assert_eq!(scene.names_of("Status"), [] as [&str; 0]);
    next_frame(&mut scene);
    assert_eq!(scene.names_of("Status"), ["three text"]);
}

#[gpui::test]
fn the_number_of_a_new_page_is_read_out_where_the_dots_ask_for_it(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(two_pages(announcing(dots()))));
    assert_eq!(scene.names_of("Status"), [] as [&str; 0]);

    turn_by_a_drag(&mut scene, -600.);
    assert_eq!(scene.names_of("Status"), ["2 / 2. Your name send label"]);

    turn_by_a_drag(&mut scene, 600.);
    assert_eq!(scene.names_of("Status"), ["1 / 2. one text"]);
}

#[gpui::test]
fn the_number_of_a_new_page_is_read_out_where_the_bars_ask_for_it(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(two_pages(announcing(bars()))));
    turn_by_a_drag(&mut scene, -600.);
    assert_eq!(scene.names_of("Status"), ["2 / 2. Your name send label"]);

    let mut scene = Scene::open(cx, full(two_pages(bars())));
    turn_by_a_drag(&mut scene, -600.);
    assert_eq!(scene.names_of("Status"), ["Your name send label"]);
}

/// It is also the name of the pager, and that is read when the focus comes from outside.
#[gpui::test]
fn the_number_of_a_new_page_is_not_read_out_twice(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(two_pages(announcing(dots()))));
    scene.click("next");
    scene.wait(0.4);
    let groups = scene.names_of("Group");
    assert!(groups.contains(&"2 / 2".to_owned()), "{groups:?}");
    assert_eq!(scene.names_of("Status"), ["Your name send label"]);
}

/// Each pager identifier has its own dots.
#[gpui::test]
fn dots_of_another_pager_do_not_ask_for_this_one(cx: &mut TestAppContext) {
    let mut other = tour(
        json!({}),
        vec![page("far", json!({}))],
        vec![announcing(dots())],
    );
    other["identifier"] = json!("other tour");
    let both = list(
        "vertical",
        vec![
            sized(json!("100%"), json!("50%"), two_pages(dots())),
            sized(json!("100%"), json!("50%"), other),
        ],
    );
    let mut scene = Scene::open(cx, full(both));
    scene.click("next");
    scene.wait(0.4);
    assert_eq!(scene.names_of("Status"), ["Your name send label"]);
}

#[gpui::test]
fn a_screen_reader_finds_neither_dots_nor_bars(cx: &mut TestAppContext) {
    let mut found = |below: Vec<Value>| {
        let pages = vec![page("one", json!({})), page("two", json!({}))];
        let mut scene = Scene::open(cx, full(tour(json!({}), pages, below)));
        scene.spoken()
    };
    let without = found(vec![]);
    for marks in [dots(), bars()] {
        let words = json!({ "content_description": "Where you are" });
        let described = merged(marks.clone(), words);
        assert_eq!(found(vec![marks]), without);
        assert_eq!(found(vec![described]), without);
    }
}
