use airship_ui::{FocusRing, FocusScope, RichText, SpanStyle, TextSpan};
use gpui::{
    Entity, InteractiveElement, IntoElement, Modifiers, ParentElement, SharedString, Styled,
    TestAppContext, VisualTestContext, div, point, px, relative,
};

use crate::{Stage, press, stage};

/// Every character is 6 px wide at this size in GPUI's test text system.
const FONT: f32 = 10.;
const LINE: f32 = 20.;

struct Page {
    spans: Vec<TextSpan>,
    max_lines: usize,
    centered: bool,
    opened: Vec<SharedString>,
}

fn page(
    cx: &mut TestAppContext,
    spans: Vec<TextSpan>,
    centered: bool,
) -> (Entity<Stage<Page>>, &mut VisualTestContext) {
    stage(
        cx,
        move |_, _| Page {
            spans,
            max_lines: usize::MAX,
            centered,
            opened: Vec::new(),
        },
        |page, _, cx| {
            let text = RichText::new("text", page.spans.clone())
                .max_lines(page.max_lines)
                .on_link(
                    cx.listener(|stage: &mut Stage<Page>, link: &SharedString, _, _| {
                        stage.state.opened.push(link.clone());
                    }),
                );
            let text = if page.centered {
                text.text_center()
            } else {
                text
            };
            div()
                .focus_scope()
                .flex()
                .flex_col()
                .w(px(120.))
                .text_size(px(FONT))
                .line_height(relative(LINE / FONT))
                .child(div().debug_selector(|| "text".into()).child(text))
                .into_any_element()
        },
    )
}

fn span(text: &str) -> TextSpan {
    TextSpan::new(text.to_owned(), SpanStyle::default())
}

fn link(text: &str, target: &str, bold: bool) -> TextSpan {
    let style = SpanStyle {
        bold,
        link: Some(target.to_owned().into()),
        ..Default::default()
    };
    TextSpan::new(text.to_owned(), style)
}

fn opened(stage: &Entity<Stage<Page>>, cx: &VisualTestContext) -> Vec<SharedString> {
    stage.read_with(cx, |stage, _| stage.state.opened.clone())
}

#[gpui::test]
fn clicks_find_links_in_centred_wrapped_text(cx: &mut TestAppContext) {
    let spans = vec![
        span("See the "),
        link("terms of service", "terms", true),
        span(" now"),
    ];
    let (stage, cx) = page(cx, spans, true);
    // Row 1 is "See the terms of" from x = 12, row 2 is "service now" from x = 27.
    let click = |x, y, cx: &mut VisualTestContext| {
        cx.simulate_click(point(px(x), px(y)), Modifiers::none());
    };
    for (x, y) in [(20., 10.), (24., 30.), (80., 30.), (115., 30.)] {
        click(x, y, cx);
    }
    assert!(opened(&stage, cx).is_empty());
    click(70., 10., cx);
    click(30., 30., cx);
    assert_eq!(opened(&stage, cx), ["terms", "terms"]);
}

#[gpui::test]
fn each_link_is_one_tab_stop(cx: &mut TestAppContext) {
    let spans = vec![
        link("bold ", "a", true),
        link("and plain", "a", false),
        span(" or "),
        link("other", "b", false),
    ];
    let (stage, cx) = page(cx, spans, false);
    // Focus starts inside the page, so that its key bindings apply.
    cx.update(|window, cx| window.focus_next(cx));
    press(cx, "enter tab enter tab enter");
    assert_eq!(opened(&stage, cx), ["a", "b", "a"]);
}

#[gpui::test]
fn rows_limit_and_font_size_decide_the_height(cx: &mut TestAppContext) {
    let (stage, cx) = page(
        cx,
        vec![span("one two three four five six seven eight\nnine")],
        false,
    );
    let height = |cx: &mut VisualTestContext| {
        cx.debug_bounds("text")
            .expect("the text is drawn")
            .size
            .height
    };
    let set = |cx: &mut VisualTestContext, change: fn(&mut Page)| {
        stage.update(cx, |stage, cx| {
            change(&mut stage.state);
            cx.notify();
        });
        cx.run_until_parked();
    };
    assert_eq!(height(cx), px(3. * LINE));
    set(cx, |page| page.max_lines = 2);
    assert_eq!(height(cx), px(2. * LINE));
    set(cx, |page| {
        let mut large = span("large");
        large.style.size = Some(px(30.));
        page.spans = vec![span("small "), large];
    });
    // "small " leaves no room for 90 px of large text, whose row is three times as high.
    assert_eq!(height(cx), px(LINE + 3. * LINE));
    set(cx, |page| page.spans = Vec::new());
    assert_eq!(height(cx), px(LINE));
}

