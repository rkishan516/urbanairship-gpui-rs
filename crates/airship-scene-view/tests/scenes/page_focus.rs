//! Where the keyboard is in a scene with pages, as measured in the Web SDK.

use std::rc::Rc;

use gpui::{
    AnyView, Context, Entity, Focusable, IntoElement, Render, TestAppContext, VisualTestContext,
    Window, div, point, prelude::*, px,
};
use serde_json::{Value, json};

use airship_scene_view::{SceneOptions, SceneView};
use airship_ui::Button;

use crate::pagers::{shown, turner};
use crate::sample::*;
use crate::support::{Host, Scene, layout};

/// A grid of one column with a header of its own, both 100 wide.
fn grid(header: Value, item: Value) -> Value {
    let cell = |view| sized(json!("100%"), json!(30), view);
    json!({
        "type": "grid_layout", "identifier": "cards", "config": {
            "columns": { "type": "fixed", "count": 1 }, "item_spacing": 0, "line_spacing": 0,
        },
        "header": cell(header), "items": [cell(item)],
    })
}

/// In Edge the first focus passes over a grid, and tab does not.
#[gpui::test]
fn a_scene_does_not_open_on_a_control_in_a_grid(cx: &mut TestAppContext) {
    let go = |name| button(name, json!({}));
    let words = || label("words");
    let grid_only = || grid(go("header"), go("item"));
    let in_a_column = grid(words(), column(vec![go("item")]));
    let scroll = json!({ "type": "scroll_layout", "direction": "vertical", "view": grid_only() });
    for (case, view, first, second) in [
        (
            "above a button",
            column(vec![grid_only(), go("below")]),
            "below label",
            "header label",
        ),
        (
            "below a button",
            column(vec![go("above"), grid_only()]),
            "above label",
            "header label",
        ),
        (
            "a deeper control",
            column(vec![in_a_column, go("below")]),
            "below label",
            "item label",
        ),
        ("alone", grid_only(), "scene", "header label"),
        ("in a scroll_layout", scroll, "", "header label"),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, layout(&dialog(view)));
        assert_eq!(scene.stop(), first, "{case}");
        scene.press("tab");
        assert_eq!(scene.stop(), second, "tab, {case}");
    }
}

/// A page with its words above `below`.
fn page_with(name: &str, below: Vec<Value>) -> Value {
    let mut views = vec![label(&format!("{name} text"))];
    views.extend(below);
    json!({ "identifier": name, "view": column(views) })
}

/// Two pages with a button on each that leads to the other one.
fn two() -> Vec<Value> {
    vec![
        page_with("one", vec![turner("next", "pager_next")]),
        page_with("two", vec![turner("back", "pager_previous")]),
    ]
}

fn alone() -> Vec<Value> {
    vec![page_with("one", vec![button("ok", json!({}))])]
}

fn two_buttons() -> Value {
    column(vec![
        button("first", json!({})),
        button("second", json!({})),
    ])
}

fn dialog(view: Value) -> Value {
    let size = json!({ "size": { "width": 400, "height": 300 } });
    modal(size, json!({}), view)
}

fn shadeless(view: Value) -> Value {
    let placement = json!({
        "size": { "width": 400, "height": 300 }, "web": { "ignore_shade": true },
    });
    modal(placement, json!({}), view)
}

fn low(view: Value) -> Value {
    banner("bottom", json!({}), view)
}

fn slot(view: Value) -> Value {
    embedded(json!({ "width": "100%", "height": "100%" }), view)
}

/// Makes a scene of what it shows.
type Present = fn(Value) -> Value;

/// A scene that takes the window, and three that leave the app usable.
const KINDS: [(&str, Present); 4] = [
    ("dialog", dialog),
    ("shadeless", shadeless),
    ("banner", low),
    ("embedded", slot),
];

