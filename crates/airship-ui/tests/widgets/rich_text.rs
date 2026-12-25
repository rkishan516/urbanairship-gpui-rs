use airship_ui::{FocusScope, RichText, SpanStyle, TextSpan};
use gpui::{
    Entity, InteractiveElement, IntoElement, Modifiers, ParentElement, SharedString, Styled,
    TestAppContext, VisualTestContext, div, point, px, relative, rgb, size,
};

use crate::{Stage, outline_in_sight, press, stage};

/// Every character is 6 px wide at this size in GPUI's test text system.
const FONT: f32 = 10.;
const LINE: f32 = 20.;

struct Page {
    spans: Vec<TextSpan>,
    max_lines: usize,
    centered: bool,
    spacing: f32,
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
            spacing: 0.,
            opened: Vec::new(),
        },
        |page, _, cx| {
            let text = RichText::new("text", page.spans.clone())
                .max_lines(page.max_lines)
                .letter_spacing(px(page.spacing))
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
fn a_box_around_a_text_is_as_large_as_the_text(cx: &mut TestAppContext) {
    for (words, width, height) in [
        ("", 0., 17.),
        ("a", 6., 17.),
        ("a\nb\nc", 6., 50.5),
        ("some words", 60., 17.),
    ] {
        let (_, cx) = stage(
            cx,
            move |_, _| words,
            |words, _, _| {
                let area = div()
                    .debug_selector(|| "area".into())
                    .text_size(px(FONT))
                    .line_height(px(16.8))
                    .child(RichText::new("text", [span(words)]));
                div().flex().items_start().child(area).into_any_element()
            },
        );
        let area = cx.debug_bounds("area").expect("the box is drawn").size;
        assert_eq!(area, size(px(width), px(height)), "{words:?}");
    }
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

#[gpui::test]
fn the_outline_of_a_link_shows_where_a_box_around_the_text_cuts(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            let text = RichText::new("text", [link("terms", "terms", false)]);
            let text = text.focus_ring(gpui::red()).on_link(|_, _, _| {});
            let tight = div().w(px(30.)).h(px(LINE)).overflow_hidden();
            let page = div().size_full().p(px(20.)).focus_scope();
            page.text_size(px(FONT))
                .line_height(px(LINE))
                .child(tight.debug_selector(|| "box".into()).child(text))
                .into_any_element()
        },
    );
    press(cx, "tab");
    let tight = cx.debug_bounds("box");
    assert!(tight.is_some());
    assert_eq!(outline_in_sight(cx, gpui::red()), tight);
}

fn marked(text: &str, bold: bool) -> TextSpan {
    let style = SpanStyle {
        bold,
        highlight: Some(rgb(0xffd60a).into()),
        highlight_radius: px(4.),
        ..Default::default()
    };
    TextSpan::new(text.to_owned(), style)
}

/// Where the marks behind the words are: left, top, width and height, and
/// then the radius of the corners at the left and at the right.
fn marks(cx: &mut VisualTestContext) -> Vec<[f32; 6]> {
    let (quads, scale) = cx.update(|it, _| (it.painted_quads(), it.scale_factor()));
    let mut marks: Vec<[f32; 6]> = Vec::new();
    for quad in quads {
        let (area, corners) = (quad.bounds, quad.corner_radii);
        let numbers = [
            area.left(),
            area.top(),
            area.size.width,
            area.size.height,
            corners.top_left.max(corners.bottom_left),
            corners.top_right.max(corners.bottom_right),
        ];
        let mark = numbers.map(|it| it.as_f32() / scale);
        match marks.last_mut() {
            // GPUI paints the corners of a box one by one.
            Some(last) if last[..4] == mark[..4] => {
                *last = std::array::from_fn(|ix| last[ix].max(mark[ix]));
            }
            _ => marks.push(mark),
        }
    }
    marks
}

/// The letters of the test font are 13 px high at this size, in a row of 20. They are 3 px too
/// low, as that font gives its depth below the baseline as a negative number.
#[gpui::test]
fn a_mark_is_as_high_as_the_letters_and_round_only_at_its_ends(cx: &mut TestAppContext) {
    let one = vec![span("a "), marked("bc ", false), marked("de", true)];
    let (_, cx) = page(cx, one, false);
    assert_eq!(marks(cx), [[12., 6.5, 30., 13., 4., 4.]]);
}

