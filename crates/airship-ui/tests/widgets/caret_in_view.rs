//! How far the areas around a text field scroll to its caret, against what Edge 159 does with
//! fields in Segoe UI of 20 px with rows of 30 px.

use airship_ui::{FocusScope, ScrollArea, ScrollState, ScrollbarWidth, TextInput, TextInputEvent};
use gpui::{
    AppContext, Axis, ClipboardItem, Entity, EntityInputHandler, Focusable, IntoElement, Modifiers,
    ParentElement, Styled, TestAppContext, VisualTestContext, div, point, px,
};

use crate::stage;

/// Our caret is a pixel wider than the one of Edge.
const NEAR: f32 = 1.5;
const ROWS: &str = "row 0\nrow 1\nrow 2\nrow 3\nrow 4\nrow 5\nrow 6\nrow 7\nrow 8\nrow 9";
const AXES: [Axis; 3] = [Axis::Vertical, Axis::Horizontal, Axis::Vertical];
/// Where the outer area shows all of the inner one.
const OUTER: f32 = 300.;

#[derive(Clone)]
struct Page {
    input: Entity<TextInput>,
    size: [f32; 2],
    /// One down, one sideways in it, and one down around both.
    areas: [ScrollState; 3],
}

/// Puts a field 400 px down in an area of 300 by 200 px, which is 300 px down in another one.
fn page<'a>(
    cx: &'a mut TestAppContext,
    is_multi_line: bool,
    size: [f32; 2],
    text: &str,
) -> (Page, &'a mut VisualTestContext) {
    let (stage, cx) = stage(
        cx,
        |window, cx| Page {
            input: cx.new(|cx| {
                if is_multi_line {
                    TextInput::multi_line(window, cx)
                } else {
                    TextInput::single_line(window, cx)
                }
            }),
            size,
            areas: [(); 3].map(|()| ScrollState::new(cx)),
        },
        |page, window, cx| {
            let gap = |height| div().flex_none().h(px(height));
            let around = |width, height| div().flex().flex_col().flex_none().w(width).h(height);
            let [down, sideways, outer] = ["down", "sideways", "outer"];
            let area = |id, at: usize| {
                ScrollArea::new(id, AXES[at], &page.areas[at], window, cx)
                    .bar_width(ScrollbarWidth::None)
            };
            let [width, height] = page.size.map(px);
            let content = div()
                .flex_none()
                .w(width)
                .child(gap(400.))
                .child(around(width, height).child(page.input.clone()))
                .child(gap(600.));
            let content = area(sideways, 1).child(content);
            let inner = area(down, 0).child(div().flex_none().w_full().child(content));
            let content = div()
                .flex_none()
                .child(gap(300.))
                .child(around(px(300.), px(200.)).child(inner))
                .child(gap(600.));
            around(px(300.), px(200.))
                .focus_scope()
                .font_family("Segoe UI")
                .text_size(px(20.))
                .line_height(px(30.))
                .child(area(outer, 2).child(content))
                .into_any_element()
        },
    );
    let page = stage.read_with(cx, |stage, _| stage.state.clone());
    page.input.update(cx, |input, cx| {
        input.set_style(|style| style.h_full(), cx);
        input.set_text(text, cx);
    });
    let focus = page.input.read_with(cx, |input, cx| input.focus_handle(cx));
    crate::focus(cx, &focus);
    (page, cx)
}

impl Page {
    fn gone(&self) -> [f32; 3] {
        let at = |at: usize| match (AXES[at], self.areas[at].handle().offset()) {
            (Axis::Vertical, offset) => -offset.y.as_f32(),
            (Axis::Horizontal, offset) => -offset.x.as_f32(),
        };
        [at(0), at(1), at(2)]
    }

    fn scroll_to(&self, wanted: [f32; 3], cx: &mut VisualTestContext) {
        cx.run_until_parked();
        let gone = self.gone();
        cx.update(|window, _| {
            for at in 0..3 {
                self.areas[at].scroll_by(AXES[at], wanted[at] - gone[at], window);
            }
        });
        cx.run_until_parked();
        assert_eq!(self.gone(), wanted, "where it starts");
    }

