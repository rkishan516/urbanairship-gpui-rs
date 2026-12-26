//! Selecting the text of a scene. The texts and places follow what the Web SDK does.

use airship_layout::model::AirshipLayout;
use airship_scene_view::HostStyle;
use gpui::{Hsla, Modifiers, Pixels, Point, TestAppContext, point, px, rgb};
use serde_json::{Value, json};

use crate::pagers::every_gesture;
use crate::sample::{banner, button, column, label, list, merged, page, sized, text_input, tour};
use crate::support::{Host, Scene, full, layout};

/// A character of the test font at 14 px.
const LETTER: f32 = 8.4;

fn layout_button(identifier: &str, text: &str) -> Value {
    json!({ "type": "button_layout", "identifier": identifier, "view": label(text) })
}

fn words() -> AirshipLayout {
    full(column(vec![
        label("First words here"),
        label("Alpha beta"),
        label("See [the terms](https://a.example/terms) now"),
        button("go", json!({})),
        layout_button("open", "Inside it"),
        label("After it"),
        text_input("name", "text", json!({})),
        label("One line\nand another"),
    ]))
}

/// The left edge of a character in the first row of a label.
fn before(scene: &mut Scene<'_>, label: &'static str, character: usize) -> Point<Pixels> {
    let bounds = scene.at(label);
    bounds.origin + point(px(LETTER * character as f32 + 1.), px(8.))
}

/// Drags from one character to another and returns what is copied then.
fn select(scene: &mut Scene<'_>, from: (&'static str, usize), to: (&'static str, usize)) -> String {
    let from = before(scene, from.0, from.1);
    let to = before(scene, to.0, to.1);
    scene.drag(from, to - from);
    scene.copied()
}

const FIRST: &str = "First words here";
const SECOND: &str = "Alpha beta";
const LINKED: &str = "See [the terms](https://a.example/terms) now";
const LAST: &str = "One line\nand another";

#[gpui::test]
fn a_drag_selects_the_text_between_its_ends(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let there = select(&mut scene, (FIRST, 6), (SECOND, 8));
    assert_eq!(there, "words here\nAlpha be");
    let back = select(&mut scene, (SECOND, 8), (FIRST, 6));
    assert_eq!(back, "words here\nAlpha be");
    assert_eq!(select(&mut scene, (FIRST, 2), (FIRST, 5)), "rst");
}

/// The Web SDK shows a label with `white-space: pre-wrap`.
#[gpui::test]
fn a_drag_past_the_end_of_a_row_takes_the_blanks_at_which_it_wraps(cx: &mut TestAppContext) {
    const PLAIN: &str = "big red apple pie one";
    const SPACED: &str = "big  red    apple     pie";
    const HYPHENATED: &str = "very extraor\u{ad}dinary good";
    const BROKEN: &str = "line one\nline two";
    let texts = [PLAIN, SPACED, HYPHENATED, BROKEN];
    let labels = texts.map(|text| sized(json!(155), json!("auto"), label(text)));
    let labels = json!({
        "type": "linear_layout", "direction": "vertical", "items": labels,
    });
    let mut scene = Scene::settled(cx, full(labels));
    let mut drag = |label, (column, row): (f32, f32)| {
        let from = before(&mut scene, label, 0);
        // A drag that begins inside a selection leaves it.
        scene.click_times(from, 1, Modifiers::none());
        scene.drag(from, point(px(LETTER * column), px(16.8 * row)));
        scene.copied()
    };
    assert_eq!(drag(PLAIN, (25., 0.)), "big red apple pie ");
    assert_eq!(drag(PLAIN, (17., 0.)), "big red apple pie");
    assert_eq!(drag(PLAIN, (0., 1.)), "big red apple pie ");
    assert_eq!(drag(PLAIN, (25., 1.)), PLAIN);
    assert_eq!(drag(SPACED, (30., 0.)), "big  red    apple     ");
    assert_eq!(drag(HYPHENATED, (25., 0.)), "very extraor\u{ad}");
    assert_eq!(drag(HYPHENATED, (25., 1.)), HYPHENATED);
    assert_eq!(drag(BROKEN, (25., 0.)), "line one");
    assert_eq!(drag(BROKEN, (4., 1.)), "line one\nline");
}

#[gpui::test]
fn a_label_button_adds_nothing_and_a_field_an_empty_line(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let all = "See the terms now\n\nInside it\nAfter it\n\nOne";
    assert_eq!(select(&mut scene, (LINKED, 0), (LAST, 3)), all);
}