#[gpui::test]
fn a_scene_opens_on_its_page_or_on_its_first_stop(cx: &mut TestAppContext) {
    let field = form(vec![
        text_input(
            "name",
            "text",
            json!({ "content_description": "Your name" }),
        ),
        button("ok", json!({})),
    ]);
    // The last column is for a scene that leaves the app usable.
    let rows = [
        (
            tour(json!({}), two(), vec![]),
            "page: one text",
            "page: one text",
        ),
        (tour(json!({}), alone(), vec![]), "controller", "Host"),
        (two_buttons(), "first label", "Host"),
        (field, "Your name", "Host"),
        (label("Hello"), "scene", "Host"),
    ];
    for (view, in_a_dialog, beside_the_app) in rows {
        for (kind, present) in KINDS {
            let mut cx = cx.clone();
            let mut scene = Scene::open(&mut cx, layout(&present(view.clone())));
            let expected = if kind == "dialog" {
                in_a_dialog
            } else {
                beside_the_app
            };
            assert_eq!(scene.stop(), expected, "{kind}: {view}");
        }
    }
}

/// A view of the app with a control in it.
struct Own;

impl Render for Own {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Button::new("own").aria_label("Own")
    }
}

#[gpui::test]
fn a_dialog_opens_on_no_control_of_the_app(cx: &mut TestAppContext) {
    let own = json!({ "type": "custom_view", "name": "own", "properties": {} });
    for (below, first) in [
        (vec![button("ok", json!({}))], "ok label"),
        (vec![], "scene"),
    ] {
        let mut cx = cx.clone();
        let host = Host {
            custom_view: Some("own"),
            host_view: Some(Box::new(|_, _, cx| Some(AnyView::from(cx.new(|_| Own))))),
            ..Host::default()
        };
        let mut views = vec![own.clone()];
        views.extend(below);
        let view = layout(&dialog(column(views)));
        let mut scene = Scene::with(&mut cx, view, host, |_| {});
        assert_eq!(scene.stop(), first);
        scene.press("tab");
        assert_eq!(scene.stop(), "Own");
    }
}

#[gpui::test]
fn the_page_comes_before_all_that_is_around_it(cx: &mut TestAppContext) {
    let mut above = tour(json!({}), two(), vec![button("lower", json!({}))]);
    let upper = sized(json!("100%"), json!(30), button("upper", json!({})));
    let items = above["view"]["items"].as_array_mut().unwrap();
    items.insert(0, upper);
    let scroll = json!({
        "type": "scroll_layout", "direction": "vertical", "view": tour(json!({}), two(), vec![]),
    });
    for (view, stops) in [
        (
            above,
            vec![
                "next label",
                "lower label",
                "controller",
                "upper label",
                "pager",
                "page: one text",
            ],
        ),
        (
            scroll,
            vec!["next label", "", "controller", "pager", "page: one text"],
        ),
    ] {
        let mut cx = cx.clone();
        let mut scene = Scene::open(&mut cx, layout(&dialog(view)));
        assert_eq!(scene.stop(), "page: one text");
        assert_eq!(scene.round(), stops);
    }
}

#[gpui::test]
fn tab_comes_to_the_controller_the_pager_and_the_page(cx: &mut TestAppContext) {
    let pages = tour(json!({}), two(), vec![]);
    let mut scene = Scene::open(cx, layout(&dialog(pages)));
    let first = ["next label", "controller", "pager", "page: one text"];
    assert_eq!(scene.round(), first);
    scene.press("shift-tab");
    assert_eq!(scene.stop(), "pager");
    scene.press("tab tab enter");
    scene.wait(0.6);
    let second = ["back label", "controller", "pager", "page: two text"];
    assert_eq!(scene.stop(), "page: two text");
    assert_eq!(scene.round(), second);
}

#[gpui::test]
fn a_pager_with_one_page_has_the_same_stops(cx: &mut TestAppContext) {
    let page = tour(json!({}), alone(), vec![]);
    let mut scene = Scene::open(cx, layout(&dialog(page)));
    let stops = ["pager", "page: one text", "ok label", "controller"];
    assert_eq!(scene.round(), stops);
}