    /// Does `act` where the areas are `from`, and tells what is wrong with where they are then.
    fn check(
        &self,
        name: &str,
        [from, wanted]: [[f32; 3]; 2],
        cx: &mut VisualTestContext,
        act: impl FnOnce(&mut VisualTestContext),
    ) -> Option<String> {
        self.scroll_to(from, cx);
        act(cx);
        cx.run_until_parked();
        let gone = self.gone();
        let is_near = gone.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= NEAR);
        (!is_near).then(|| format!("{name} from {from:?}: {gone:?}, Edge {wanted:?}"))
    }
}

/// Where only the area next to the field scrolls.
fn down(from: f32, to: f32) -> [[f32; 3]; 2] {
    [[from, 0., OUTER], [to, 0., OUTER]]
}

fn report(wrong: Vec<Option<String>>) {
    let all = wrong.len();
    let wrong: Vec<_> = wrong.into_iter().flatten().collect();
    let count = wrong.len();
    assert!(wrong.is_empty(), "{count} of {all}:\n{}", wrong.join("\n"));
}

#[test]
fn an_area_scrolls_to_the_caret_of_a_line_when_that_is_used() {
    let mut cx = crate::kerning::directwrite();
    let (page, cx) = page(&mut cx, false, [200., 40.], "boats");
    let mut wrong = Vec::new();
    // What is in view stays where it is.
    for (from, to) in [
        (50., 234.),
        (200., 234.),
        (225., 234.),
        (235., 235.),
        (300., 300.),
        (410., 407.),
        (425., 407.),
        (500., 407.),
        (700., 407.),
    ] {
        let mut check = |name, act: fn(&mut VisualTestContext)| {
            cx.simulate_keystrokes("end");
            wrong.push(page.check(name, down(from, to), cx, act));
        };
        check("a letter", |cx| cx.simulate_input("x"));
        check("left", |cx| cx.simulate_keystrokes("left"));
        check("home", |cx| cx.simulate_keystrokes("home"));
        check("shift-left", |cx| cx.simulate_keystrokes("shift-left"));
        check("backspace", |cx| cx.simulate_keystrokes("backspace"));
        check("paste", |cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("p".to_owned()));
            cx.simulate_keystrokes("ctrl-v");
        });
        let input = page.input.clone();
        wrong.push(page.check("composing", down(from, to), cx, |cx| {
            input.update_in(cx, |input, window, cx| {
                input.replace_and_mark_text_in_range(None, "pq", Some(2..2), window, cx);
                input.unmark_text(window, cx);
            });
        }));
        cx.simulate_keystrokes("home");
        let at_start = |cx: &mut VisualTestContext| cx.simulate_keystrokes("backspace");
        wrong.push(page.check("nothing to erase", down(from, to), cx, at_start));
    }
    page.input.update(cx, |input, cx| {
        input.set_text("boats", cx);
        input.set_max_length(Some(5), cx);
    });
    let letter = |cx: &mut VisualTestContext| cx.simulate_input("x");
    wrong.push(page.check("a letter too many", down(50., 234.), cx, letter));
    report(wrong);
}

/// An app can correct what is typed, such as to capital letters.
#[test]
fn an_area_scrolls_to_the_caret_when_the_app_sets_the_text_in_its_change_handler() {
    let mut cx = crate::kerning::directwrite();
    let (page, cx) = page(&mut cx, false, [200., 40.], "boats");
    let _handler = cx.update(|_, cx| {
        cx.subscribe(&page.input, |input, event, cx| {
            if matches!(event, TextInputEvent::Changed) {
                input.update(cx, |input, cx| {
                    let text = input.text().to_uppercase();
                    input.set_text(&text, cx);
                });
            }
        })
    });
    let mut wrong = Vec::new();
    for (from, to) in [(50., 234.), (300., 300.), (700., 407.)] {
        cx.simulate_keystrokes("end");
        let letter = |cx: &mut VisualTestContext| cx.simulate_input("x");
        wrong.push(page.check("a letter", down(from, to), cx, letter));
        let undo = |cx: &mut VisualTestContext| cx.simulate_keystrokes("ctrl-z");
        wrong.push(page.check("undo", down(from, from), cx, undo));
    }
    report(wrong);
}