#[gpui::test]
fn a_drag_that_ends_on_a_button_selects_all_before_it(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let from = before(&mut scene, LINKED, 14);
    let to = scene.at("go").center();
    scene.drag(from, to - from);
    assert_eq!(scene.copied(), "now\n\n");
}

#[gpui::test]
fn a_drag_may_start_beside_the_text_and_end_below_it(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let beside = before(&mut scene, SECOND, 40);
    let below = scene.at(LAST).bottom_left() + point(px(LETTER * 7. + 1.), px(90.));
    scene.drag(beside, below - beside);
    let all = "\nSee the terms now\n\nInside it\nAfter it\n\nOne line\nand ano";
    assert_eq!(scene.copied(), all);
}

#[gpui::test]
fn a_press_on_a_button_starts_no_selection_and_ends_none(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let to = before(&mut scene, FIRST, 2);
    for control in ["go", "open"] {
        let from = scene.at(control).center();
        scene.drag(from, to - from);
        assert_eq!(scene.copied(), "", "from {control}");
    }
    assert_eq!(select(&mut scene, (FIRST, 0), (FIRST, 5)), "First");
    scene.click("go");
    assert_eq!(scene.copied(), "First");
    scene.press("tab");
    assert_eq!(scene.copied(), "First");
}

#[gpui::test]
fn a_press_on_text_or_beside_it_or_in_a_field_ends_the_selection(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let on_other = before(&mut scene, SECOND, 3);
    let inside = before(&mut scene, FIRST, 3);
    let empty = scene.at(LAST).bottom_left() + point(px(300.), px(100.));
    let field = scene.at("name").center();
    for place in [on_other, inside, empty, field] {
        assert_eq!(select(&mut scene, (FIRST, 0), (FIRST, 5)), "First");
        scene.click_at(place);
        assert_eq!(scene.copied(), "", "after a click at {place:?}");
    }
}

#[gpui::test]
fn text_with_an_action_can_be_selected_but_not_that_of_a_toggle(cx: &mut TestAppContext) {
    let toggle = json!({
        "type": "basic_toggle_layout", "identifier": "news", "view": label("Send news"),
    });
    let action = json!({ "event_handlers": [{ "type": "tap", "state_actions": [] }] });
    let tapped = merged(label("Tap or select"), action);
    let view = column(vec![label("Before"), toggle, tapped]);
    let view = json!({ "type": "form_controller", "identifier": "form", "view": view });
    let mut scene = Scene::settled(cx, full(view));
    assert_eq!(select(&mut scene, ("Send news", 1), ("Send news", 4)), "");
    let selected = select(&mut scene, ("Tap or select", 4), ("Tap or select", 6));
    assert_eq!(selected, "or");
    let place = before(&mut scene, "Tap or select", 1);
    scene.click_times(place, 2, Modifiers::none());
    assert_eq!(scene.copied(), "Tap ");
    scene.press("ctrl-a");
    assert_eq!(scene.copied(), "Before\n\nSend news\nTap or select");
}

#[gpui::test]
fn a_drag_from_inside_the_selection_leaves_it(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    assert_eq!(select(&mut scene, (FIRST, 0), (FIRST, 11)), "First words");
    assert_eq!(select(&mut scene, (FIRST, 3), (SECOND, 3)), "First words");
}

#[gpui::test]
fn two_clicks_select_a_word_and_three_a_line(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let mut click = |label, character, times| {
        let place = before(&mut scene, label, character);
        scene.click_times(place, times, Modifiers::none());
        scene.copied()
    };
    // The space after a word is part of it, as in browsers on Windows.
    assert_eq!(click(FIRST, 8, 2), "words ");
    assert_eq!(click(FIRST, 13, 2), "here");
    assert_eq!(click(FIRST, 5, 2), " ");
    // Beside a text it is what comes after the nearest place, so the end of the line.
    assert_eq!(click(FIRST, 40, 2), "\n");
    // Clicks on a button leave the selection.
    assert_eq!(click("go", 1, 2), "\n");
    assert_eq!(click(FIRST, 8, 3), "First words here\n");
    assert_eq!(click(LAST, 2, 3), "One line\n");
}