#[gpui::test]
fn an_embedded_page_lies_between_the_stops_of_the_app(cx: &mut TestAppContext) {
    for (_, present) in &KINDS[1..] {
        let mut cx = cx.clone();
        let pages = tour(json!({}), two(), vec![]);
        let mut scene = Scene::open(&mut cx, layout(&present(pages)));
        let stops = [
            "next label",
            "Host",
            "controller",
            "pager",
            "page: one text",
        ];
        assert_eq!(scene.round(), stops);
    }
}

/// The scene that was measured has eight stops on its first page. Its second page has a scroll
/// area too, which the Web SDK stops at while nobody can see it.
#[gpui::test]
fn a_page_that_is_out_of_view_has_no_stop(cx: &mut TestAppContext) {
    let scroll = |name: &str| {
        let views = vec![
            label(&format!("{name} text")),
            button("done", json!({ "button_click": ["dismiss"] })),
            label("[First](https://example.com/a) or [Second](https://example.com/b)"),
        ];
        let view = json!({
            "type": "scroll_layout", "direction": "vertical", "view": column(views),
        });
        json!({ "identifier": name, "view": view })
    };
    let close = json!({
        "type": "image_button", "identifier": "close", "content_description": "Close",
        "image": { "type": "icon", "icon": "close", "color": hex("#000000") },
        "button_click": ["dismiss"],
    });
    let pages = tour(json!({}), vec![scroll("one"), scroll("two")], vec![close]);
    let mut scene = Scene::open(cx, layout(&dialog(pages)));
    let stops = [
        "",
        "done label",
        "First",
        "Second",
        "Close",
        "controller",
        "pager",
    ];
    let mut round = scene.round();
    assert_eq!(round.pop().as_deref(), Some("page: one text"));
    assert_eq!(round, stops);

    let start = scene.at("pages").center();
    scene.drag(start, point(px(-180.), px(0.)));
    scene.wait(0.6);
    let mut round = scene.round();
    assert_eq!(round.pop().as_deref(), Some("page: two text"));
    assert_eq!(round, stops);
}

/// Three pages that go on by themselves after a second, above two buttons.
fn story(is_timed: bool) -> Value {
    let time = if is_timed { lasts(1.) } else { json!({}) };
    let pages = ["one", "two", "three"].map(|name| page(name, time.clone()));
    let buttons = vec![
        turner("next", "pager_next"),
        turner("back", "pager_previous"),
    ];
    tour(json!({}), pages.into(), buttons)
}