#[gpui::test]
fn a_word_wider_than_the_box_breaks(cx: &mut TestAppContext) {
    let (_, cx) = page(cx, vec![span(&"x".repeat(45))], false);
    let bounds = cx.debug_bounds("text").expect("the text is drawn");
    assert_eq!(bounds.size.height, px(3. * LINE));
}

#[gpui::test]
fn a_row_is_as_high_as_the_line_height_says(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            let lines = |name: &'static str, size: f32, line: f32| {
                let text = RichText::new(name, [span(&["a"; 10].join("\n"))]);
                let text = text.text_size(px(size)).line_height(relative(line));
                div().debug_selector(|| name.into()).child(text)
            };
            let page = div().child(lines("usual", 14., 1.2));
            page.child(lines("tight", 10., 0.5)).into_any_element()
        },
    );
    let heights = ["usual", "tight"].map(|name| {
        let text = cx.debug_bounds(name).expect("the text is drawn");
        text.size.height
    });
    assert_eq!(heights, [px(168.), px(50.)]);
}

#[gpui::test]
fn text_that_fills_a_box_shows_the_rows_that_fit_in_the_middle(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| Vec::new(),
        |_, _, cx| {
            let rows = ["first\n", "second\n", "third"].map(|it| link(it, it.trim(), false));
            let text = RichText::new("text", rows)
                .fill_height()
                .on_link(cx.listener(|stage, link: &SharedString, _, _| {
                    stage.state.push(link.clone());
                }));
            div()
                .h(px(50.))
                .text_size(px(FONT))
                .line_height(px(LINE))
                .child(text)
                .into_any_element()
        },
    );
    for y in [3., 7., 23., 27., 43., 47.] {
        cx.simulate_click(point(px(10.), px(y)), Modifiers::none());
    }
    let opened: Vec<SharedString> = stage.read_with(cx, |stage, _| stage.state.clone());
    assert_eq!(opened, ["first", "first", "second", "second"]);
}

/// The left, top, right and bottom of each box with a line around it, once the link of a text
/// with this row height has the focus.
fn ring_of_link(cx: &mut TestAppContext, text: &'static str, row: f32) -> Vec<[f32; 4]> {
    let (_, cx) = stage(
        cx,
        move |_, _| (text, row),
        |&mut (text, row), _, _| {
            let spans = [span("See "), link(text, "terms", false)];
            div()
                .focus_scope()
                .w(px(60.))
                .text_size(px(FONT))
                .line_height(px(row))
                .child(
                    RichText::new("text", spans)
                        .focus_ring(FocusRing::Auto)
                        .on_link(|_, _, _| ()),
                )
                .into_any_element()
        },
    );
    cx.update(|window, cx| window.focus_next(cx));
    press(cx, "tab");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let mut boxes = Vec::new();
        for quad in window.painted_quads() {
            let area = quad.bounds;
            let sides = [area.left(), area.top(), area.right(), area.bottom()];
            let sides = sides.map(|side| side.as_f32() / scale);
            if quad.border_color.a > 0. && !boxes.contains(&sides) {
                boxes.push(sides);
            }
        }
        boxes
    })
}

#[gpui::test]
fn the_ring_of_a_link_lies_around_its_letters(cx: &mut TestAppContext) {
    // The letters are from x = 24 to x = 54.
    let ring = [[21., 14., 57., 27.], [22., 15., 56., 26.]];
    assert_eq!(ring_of_link(cx, "terms", 40.), ring);
}

#[gpui::test]
fn a_link_in_two_distant_rows_has_two_rings(cx: &mut TestAppContext) {
    let first = [[21., 14., 57., 27.], [22., 15., 56., 26.]];
    let second = [[-3., 54., 39., 67.], [-2., 55., 38., 66.]];
    let rings = [first, second].concat();
    assert_eq!(ring_of_link(cx, "terms of use", 40.), rings);
}

/// The line around both rows is not a box.
#[gpui::test]
fn close_rows_of_a_link_have_no_rings_of_their_own(cx: &mut TestAppContext) {
    assert!(ring_of_link(cx, "terms of use", 10.).is_empty());
}