#[gpui::test]
fn a_drag_after_two_clicks_goes_by_words_and_after_three_by_lines(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let mut drag = |from: (_, usize), to: (_, usize), times| {
        let from = before(&mut scene, from.0, from.1);
        let to = before(&mut scene, to.0, to.1);
        scene.click_times(from, times - 1, Modifiers::none());
        scene.press_down(from, times, Modifiers::none());
        scene
            .cx
            .simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::none());
        scene.release(to);
        scene.copied()
    };
    assert_eq!(drag((FIRST, 7), (SECOND, 7), 2), "words here\nAlpha beta");
    assert_eq!(drag((FIRST, 13), (FIRST, 2), 2), "First words here");
    let lines = "First words here\nAlpha beta\n";
    assert_eq!(drag((FIRST, 7), (SECOND, 2), 3), lines);
}

#[gpui::test]
fn a_drag_after_two_clicks_past_the_end_of_a_row_stays_in_the_row(cx: &mut TestAppContext) {
    const WRAPPED: &str = "big red apple pie one";
    let wrapped = sized(json!(155), json!("auto"), label(WRAPPED));
    let wrapped = json!({
        "type": "linear_layout", "direction": "vertical", "items": [wrapped],
    });
    let mut scene = Scene::settled(cx, full(wrapped));
    let corner = scene.at(WRAPPED).origin;
    let mut drag = |from: (f32, f32), to: (f32, f32)| {
        let place = |(column, row)| corner + point(px(LETTER * column + 1.), px(16.8 * row + 8.));
        scene.click_times(place(from), 1, Modifiers::none());
        scene.press_down(place(from), 2, Modifiers::none());
        scene
            .cx
            .simulate_mouse_move(place(to), gpui::MouseButton::Left, Modifiers::none());
        scene.release(place(to));
        scene.copied()
    };
    assert_eq!(drag((5., 0.), (25., 0.)), "red apple pie ");
    assert_eq!(drag((5., 0.), (0., 1.)), "red apple pie one");
    assert_eq!(drag((1., 1.), (25., 0.)), " one");
    // Two clicks there take the word that is next in the text.
    assert_eq!(drag((25., 0.), (25., 0.)), "one");
}

/// Checks a scene whose text is shaped with DirectWrite. The test font has no order of its own for
/// words from right to left.
#[cfg(windows)]
pub fn in_real_fonts(layout: AirshipLayout, check: impl FnOnce(&mut Scene<'_>)) {
    let fonts = gpui_platform::current_platform(false).text_system();
    let dispatcher = gpui::TestDispatcher::new(0);
    let mut cx = TestAppContext::build_with_text_system(dispatcher, None, fonts);
    check(&mut Scene::settled(&mut cx, layout));
    cx.quit();
}

/// What a drag, its way back and a click with Shift select in Edge. The first word is drawn on the
/// right of the second, and the drag starts between them.
#[cfg(windows)]
#[test]
fn a_drag_past_a_word_from_right_to_left_selects_what_it_went_over() {
    const WORDS: &str = "שלום עולם";
    let words = full(column(vec![label(WORDS)]));
    in_real_fonts(words, |scene| {
        // The second word is 26 px wide.
        let middle = scene.at(WORDS).origin + point(px(26.5), px(8.));
        scene.click_times(middle, 1, Modifiers::none());
        let right = middle + point(px(90.), px(0.));
        scene.click_times(right, 1, Modifiers::shift());
        assert_eq!(scene.copied(), "עולם");

        let mut select = |to: f32, back: f32| {
            scene.click_times(middle, 1, Modifiers::none());
            scene.start_drag(middle, point(px(to), px(0.)));
            let end = scene.pull_on(middle, &[(back, 0., 0)]);
            scene.release(end);
            scene.copied()
        };
        assert_eq!(select(90., 90.), "שלום ");
        assert_eq!(select(-90., -90.), "עולם");
        assert_eq!(select(90., -5.), "ע");
    });
}

/// What a double click and a drag select in Edge. The words stand from right to left in a text that
/// runs from left to right.
#[cfg(windows)]
#[test]
fn a_drag_by_words_from_right_to_left_selects_the_words_it_went_over() {
    const WORDS: &str = "שלום עולם טוב";
    let words = full(column(vec![label(WORDS)]));
    in_real_fonts(words, |scene| {
        let corner = scene.at(WORDS).origin;
        let place = |x: f32| corner + point(px(x), px(8.));
        let (last, middle, first) = (place(10.), place(39.), place(71.));
        let mut select = |way: [Point<Pixels>; 2]| {
            scene.click_times(way[0], 1, Modifiers::none());
            scene.press_down(way[0], 2, Modifiers::none());
            scene
                .cx
                .simulate_mouse_move(way[1], gpui::MouseButton::Left, Modifiers::none());
            scene.release(way[1]);
            scene.copied()
        };
        assert_eq!(select([middle, last]), "שלום ");
        assert_eq!(select([first, middle]), " טוב");
        assert_eq!(select([middle, first]), " טוב");
        assert_eq!(select([last, middle]), "שלום ");
        assert_eq!(select([first, last]), WORDS);
    });
}

#[gpui::test]
fn a_click_with_shift_moves_the_end(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    assert_eq!(select(&mut scene, (FIRST, 6), (FIRST, 9)), "wor");
    let mut click = |label, character| {
        let place = before(&mut scene, label, character);
        scene.click_times(place, 1, Modifiers::shift());
        scene.copied()
    };
    assert_eq!(click(SECOND, 5), "words here\nAlpha");
    assert_eq!(click(FIRST, 1), "irst ");
}

#[gpui::test]
fn ctrl_a_selects_the_whole_scene(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    scene.press("ctrl-a");
    let all = "First words here\nAlpha beta\nSee the terms now\n\nInside it\nAfter it\n\n\
               One line\nand another";
    assert_eq!(scene.copied(), all);
}

#[gpui::test]
fn ctrl_a_in_a_field_selects_only_what_is_typed(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    scene.fill("name", "typed");
    scene.press("ctrl-a");
    assert_eq!(scene.copied(), "typed");
}

#[gpui::test]
fn a_link_that_is_dragged_neither_opens_nor_selects(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    let link = before(&mut scene, LINKED, 5);
    scene.drag(link, point(px(30.), px(0.)));
    assert_eq!(scene.urls(), [""; 0], "released on the link");
    scene.start_drag(link, point(px(30.), px(0.)));
    scene
        .cx
        .simulate_mouse_move(link, gpui::MouseButton::Left, Modifiers::none());
    scene.release(link);
    assert_eq!(scene.urls(), [""; 0], "released where it was pressed");
    assert_eq!(scene.copied(), "");
    // A hand is never quite still.
    scene.drag(link, point(px(2.), px(0.)));
    assert_eq!(scene.urls(), ["https://a.example/terms"]);
}

#[gpui::test]
fn a_link_keeps_the_selection(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, words());
    assert_eq!(select(&mut scene, (FIRST, 0), (FIRST, 5)), "First");
    let link = before(&mut scene, LINKED, 5);
    scene.click_at(link);
    assert_eq!(scene.copied(), "First");
}