#[test]
fn an_area_stays_when_the_caret_is_not_used() {
    let mut cx = crate::kerning::directwrite();
    let (page, cx) = page(&mut cx, false, [200., 40.], "boats");
    let mut wrong = Vec::new();
    for from in [50., 225., 425., 700.] {
        for (before, keys) in [
            ("end", "end"),
            ("end", "right"),
            ("home", "left"),
            ("home", "home"),
            ("end", "ctrl-a"),
            ("ctrl-a", "ctrl-c"),
            ("end", "escape"),
            ("end x", "ctrl-z"),
            ("home shift-right shift-right", "ctrl-x"),
            ("end", "ctrl-x"),
        ] {
            page.input
                .update(cx, |input, cx| input.set_text("boats", cx));
            cx.simulate_keystrokes(before);
            let press = |cx: &mut VisualTestContext| cx.simulate_keystrokes(keys);
            wrong.push(page.check(keys, down(from, from), cx, press));
        }
        let input = page.input.clone();
        wrong.push(page.check("a text of the app", down(from, from), cx, |cx| {
            input.update(cx, |input, cx| input.set_text("other", cx));
        }));
    }
    // The first shows the upper 15 px of the field, the other one the lower 30.
    for (from, y) in [(215., 190.), (410., 10.)] {
        cx.simulate_keystrokes("end");
        wrong.push(page.check("a click", down(from, from), cx, |cx| {
            cx.simulate_click(point(px(30.), px(y)), Modifiers::none());
        }));
        let text = page.input.read_with(cx, |input, _| input.text().to_owned());
        let caret = page.input.update_in(cx, |input, window, cx| {
            let selection = input.selected_text_range(true, window, cx);
            selection.expect("a caret").range.start
        });
        assert!(caret < text.len(), "the click puts the caret");
    }
    report(wrong);
}

#[test]
fn an_area_scrolls_to_the_row_of_the_caret_and_not_to_its_field() {
    let mut cx = crate::kerning::directwrite();
    let (page, cx) = page(&mut cx, true, [200., 300.], ROWS);
    let mut wrong = Vec::new();
    for (row, places) in [
        (
            0,
            [
                (0., 228.),
                (250., 250.),
                (340., 340.),
                (420., 401.),
                (800., 401.),
            ],
        ),
        (
            5,
            [
                (0., 378.),
                (340., 378.),
                (420., 420.),
                (560., 551.),
                (800., 551.),
            ],
        ),
        (
            9,
            [
                (0., 498.),
                (420., 498.),
                (560., 560.),
                (720., 671.),
                (800., 671.),
            ],
        ),
    ] {
        for (from, to) in places {
            page.input.update(cx, |input, cx| input.set_text(ROWS, cx));
            cx.simulate_keystrokes("ctrl-home");
            for _ in 0..row {
                cx.simulate_keystrokes("down");
            }
            let letter = |cx: &mut VisualTestContext| cx.simulate_input("x");
            wrong.push(page.check(&format!("row {row}"), down(from, to), cx, letter));
        }
    }
    // A page key puts the row of the caret at the top.
    for (before, key, from, to) in [
        ("ctrl-home", "pagedown", 100., 641.),
        ("ctrl-home", "pagedown", 420., 641.),
        ("ctrl-end", "pageup", 400., 431.),
        ("ctrl-end", "pageup", 800., 431.),
    ] {
        page.input.update(cx, |input, cx| input.set_text(ROWS, cx));
        cx.simulate_keystrokes(before);
        let press = |cx: &mut VisualTestContext| cx.simulate_keystrokes(key);
        wrong.push(page.check(key, down(from, to), cx, press));
    }
    report(wrong);
}

