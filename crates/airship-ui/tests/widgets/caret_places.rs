//! Where the caret and the selection of a text field are, against what Edge does with the same
//! fonts.

use std::fmt::Debug;

use airship_ui::{FocusScope, InputColors, TextInput};
use gpui::{
    AppContext, Entity, EntityInputHandler, Focusable, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, ParentElement, Point, Styled, TestAppContext, TextAlign, VisualTestContext,
    div, point, px,
};

use crate::stage;

const ROW: f32 = 30.;
/// Edge and GPUI round the places of letters in different ways.
const NEAR: f32 = 1.5;

/// A row, and from where to where in it.
type Stretch = (usize, [f32; 2]);

struct Case {
    text: String,
    is_rtl: bool,
    width: f32,
    align: TextAlign,
    letter_spacing: f32,
    clicks: Vec<(usize, [f32; 2], usize)>,
    /// Each with the row and the place in it where the button went down.
    drags: Vec<((usize, f32), Stretch, [usize; 2])>,
    doubles: Vec<(usize, [f32; 2], [usize; 2])>,
    carets: Vec<(usize, usize, f32)>,
    ends: Vec<(usize, [usize; 2])>,
    keys: Vec<(usize, Vec<Option<usize>>)>,
    over: Vec<([usize; 2], [usize; 2])>,
    selected: Vec<([usize; 2], Vec<Stretch>)>,
}

fn number<T: std::str::FromStr<Err: Debug>>(text: &str) -> T {
    text.parse().expect(text)
}

fn split(text: &str, by: &str) -> [String; 2] {
    let (left, right) = text.split_once(by).expect(text);
    [left.to_owned(), right.to_owned()]
}

/// As in "1:20..35".
fn stretch(text: &str) -> Stretch {
    let [row, xs] = split(text, ":");
    (number(&row), split(&xs, "..").map(|x| number(&x)))
}

fn cases() -> Vec<Case> {
    let mut cases: Vec<Case> = Vec::new();
    for line in include_str!("../fixtures/caret_places.txt").lines() {
        let Some((kind, rest)) = line.split_once(": ").filter(|_| !line.starts_with('#')) else {
            continue;
        };
        if kind == "text" {
            let parts: Vec<_> = rest.split('|').collect();
            let is_rtl = parts[1] == "rtl";
            let look = parts.get(4).copied().unwrap_or_default();
            cases.push(Case {
                text: parts[0].replace("\\n", "\n").replace("\\t", "\t"),
                is_rtl,
                width: number(parts[2]),
                align: match look {
                    "center" => TextAlign::Center,
                    "right" => TextAlign::Right,
                    _ if is_rtl => TextAlign::Right,
                    _ => TextAlign::Left,
                },
                letter_spacing: look.strip_prefix("spaced ").map_or(0., number),
                clicks: Vec::new(),
                drags: Vec::new(),
                doubles: Vec::new(),
                carets: Vec::new(),
                ends: Vec::new(),
                keys: Vec::new(),
                over: Vec::new(),
                selected: Vec::new(),
            });
            continue;
        }
        let case = cases.last_mut().expect("a text comes first");
        let range = |text: &str| split(text, "-").map(|it| number(&it));
        let (pressed_at, rest) = match rest.split_once('>') {
            Some((pressed_at, drags)) if kind == "drags" => {
                let (row, x) = pressed_at.split_once(':').unwrap_or(("0", pressed_at));
                ((number(row), number(x)), drags)
            }
            _ => ((0, 0.), rest),
        };
        for item in rest.split(' ').filter(|it| !it.is_empty()) {
            match kind {
                "clicks" => {
                    let [place, offset] = split(item, ">");
                    let (row, xs) = stretch(&place);
                    case.clicks.push((row, xs, number(&offset)));
                }
                "drags" => {
                    let [place, selected] = split(item, ">");
                    case.drags
                        .push((pressed_at, stretch(&place), range(&selected)));
                }
                "doubles" => {
                    let [place, selected] = split(item, ">");
                    let (row, xs) = stretch(&place);
                    case.doubles.push((row, xs, range(&selected)));
                }
                "carets" => {
                    let [offset, place] = split(item, ">");
                    let [row, x] = split(&place, ":");
                    case.carets
                        .push((number(&offset), number(&row), number(&x)));
                }
                "ends" => {
                    let [row, ends] = split(item, ":");
                    let ends = split(&ends, "/").map(|it| number(&it));
                    case.ends.push((number(&row), ends));
                }
                "keys" => {
                    let [offset, places] = split(item, ">");
                    let places = places.split('/').map(|it| it.parse().ok()).collect();
                    case.keys.push((number(&offset), places));
                }
                "over" => {
                    let [selected, places] = split(item, ">");
                    let places = split(&places, "/").map(|it| number(&it));
                    case.over.push((range(&selected), places));
                }
                "selected" => {
                    let [selected, areas] = split(item, ">");
                    case.selected
                        .push((range(&selected), areas.split(',').map(stretch).collect()));
                }
                _ => panic!("{line}"),
            }
        }
    }
    cases
}