#[gpui::test]
fn a_drag_on_pages_turns_them_and_selects_nothing(cx: &mut TestAppContext) {
    let pages = |count| (0..count).map(|ix| page(["one", "two"][ix], json!({})));
    let swiped = json!({ "disable_swipe": false });
    let several = full(tour(swiped.clone(), pages(2).collect(), vec![]));
    let mut scene = Scene::settled(cx, several);
    // The label is as high as the page, with its text in the middle.
    let row = scene.at("one text").center().y;
    let place = point(before(&mut scene, "one text", 5).x, row);
    scene.drag(place, point(px(-20.), px(0.)));
    assert_eq!(scene.copied(), "");
    scene.click_times(place, 2, Modifiers::none());
    assert_eq!(scene.copied(), "text");
}

#[gpui::test]
fn a_drag_on_a_single_page_selects(cx: &mut TestAppContext) {
    let single = full(tour(json!({}), vec![page("one", json!({}))], vec![]));
    let mut scene = Scene::settled(cx, single);
    let selected = select(&mut scene, ("one text", 0), ("one text", 3));
    assert_eq!(selected, "one");
}

#[gpui::test]
fn a_page_that_hears_of_gestures_keeps_every_drag(cx: &mut TestAppContext) {
    let gestures = every_gesture().as_array().unwrap().clone();
    let alone = gestures.into_iter().map(|it| json!([it]));
    let cases = alone.map(|it| (it, "")).chain([(json!([]), "one")]);
    for (gestures, selected) in cases {
        let mut cx = cx.clone();
        let pager = json!({ "disable_swipe": true, "gestures": gestures });
        let pages = ["one", "two"].map(|it| page(it, json!({}))).to_vec();
        let mut scene = Scene::settled(&mut cx, full(tour(pager, pages, vec![])));
        let found = select(&mut scene, ("one text", 0), ("one text", 3));
        assert_eq!(found, selected, "{gestures}");
    }
}