#[gpui::test]
fn every_new_page_takes_the_focus(cx: &mut TestAppContext) {
    type Turn = fn(&mut Scene<'_>);
    let turns: [(&str, bool, Turn); 4] = [
        ("a click", false, |scene| scene.click("next")),
        ("a key", false, |scene| {
            while scene.stop() != "next label" {
                scene.press("tab");
            }
            scene.press("enter");
        }),
        ("a drag", false, |scene| {
            let start = scene.at("pages").center();
            scene.drag(start, point(px(-180.), px(0.)));
        }),
        ("the clock", true, |scene| scene.wait(0.7)),
    ];
    for (kind, present) in KINDS {
        for (what, is_timed, turn) in turns {
            let mut cx = cx.clone();
            let mut scene = Scene::settled(&mut cx, layout(&present(story(is_timed))));
            if kind != "dialog" {
                scene.click("host");
                assert_eq!(scene.stop(), "Host", "{kind}");
            }
            turn(&mut scene);
            assert_eq!(scene.stop(), "page: two text", "{what}, {kind}");
        }
    }
}

#[gpui::test]
fn the_focus_goes_with_the_page_without_motion_too(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    for (kind, present) in KINDS {
        let mut cx = cx.clone();
        let pages = tour(json!({}), two(), vec![]);
        let mut scene = Scene::settled(&mut cx, layout(&present(pages)));
        scene.press("tab enter");
        assert_eq!(scene.stop(), "page: two text", "{kind}");
        scene.click("back");
        assert_eq!(scene.stop(), "page: one text", "{kind}");
    }
}

#[gpui::test]
fn the_focus_stays_where_no_page_comes(cx: &mut TestAppContext) {
    let next = button("next", json!({ "button_click": ["pager_next"] }));
    let back = button("back", json!({ "button_click": ["pager_previous"] }));
    let pages = ["one", "two"].map(|name| page(name, json!({})));
    let view = tour(json!({}), pages.into(), vec![next, back]);
    let mut scene = Scene::settled(cx, layout(&dialog(view)));
    scene.click("back");
    assert_eq!(scene.stop(), "back label");
    let start = scene.at("pages").center();
    scene.drag(start, point(px(-30.), px(0.)));
    assert_eq!(shown(&mut scene), ["one text"]);
    assert_eq!(scene.stop(), "page: one text", "it was pressed");
    scene.click("next");
    scene.wait(0.6);
    scene.click("next");
    assert_eq!(shown(&mut scene), ["two text"]);
    assert_eq!(scene.stop(), "next label");
}

/// The Web SDK puts the focus back on the page when the way gets longer. A user who chooses an
/// answer by the keyboard would lose the place, and no page has changed.
#[gpui::test]
fn the_focus_stays_when_the_way_gets_longer(cx: &mut TestAppContext) {
    let leads = |to: Value| json!({ "branching": { "next_page": { "selectors": to } } });
    let next = json!([{
        "page_id": "two",
        "when_state_matches": { "key": "ready", "value": { "equals": true } },
    }]);
    let mut first = page_with("one", vec![setter("choose", "ready", json!(true))]);
    first["branching"] = leads(next)["branching"].clone();
    let pages = vec![first, page("two", leads(json!([])))];
    let mut view = tour(json!({}), pages, vec![]);
    view["branching"] = json!({ "pager_completions": [] });
    let mut scene = Scene::settled(cx, layout(&dialog(with_state(view))));
    assert_eq!(scene.stop(), "controller");
    scene.press("tab tab tab enter");
    assert_eq!(scene.stop(), "choose label");
    let start = scene.at("pages").center();
    scene.drag(start, point(px(-180.), px(0.)));
    assert_eq!(scene.stop(), "page: two text");
}

/// `inner` on a page of its own, after or before one with words.
fn around(mut inner: Value, is_first: bool) -> Value {
    inner["identifier"] = json!("inner tour");
    let inner = json!({ "identifier": "inner", "view": inner });
    let words = page("outer", json!({}));
    let pages = if is_first {
        vec![inner, words]
    } else {
        vec![words, inner]
    };
    tour(json!({}), pages, vec![turner("on", "pager_next")])
}

#[gpui::test]
fn of_several_pagers_the_innermost_and_the_last_one_opens_the_scene(cx: &mut TestAppContext) {
    let named = |one: &str, two: &str| {
        let pages = [one, two].map(|name| page(name, json!({})));
        let mut view = tour(json!({}), pages.into(), vec![turner(one, "pager_next")]);
        view["identifier"] = json!(one);
        view
    };
    let half = |view: Value| sized(json!("100%"), json!("50%"), view);
    let pair = list(
        "vertical",
        vec![half(named("up", "up2")), half(named("low", "low2"))],
    );
    let mut scene = Scene::open(cx, layout(&dialog(pair)));
    assert_eq!(scene.stop(), "page: low text");
    scene.click("up");
    assert_eq!(scene.stop(), "page: up2 text");
    scene.click("low");
    assert_eq!(scene.stop(), "page: low2 text");

    let nested = around(tour(json!({}), two(), vec![]), true);
    let mut scene = Scene::open(cx, layout(&dialog(nested)));
    assert_eq!(scene.stop(), "page: one text");
    scene.click("on");
    assert_eq!(scene.stop(), "page: outer text");
}

/// The Web SDK opens such a scene with the focus on the inner page, which nobody can see.
#[gpui::test]
fn a_pager_on_a_page_that_only_looks_in_takes_nothing(cx: &mut TestAppContext) {
    let nested = around(tour(json!({}), two(), vec![]), false);
    let mut scene = Scene::settled(cx, layout(&dialog(nested)));
    assert_eq!(scene.stop(), "page: outer text");
    let start = scene.at("outer text").center();
    let end = scene.pull(start, &[(-10., 0., 100), (-60., 0., 900)]);
    assert_eq!(scene.stop(), "page: outer text");
    scene.release(end);
    scene.wait(0.6);
    assert_eq!(scene.stop(), "page: outer text");
    scene.click("on");
    assert_eq!(scene.stop(), "page: one text");
    scene.wait(0.6);
    scene.press("tab");
    assert_eq!(scene.stop(), "controller", "it was the outer page");
}

#[gpui::test]
fn a_pager_that_appears_takes_the_focus(cx: &mut TestAppContext) {
    let pager = visible_when(tour(json!({}), two(), vec![]), "open", json!(true));
    let views = vec![
        sized(
            json!("100%"),
            json!(30),
            setter("show", "open", json!(true)),
        ),
        sized(json!("100%"), json!("100%"), pager),
    ];
    let view = with_state(list("vertical", views));
    let mut scene = Scene::settled(cx, layout(&dialog(view)));
    assert_eq!(scene.stop(), "show label");
    scene.press("enter");
    assert_eq!(scene.stop(), "page: one text");
}

#[gpui::test]
fn a_press_puts_the_focus_on_what_is_under_the_pointer(cx: &mut TestAppContext) {
    for (kind, present) in KINDS {
        let mut cx = cx.clone();
        let view = tour(json!({}), alone(), vec![label("below")]);
        let mut scene = Scene::settled(&mut cx, layout(&present(view)));
        scene.click("ok");
        assert_eq!(scene.stop(), "ok label", "{kind}");
        scene.click("one text");
        assert_eq!(scene.stop(), "page: one text", "{kind}");
        scene.click("below");
        assert_eq!(scene.stop(), "controller", "{kind}");
    }
}

/// The Web SDK does so for a modal with a shade. After the others it leaves the focus nowhere.
#[gpui::test]
fn the_app_gets_the_focus_back_when_the_scene_closes(cx: &mut TestAppContext) {
    let close = button("close", json!({ "button_click": ["dismiss"] }));
    for (kind, present) in KINDS {
        for keys in ["escape", "tab enter"] {
            // Escape is no way out of a part of the page.
            if (kind, keys) == ("embedded", "escape") {
                continue;
            }
            let mut cx = cx.clone();
            let mut pages = two();
            pages[0] = page_with("one", vec![close.clone()]);
            let view = tour(json!({}), pages, vec![]);
            let mut scene = Scene::settled(&mut cx, layout(&present(view)));
            assert_eq!(scene.stop(), "page: one text", "{kind}");
            scene.press(keys);
            scene.wait(0.6);
            assert!(scene.is_dismissed(), "{keys}, {kind}");
            assert_eq!(scene.stop(), "Host", "{keys}, {kind}");
        }
    }
}

#[gpui::test]
fn a_scene_that_closes_as_soon_as_it_shows_takes_nothing(cx: &mut TestAppContext) {
    for mut pages in [alone(), two()] {
        let mut cx = cx.clone();
        pages[0]["display_outcomes"] = json!([{ "type": "dismiss" }]);
        let view = tour(json!({}), pages, vec![]);
        let mut scene = Scene::open(&mut cx, layout(&dialog(view)));
        assert_eq!(scene.stop(), "Host");
        scene.wait(0.6);
        assert!(scene.is_dismissed());
        assert_eq!(scene.stop(), "Host");
    }
}

#[gpui::test]
fn a_button_that_turns_the_page_and_closes_gives_the_focus_back(cx: &mut TestAppContext) {
    let leave = button(
        "leave",
        json!({ "button_click": ["pager_next", "dismiss"] }),
    );
    let mut pages = two();
    pages[0] = page_with("one", vec![leave]);
    let mut scene = Scene::settled(cx, layout(&dialog(tour(json!({}), pages, vec![]))));
    scene.click("leave");
    assert!(scene.has("two text") && !scene.is_dismissed());
    assert_eq!(scene.stop(), "Host");
    scene.wait(0.6);
    assert!(scene.is_dismissed());
    assert_eq!(scene.stop(), "Host");
}

/// A story in the page of an app, and a dialog over it.
struct Both {
    story: Entity<SceneView>,
    dialog: Entity<SceneView>,
}

impl Render for Both {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(self.story.clone())
            .child(self.dialog.clone())
    }
}