impl Case {
    fn name(&self) -> String {
        let direction = if self.is_rtl { "rtl" } else { "ltr" };
        format!("{:?} {direction}", self.text)
    }

    fn field<'a>(
        &self,
        cx: &'a mut TestAppContext,
    ) -> (Entity<TextInput>, &'a mut VisualTestContext) {
        let is_multi_line = self.width < 200. || self.text.contains('\t');
        let (stage, cx) = stage(
            cx,
            |window, cx| {
                let input = cx.new(|cx| {
                    if is_multi_line {
                        TextInput::multi_line(window, cx)
                    } else {
                        TextInput::single_line(window, cx)
                    }
                });
                window.focus(&input.focus_handle(cx), cx);
                input
            },
            |input, _, _| {
                div()
                    .focus_scope()
                    .font_family("Segoe UI")
                    .text_size(px(20.))
                    .line_height(px(ROW))
                    .child(input.clone())
                    .into_any_element()
            },
        );
        let input = stage.read_with(cx, |stage, _| stage.state.clone());
        let (width, align) = (self.width, self.align);
        input.update(cx, |input, cx| {
            input.set_rtl(self.is_rtl, cx);
            input.set_letter_spacing(px(self.letter_spacing), cx);
            input.set_style(
                |style| {
                    let style = style.w(px(width)).h(px(ROW * 8.));
                    let style = if is_multi_line {
                        style
                    } else {
                        style.h(px(ROW))
                    };
                    style.text_align(align)
                },
                cx,
            );
            input.set_text(&self.text, cx);
        });
        cx.run_until_parked();
        (input, cx)
    }
}

fn at(row: usize, x: f32) -> Point<gpui::Pixels> {
    point(px(x), px(ROW * (row as f32 + 0.5)))
}

fn selection(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> [usize; 2] {
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            let selection = input.selected_text_range(true, window, cx);
            let range = selection.expect("the field takes text").range;
            [range.start, range.end]
        })
    })
}

fn select(input: &Entity<TextInput>, [from, to]: [usize; 2], cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        input.update(cx, |input, cx| {
            input.set_selected_text_range(from..to, window, cx);
        });
    });
    cx.run_until_parked();
}

/// The boxes of this colour, each with its row and its ends.
fn painted(color: gpui::Hsla, cx: &mut VisualTestContext) -> Vec<Stretch> {
    let quads = cx.update(|window, _| window.painted_quads());
    let quads = quads.iter().filter(|it| it.background == color.into());
    let places = quads.map(|it| {
        let (left, top) = (it.bounds.left().0 / 2., it.bounds.top().0 / 2.);
        let right = left + it.bounds.size.width.0 / 2.;
        ((top / ROW).round() as usize, [left, right])
    });
    places.collect()
}

/// Runs `check` on every case and tells all that differs.
fn compare(check: impl Fn(&Case, &Entity<TextInput>, &mut VisualTestContext) -> Vec<String>) {
    let mut wrong = Vec::new();
    for case in cases() {
        let mut cx = crate::kerning::directwrite();
        let (input, cx) = case.field(&mut cx);
        let name = case.name();
        let found = check(&case, &input, cx);
        wrong.extend(found.into_iter().map(|it| format!("{name}: {it}")));
    }
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn a_click_puts_the_caret_where_edge_puts_it() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (row, [first, last], wanted) in &case.clicks {
            // Not where a place begins or ends, which is a fraction of a pixel apart.
            let xs = [first + 0.6, last - 0.6]
                .into_iter()
                .filter(|_| first < last);
            for x in xs {
                cx.simulate_click(at(*row, x), Modifiers::none());
                cx.run_until_parked();
                let found = selection(input, cx);
                if found != [*wanted; 2] {
                    wrong.push(format!("row {row} x {x}: {found:?}, not {wanted}"));
                }
            }
        }
        wrong
    });
}