#[gpui::test]
fn text_in_a_banner_can_be_copied(cx: &mut TestAppContext) {
    let view = column(vec![label("Banner one"), label("Banner two")]);
    let look = json!({ "swipe_to_dismiss": true });
    let mut scene = Scene::settled(cx, layout(&banner("top", look, view)));
    let selected = select(&mut scene, ("Banner two", 3), ("Banner one", 7));
    assert_eq!(selected, "one\nBan");
    // It did not follow the pointer.
    assert!(!scene.is_dismissed());
    scene.click("host");
    assert_eq!(scene.copied(), "");
}

#[gpui::test]
fn selected_text_is_white_on_blue_as_high_as_its_row(cx: &mut TestAppContext) {
    let text = "Look *here* now";
    let mut scene = Scene::settled(cx, full(column(vec![label(text)])));
    let from = before(&mut scene, text, 2);
    let to = before(&mut scene, text, 7);
    scene.drag(from, to - from);
    let origin = scene.at(text).origin;
    let blue: Hsla = rgb(0x0041c6).into();
    let blue = blue.opacity(0.8);
    let found = scene.cx.update(|window, _| {
        let mut quads = window.painted_quads().into_iter();
        let quad = quads.rfind(|it| it.background == blue.into());
        let bounds = quad.expect("a highlight").bounds;
        let scale = window.scale_factor();
        [
            bounds.origin.x.as_f32() / scale - f32::from(origin.x),
            bounds.origin.y.as_f32() / scale - f32::from(origin.y),
            bounds.size.width.as_f32() / scale,
            bounds.size.height.as_f32() / scale,
        ]
        .map(f32::round)
    });
    // Five characters. A row of 14 px text is 16.8 px high.
    assert_eq!(found, [17., 0., 42., 17.]);
}

#[gpui::test]
fn a_selection_ends_when_its_text_goes(cx: &mut TestAppContext) {
    let change = crate::sample::setter("change", "gone", json!(true));
    let when = json!({ "key": "gone", "value": { "equals": true } });
    let visibility = json!({ "default": true, "invert_when_state_matches": when });
    let leaving = merged(label("Leaving text"), json!({ "visibility": visibility }));
    let view = column(vec![label("Staying text"), leaving, change]);
    let mut scene = Scene::settled(cx, full(crate::sample::with_state(view)));
    let selected = select(&mut scene, ("Staying text", 8), ("Leaving text", 7));
    assert_eq!(selected, "text\nLeaving");
    scene.click("change");
    assert_eq!(scene.copied(), "");
}

#[gpui::test]
fn an_app_can_turn_selecting_off(cx: &mut TestAppContext) {
    let host = Host::default();
    let mut scene = Scene::with(cx, words(), host, |_| {});
    scene.wait(0.5);
    assert_eq!(select(&mut scene, (FIRST, 0), (FIRST, 5)), "First");
    let style = HostStyle {
        selectable_text: false,
        ..Default::default()
    };
    scene.host.host_style.set(style);
    scene.view.update(scene.cx, |_, cx| cx.notify());
    scene.cx.run_until_parked();
    assert_eq!(scene.copied(), "", "what was selected");
    assert_eq!(select(&mut scene, (FIRST, 0), (FIRST, 5)), "");
    scene.press("ctrl-a");
    assert_eq!(scene.copied(), "");
    scene.fill("name", "typed");
    scene.press("ctrl-a");
    assert_eq!(scene.copied(), "typed");
}

#[gpui::test]
fn texts_side_by_side_are_selected_in_order(cx: &mut TestAppContext) {
    let side = |text| sized(json!("50%"), json!("auto"), label(text));
    let row = list("horizontal", vec![side("Left one"), side("Right one")]);
    let mut scene = Scene::settled(cx, full(row));
    let selected = select(&mut scene, ("Left one", 5), ("Right one", 5));
    assert_eq!(selected, "one\nRight");
}

/// 40 lines in an area of 200 by 120 points, with a text above and one below.
fn scrolling(direction: &str) -> AirshipLayout {
    let rows = (0..40).map(|row| format!("Line {row:02}"));
    let break_or_space = if direction == "vertical" { "\n" } else { " " };
    let lines = rows.collect::<Vec<_>>().join(break_or_space);
    let width = if direction == "vertical" {
        "100%"
    } else {
        "auto"
    };
    let lines = vec![sized(json!(width), json!("auto"), label(&lines))];
    let lines = merged(list(direction, lines), json!({ "identifier": "lines" }));
    let area = json!({ "type": "scroll_layout", "direction": direction, "view": lines });
    let items = vec![
        sized(json!(200), json!(100), label("Above")),
        sized(json!(200), json!(120), area),
        sized(json!(200), json!(100), label("Below")),
    ];
    full(list("vertical", items))
}