/// As in a browser, the space at which the row breaks belongs to the mark.
#[gpui::test]
fn a_mark_over_two_rows_has_its_corners_at_the_first_and_the_last_letter(cx: &mut TestAppContext) {
    let spans = vec![span("a "), marked("seventeen letters here", false)];
    let (_, cx) = page(cx, spans, false);
    let rows = [
        [12., 6.5, 18. * 6., 13., 4., 0.],
        [0., 26.5, 4. * 6., 13., 0., 4.],
    ];
    assert_eq!(marks(cx), rows);
}

/// How far the lines under the words are below the top of the text, how long
/// they are, and how high the text is.
fn lines(cx: &mut VisualTestContext) -> (Vec<(f32, f32)>, f32) {
    let (lines, scale) = cx.update(|it, _| (it.painted_underlines(), it.scale_factor()));
    let lines = lines.iter().map(|line| {
        let bounds = line.bounds;
        (
            bounds.top().as_f32() / scale,
            bounds.size.width.as_f32() / scale,
        )
    });
    let height = cx.debug_bounds("text").expect("it is drawn").size.height;
    (lines.collect(), height.as_f32())
}

#[gpui::test]
fn raised_and_lowered_words_leave_the_height_of_the_row_alone(cx: &mut TestAppContext) {
    let shifted = |raise: f32| {
        let style = SpanStyle {
            underline: true,
            size: Some(px(5.)),
            raise: px(raise),
            ..Default::default()
        };
        TextSpan::new("22", style)
    };
    let mut line_of = |spans: Vec<TextSpan>| {
        let (_, cx) = page(cx, spans, false);
        let (lines, height) = lines(cx);
        assert_eq!(height, LINE, "the row");
        lines[0]
    };
    let (level, width) = line_of(vec![span("x"), shifted(0.)]);
    assert_eq!(width, 6.);
    assert_eq!(line_of(vec![span("x"), shifted(8.)]), (level - 8., 6.));
    assert_eq!(line_of(vec![span("x"), shifted(-9.)]), (level + 9., 6.));
    assert_eq!(
        line_of(vec![shifted(8.)]),
        (level - 8., 6.),
        "alone in a row"
    );
}

fn set_spacing(stage: &Entity<Stage<Page>>, spacing: f32, cx: &mut VisualTestContext) {
    stage.update(cx, |stage, cx| {
        stage.state.spacing = spacing;
        cx.notify();
    });
    cx.run_until_parked();
}

fn underlined(text: &str) -> TextSpan {
    let style = SpanStyle {
        underline: true,
        ..Default::default()
    };
    TextSpan::new(text.to_owned(), style)
}

/// A browser counts what it adds after the last character too.
#[gpui::test]
fn letter_spacing_makes_a_text_longer_by_as_much_for_each_character(cx: &mut TestAppContext) {
    let (stage, cx) = page(cx, vec![underlined("ten "), underlined("letter")], false);
    for (spacing, width) in [(0., 60.), (1., 70.), (-1., 50.), (0.5, 65.)] {
        set_spacing(&stage, spacing, cx);
        assert_eq!(lines(cx), (vec![(15., width)], LINE), "{spacing}");
    }
}

/// An accent is part of the letter before it.
#[gpui::test]
fn letter_spacing_does_not_part_an_accent_from_its_letter(cx: &mut TestAppContext) {
    let (stage, cx) = page(cx, vec![underlined("e\u{301}a")], false);
    let without = lines(cx).0[0].1;
    set_spacing(&stage, 5., cx);
    assert_eq!(lines(cx).0[0].1, without + 10.);
}

/// 20 characters of 6 px fit in 120 px, and 13 of 9 px.
#[gpui::test]
fn rows_break_and_links_are_where_letter_spacing_puts_them(cx: &mut TestAppContext) {
    let spans = vec![span("seven words "), link("go here", "a", false)];
    let (stage, cx) = page(cx, spans, true);
    let height = |cx: &mut VisualTestContext| lines(cx).1;
    assert_eq!(height(cx), LINE);
    set_spacing(&stage, 3., cx);
    assert_eq!(height(cx), 2. * LINE);
    // The second row is 63 px long and in the middle of 120.
    for (x, hits) in [(27., 0), (30., 1), (90., 2), (93., 2)] {
        cx.simulate_click(point(px(x), px(LINE * 1.5)), Modifiers::none());
        assert_eq!(opened(&stage, cx).len(), hits, "{x}");
    }
}