#[test]
fn a_double_click_selects_what_it_selects_in_edge() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (row, [first, last], wanted) in &case.doubles {
            // These places are so far apart that the edges between letters can lie anywhere.
            for x in [first, last].into_iter().filter(|_| first < last) {
                cx.simulate_event(MouseDownEvent {
                    position: at(*row, *x),
                    button: MouseButton::Left,
                    click_count: 2,
                    ..Default::default()
                });
                cx.run_until_parked();
                let found = selection(input, cx);
                if found != *wanted {
                    wrong.push(format!("row {row} x {x}: {found:?}, not {wanted:?}"));
                }
            }
        }
        wrong
    });
}

#[test]
fn a_drag_selects_what_it_selects_in_edge() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for ((from_row, from_x), (row, [first, last]), wanted) in &case.drags {
            let is_one = first == last;
            for x in [first, last].into_iter().skip(is_one.into()) {
                let mut drag = |x: f32| {
                    let from = at(*from_row, *from_x);
                    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
                    cx.simulate_mouse_move(at(*row, x), MouseButton::Left, Modifiers::none());
                    cx.simulate_mouse_up(at(*row, x), MouseButton::Left, Modifiers::none());
                    cx.run_until_parked();
                    selection(input, cx)
                };
                // The edge between two letters can be up to this far away.
                if [0., 2., -2.].iter().all(|by| drag(x + by) != *wanted) {
                    let found = drag(*x);
                    wrong.push(format!(
                        "from {from_row}:{from_x} to {row}:{x}: {found:?}, not {wanted:?}"
                    ));
                }
            }
        }
        wrong
    });
}

#[test]
fn the_caret_is_drawn_where_edge_draws_it() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (offset, row, x) in &case.carets {
            select(input, [*offset; 2], cx);
            let found = painted(gpui::black(), cx);
            // The last caret of an empty field stays inside of it.
            let is_near = |found: &Stretch| {
                found.0 == *row && (found.1[0] - x.min(case.width - 2.)).abs() < NEAR
            };
            if found.len() != 1 || !is_near(&found[0]) {
                wrong.push(format!("{offset}: {found:?}, not row {row} x {x}"));
            }
        }
        wrong
    });
}

#[test]
fn a_selection_is_marked_where_edge_marks_it() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (range, wanted) in &case.selected {
            select(input, *range, cx);
            let mut found = painted(InputColors::default().selection, cx);
            for (_, ends) in &mut found {
                // The field cuts off what stands out.
                *ends = ends.map(|x| x.clamp(0., case.width));
            }
            found.sort_by(|a, b| a.partial_cmp(b).expect("numbers"));
            let is_near = |(a, b): (&Stretch, &Stretch)| {
                a.0 == b.0 && (0..2).all(|ix| (a.1[ix] - b.1[ix]).abs() < NEAR)
            };
            if found.len() != wanted.len() || !found.iter().zip(wanted).all(is_near) {
                wrong.push(format!("{range:?}: {found:?}, not {wanted:?}"));
            }
        }
        wrong
    });
}

#[test]
fn home_and_end_go_where_they_go_in_edge() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (row, wanted) in &case.ends {
            for (key, wanted) in ["home", "end"].into_iter().zip(wanted) {
                let from = case.carets.iter().find(|it| it.1 == *row);
                let from = from.expect("a place in the row").0;
                select(input, [from; 2], cx);
                // The second press finds the caret at the end of the row, and leaves it there.
                for press in 1..=2 {
                    cx.simulate_keystrokes(key);
                    let found = selection(input, cx);
                    if found != [*wanted; 2] {
                        wrong.push(format!("row {row} {key} {press}: {found:?}, not {wanted}"));
                    }
                }
            }
        }
        wrong
    });
}

#[test]
fn keys_go_where_they_go_in_edge() {
    let keys = [
        "home",
        "end",
        "left",
        "right",
        "up",
        "down",
        "ctrl-left",
        "ctrl-right",
    ];
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (from, places) in &case.keys {
            for (key, wanted) in keys.iter().zip(places) {
                let Some(wanted) = wanted else {
                    continue;
                };
                select(input, [*from; 2], cx);
                cx.simulate_keystrokes(key);
                let found = selection(input, cx);
                if found != [*wanted; 2] {
                    wrong.push(format!("{key} from {from}: {found:?}, not {wanted}"));
                }
            }
        }
        wrong
    });
}

#[test]
fn left_and_right_leave_a_selection_at_the_end_that_edge_takes() {
    compare(|case, input, cx| {
        let mut wrong = Vec::new();
        for (range, places) in &case.over {
            for (key, wanted) in ["left", "right"].into_iter().zip(places) {
                select(input, *range, cx);
                cx.simulate_keystrokes(key);
                let found = selection(input, cx);
                if found != [*wanted; 2] {
                    wrong.push(format!("{key} over {range:?}: {found:?}, not {wanted}"));
                }
            }
        }
        wrong
    });
}