/// How far the lines are scrolled away, to the left and up.
fn gone(scene: &mut Scene<'_>) -> [f32; 2] {
    let by = scene.at("scroll").origin - scene.at("lines").origin;
    [by.x.into(), by.y.into()]
}

/// One frame of [`Scene::wait`], in seconds.
const FRAME: f64 = 0.1;

#[gpui::test]
fn a_drag_held_near_an_edge_scrolls_by_how_near_it_is(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, scrolling("vertical"));
    let area = scene.at("scroll");
    let from = area.origin + point(px(5.), px(50.));
    // How far below the edge the pointer is, and the way of each frame on the web.
    for (below, way) in [(-25., 0.), (-10., 11.), (-2., 19.), (2., 23.), (20., 41.)] {
        let to = point(from.x, area.bottom() + px(below));
        let elsewhere = before(&mut scene, "Below", 1);
        scene.click_times(elsewhere, 1, Modifiers::none());
        scene.start_drag(from, to - from);
        let start = gone(&mut scene)[1];
        scene.wait(3. * FRAME);
        assert_eq!(gone(&mut scene)[1] - start, 3. * way, "{below} below");
        scene.release(to);
        let end = gone(&mut scene)[1];
        scene.wait(3. * FRAME);
        assert_eq!(gone(&mut scene)[1], end, "{below} below, after the release");
    }
    for (above, way) in [(-25., 0.), (-10., 10.), (2., 22.), (40., 60.)] {
        let to = point(from.x, area.top() - px(above));
        let elsewhere = before(&mut scene, "Below", 1);
        scene.click_times(elsewhere, 1, Modifiers::none());
        scene.start_drag(from, to - from);
        let start = gone(&mut scene)[1];
        scene.wait(FRAME);
        assert_eq!(start - gone(&mut scene)[1], way, "{above} above");
        scene.release(to);
    }
}

#[gpui::test]
fn a_drag_that_scrolls_selects_what_comes_under_the_pointer(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, scrolling("vertical"));
    let area = scene.at("scroll");
    let from = area.origin + point(px(1.), px(5.));
    let to = point(area.left() + px(LETTER * 7. + 1.), area.bottom() - px(1.));
    scene.start_drag(from, to - from);
    scene.wait(100. * FRAME);
    let copied = scene.copied();
    assert!(copied.starts_with("Line 00\nLine 01\n"), "{copied}");
    assert!(copied.ends_with("Line 38\nLine 39"), "{copied}");
}

#[gpui::test]
fn a_drag_scrolls_sideways_too(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, scrolling("horizontal"));
    let area = scene.at("scroll");
    let from = area.origin + point(px(50.), px(8.));
    scene.start_drag(from, point(px(145.), px(0.)));
    scene.wait(2. * FRAME);
    assert_eq!(gone(&mut scene), [32., 0.]);
    scene.start_drag(from, point(px(-35.), px(0.)));
    scene.wait(FRAME);
    assert_eq!(gone(&mut scene), [27., 0.]);
}

#[gpui::test]
fn a_drag_that_begins_beside_a_scroll_area_does_not_scroll_it(cx: &mut TestAppContext) {
    let mut scene = Scene::settled(cx, scrolling("vertical"));
    let from = before(&mut scene, "Above", 1);
    let to = scene.at("scroll").bottom() - px(2.);
    scene.start_drag(from, point(px(0.), to - from.y));
    scene.wait(3. * FRAME);
    assert_eq!(gone(&mut scene), [0., 0.]);
}

#[gpui::test]
fn a_drag_scrolls_the_area_and_what_it_is_in(cx: &mut TestAppContext) {
    let rows = vec!["row"; 80].join("\n");
    let inner = json!({ "type": "scroll_layout", "direction": "vertical", "view": label(&rows) });
    let content = vec![
        sized(json!("100%"), json!(150), inner),
        sized(json!("100%"), json!(400), label("After it")),
    ];
    let content = merged(list("vertical", content), json!({ "identifier": "lines" }));
    let outer = json!({ "type": "scroll_layout", "direction": "vertical", "view": content });
    let items = vec![sized(json!(200), json!(150), outer)];
    let mut scene = Scene::settled(cx, full(list("vertical", items)));
    let from = point(px(900.), px(50.));
    scene.start_drag(from, point(px(0.), px(90.)));
    scene.wait(FRAME);
    assert_eq!(f32::from(scene.at("lines").top()), -11.);
}