#[gpui::test]
fn nothing_takes_the_focus_out_of_an_open_dialog(cx: &mut TestAppContext) {
    cx.update(airship_scene_view::init);
    let (both, cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let mut open = |scene: Value| {
            let options = SceneOptions::new("seed", window);
            let host = Rc::new(Host::default());
            cx.new(|cx| SceneView::new(layout(&scene).into(), options, host, window, cx))
        };
        Both {
            story: open(slot(story(true))),
            dialog: open(dialog(two_buttons())),
        }
    });
    let has_focus = |scene: &Entity<SceneView>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| scene.focus_handle(cx).contains_focused(window, cx))
    };
    let (story, dialog) = both.read_with(cx, |both, _| (both.story.clone(), both.dialog.clone()));
    cx.run_until_parked();
    assert!(has_focus(&dialog, cx));
    cx.simulate_keystrokes("tab");
    for _ in 0..15 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("two text").is_some(), "the story went on");
    assert!(has_focus(&dialog, cx));
    assert!(!has_focus(&story, cx));
}

/// A press beside the controls takes the focus from them and from the app, and the next stop is
/// the one beside the pressed place. Escape is not for the scene then.
#[gpui::test]
fn the_tab_key_goes_on_from_a_press_beside_the_controls(cx: &mut TestAppContext) {
    let view = || {
        let boxed = json!({ "type": "container", "items": [{
            "position": { "horizontal": "center", "vertical": "center" },
            "size": { "width": "auto", "height": "auto" },
            "view": label("in a box"),
        }] });
        let views = [
            button("first", json!({})),
            label("words"),
            button("second", json!({})),
            boxed,
            button("third", json!({})),
        ];
        let half = views.map(|view| sized(json!("50%"), json!("auto"), view));
        list("vertical", half.to_vec())
    };
    let cases = [
        ("words", "second label", "first label"),
        ("in a box", "third label", "second label"),
    ];
    for scene_of in [low, slot] {
        for (pressed, next, before) in cases {
            for (key, expected) in [("tab", next), ("shift-tab", before)] {
                let mut scene = Scene::settled(cx, layout(&scene_of(view())));
                scene.click("third");
                assert_eq!(scene.stop(), "third label");
                scene.click(pressed);
                assert_eq!(scene.stop(), "", "{pressed}");
                scene.press(key);
                assert_eq!(scene.stop(), expected, "{key} after {pressed}");
            }
        }

        let mut scene = Scene::settled(cx, layout(&scene_of(view())));
        scene.click("second");
        let empty = scene.at("panel").top_right() + point(px(-20.), px(20.));
        scene.click_at(empty);
        assert_eq!(scene.stop(), "");
        scene.press("escape");
        assert!(!scene.is_dismissed());
        scene.press("tab");
        assert_eq!(scene.stop(), "first label", "after an empty place");
    }
}