#[test]
fn a_field_that_scrolls_itself_does_so_first() {
    let mut cx = crate::kerning::directwrite();
    let (page, cx) = page(&mut cx, true, [200., 90.], ROWS);
    let mut wrong = Vec::new();
    let letter = |cx: &mut VisualTestContext| cx.simulate_input("x");
    // Edge scrolls the field to the end of the letters, 2 px before the end of the row, and so
    // the area 2 px further.
    for (from, to) in [(100., 288.), (200., 288.), (300., 300.), (480., 461.)] {
        cx.simulate_keystrokes("ctrl-end");
        wrong.push(page.check("the last row", down(from, to), cx, letter));
    }
    cx.simulate_keystrokes("ctrl-home");
    let press = |cx: &mut VisualTestContext| cx.simulate_keystrokes("pagedown");
    wrong.push(page.check("pagedown", down(350., 400.), cx, press));
    // With shift it goes no further than it takes to see it, in the field too.
    for (from, to) in [(50., 288.), (300., 300.)] {
        cx.simulate_keystrokes("ctrl-home");
        let press = |cx: &mut VisualTestContext| cx.simulate_keystrokes("shift-pagedown");
        wrong.push(page.check("shift-pagedown", down(from, to), cx, press));
    }
    report(wrong);
}

#[test]
fn every_area_around_a_field_scrolls_to_its_caret() {
    let mut cx = crate::kerning::directwrite();
    let text = "boats and lanterns and boats and lanterns";
    // Sideways it is 96 px in Edge, where the bar of the area takes 15 px of what shows.
    let mut wrong = Vec::new();
    let letter = |cx: &mut VisualTestContext| cx.simulate_input("x");
    let (page, cx) = page(&mut cx, false, [500., 40.], text);
    for (keys, from, wanted) in [
        ("home", [300., 0., 0.], [300., 0., 234.]),
        ("home", [50., 0., 0.], [234., 0., 300.]),
        ("home", [700., 0., 0.], [407., 0., 127.]),
        ("home", [700., 0., 150.], [407., 0., 150.]),
        ("home", [300., 0., 450.], [300., 0., 407.]),
        ("home", [50., 0., 560.], [234., 0., 473.]),
        ("home", [700., 0., 560.], [407., 0., 300.]),
        ("end", [300., 0., 300.], [300., 81., 300.]),
        ("end", [50., 0., 560.], [234., 81., 473.]),
    ] {
        page.input.update(cx, |input, cx| input.set_text(text, cx));
        cx.simulate_keystrokes(keys);
        wrong.push(page.check(keys, [from, wanted], cx, letter));
    }
    cx.simulate_keystrokes("end");
    let home = |cx: &mut VisualTestContext| cx.simulate_keystrokes("home");
    wrong.push(page.check("back", [[300., 81., 300.], [300., 0., 300.]], cx, home));
    report(wrong);
}

/// An area without the field does not take the caret of another one for its own.
#[test]
fn an_area_beside_a_field_stays() {
    let mut cx = crate::kerning::directwrite();
    let (stage, cx) = stage(
        &mut cx,
        |window, cx| Page {
            input: cx.new(|cx| TextInput::single_line(window, cx)),
            size: [200., 40.],
            areas: [(); 3].map(|()| ScrollState::new(cx)),
        },
        |page, window, cx| {
            let area = |id, at: usize| {
                let area = ScrollArea::new(id, Axis::Vertical, &page.areas[at], window, cx);
                let area = area.child(div().flex_none().h(px(500.)));
                div().flex().flex_col().h(px(100.)).child(area)
            };
            let [before, after] = [area("before", 0), area("after", 2)];
            div()
                .focus_scope()
                .child(before)
                .child(page.input.clone())
                .child(after)
                .into_any_element()
        },
    );
    let page = stage.read_with(cx, |stage, _| stage.state.clone());
    let focus = page.input.read_with(cx, |input, cx| input.focus_handle(cx));
    crate::focus(cx, &focus);
    for from in [0., 200.] {
        cx.update(|window, _| {
            for at in [0, 2] {
                page.areas[at].scroll_by(Axis::Vertical, from, window);
            }
        });
        cx.simulate_input("x");
        cx.run_until_parked();
        assert_eq!(page.gone(), [from, 0., from]);
    }
}
