use airship_ui::{DrawnText, FocusRing, FocusScope, RichText, SpanStyle, TextSpan};
use gpui::{
    Div, Entity, FontWeight, InteractiveElement, IntoElement, Modifiers, MouseButton,
    ParentElement, SharedString, Styled, TestAppContext, VisualTestContext, div, point, px,
    relative, rgb, size,
};

use crate::{Stage, press, press_with, stage};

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
        weight: bold.then_some(FontWeight::BOLD),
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
fn a_dragged_link_opens_only_if_it_is_fixed(cx: &mut TestAppContext) {
    for (is_fixed, opens) in [(false, 2), (true, 4)] {
        let mut cx = cx.clone();
        let (stage, cx) = stage(
            &mut cx,
            |_, _| (false, 0),
            |(is_fixed, _), _, cx| {
                let count =
                    cx.listener(|stage: &mut Stage<(bool, i32)>, _: &SharedString, _, _| {
                        stage.state.1 += 1;
                    });
                let text = RichText::new("text", [link("a long link", "a", false)]);
                let text = if *is_fixed { text.fixed_links() } else { text };
                let text = text.on_link(count).text_size(px(FONT));
                text.into_any_element()
            },
        );
        stage.update(cx, |stage, cx| {
            stage.state.0 = is_fixed;
            cx.notify();
        });
        cx.run_until_parked();
        for by in [2., 3., 4., 40.] {
            let start = point(px(10.), px(8.));
            let end = start + point(px(by), px(0.));
            cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
        }
        assert_eq!(stage.read_with(cx, |stage, _| stage.state.1), opens);
    }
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

/// As in a browser: enter opens a link whatever is held with it, space never does.
#[gpui::test]
fn enter_opens_a_link_whatever_is_held_with_it(cx: &mut TestAppContext) {
    let (stage, cx) = page(cx, vec![link("one", "a", false)], false);
    cx.update(|window, cx| window.focus_next(cx));
    press(cx, "space shift-space ctrl-space alt-space");
    assert!(opened(&stage, cx).is_empty());
    press(cx, "shift-enter ctrl-enter alt-enter ctrl-shift-enter");
    assert_eq!(opened(&stage, cx), ["a"; 4]);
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
    assert_eq!(height(cx), px(0.));
}

#[gpui::test]
fn a_box_around_a_text_is_as_large_as_the_text(cx: &mut TestAppContext) {
    for (words, width, height) in [
        ("", 0., 0.),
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
    let ring = [[21., 10., 57., 30.], [22., 11., 56., 29.]];
    assert_eq!(ring_of_link(cx, "terms", 40.), ring);
}

#[gpui::test]
fn a_link_in_two_distant_rows_has_two_rings(cx: &mut TestAppContext) {
    // The blank at which the row wraps is in the link.
    let first = [[21., 10., 63., 30.], [22., 11., 62., 29.]];
    let second = [[-3., 50., 39., 70.], [-2., 51., 38., 69.]];
    let rings = [first, second].concat();
    assert_eq!(ring_of_link(cx, "terms of use", 40.), rings);
}

/// The line around both rows is not a box.
#[gpui::test]
fn close_rows_of_a_link_have_no_rings_of_their_own(cx: &mut TestAppContext) {
    assert!(ring_of_link(cx, "terms of use", 10.).is_empty());
}

fn marked(text: &str, bold: bool) -> TextSpan {
    let style = SpanStyle {
        weight: bold.then_some(FontWeight::BOLD),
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

/// The letters of the test font are 27 device pixels high at this size, in a row of 40.
#[gpui::test]
fn a_mark_is_as_high_as_the_letters_and_round_only_at_its_ends(cx: &mut TestAppContext) {
    let one = vec![span("a "), marked("bc ", false), marked("de", true)];
    let (_, cx) = page(cx, one, false);
    assert_eq!(marks(cx), [[12., 3., 30., 13.5, 4., 4.]]);
}

/// As in a browser, the space at which the row breaks belongs to the mark.
#[gpui::test]
fn a_mark_over_two_rows_has_its_corners_at_the_first_and_the_last_letter(cx: &mut TestAppContext) {
    let spans = vec![span("a "), marked("seventeen letters here", false)];
    let (_, cx) = page(cx, spans, false);
    let rows = [
        [12., 3., 18. * 6., 13.5, 4., 0.],
        [0., 23., 4. * 6., 13.5, 0., 4.],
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

/// The baselines are at 23, 52, 80.5 and 109.5 px. The letters of the test font reach 1.025 of
/// the size up and 0.275 down, and a pixel is two device pixels. GPUI draws the line 4 px above
/// the baseline, as the font gives its depth as a negative number.
#[gpui::test]
fn the_rows_of_a_text_have_their_baselines_at_device_pixels(cx: &mut TestAppContext) {
    let (_, cx) = stage(
        cx,
        |_, _| (),
        |_, _, _| {
            let text = RichText::new("text", [underlined("a\nb\nc\nd")]);
            let text = text.text_size(px(24.)).line_height(relative(1.2));
            div()
                .debug_selector(|| "text".into())
                .child(text)
                .into_any_element()
        },
    );
    let tops: Vec<_> = lines(cx).0.into_iter().map(|line| line.0).collect();
    assert_eq!(tops, [19., 48., 76.5, 105.5]);
}

/// A browser counts what it adds after the last character too.
#[gpui::test]
fn letter_spacing_makes_a_text_longer_by_as_much_for_each_character(cx: &mut TestAppContext) {
    let (stage, cx) = page(cx, vec![underlined("ten "), underlined("letter")], false);
    for (spacing, width) in [(0., 60.), (1., 70.), (-1., 50.), (0.5, 65.)] {
        set_spacing(&stage, spacing, cx);
        assert_eq!(lines(cx), (vec![(12., width)], LINE), "{spacing}");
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

/// As in a browser, a line goes on under the blanks at which a row wraps, but not under a tab.
#[gpui::test]
fn the_blank_at_which_a_row_wraps_is_underlined(cx: &mut TestAppContext) {
    for (text, first) in [
        ("one two three four five", 114.),
        ("one two three four\tfive", 108.),
        ("one two three four \tfive", 114.),
    ] {
        let (_, cx) = page(cx, vec![underlined(text)], false);
        let mut rows = [0., 0.];
        for (top, width) in lines(cx).0 {
            rows[usize::from(top > LINE)] += width;
        }
        assert_eq!(rows, [first, 24.], "{text:?}");
    }
}

/// The blank at which a row wraps opens the link too. The row is 108 px long without it.
#[gpui::test]
fn a_link_is_open_to_a_click_on_the_blank_at_which_it_wraps(cx: &mut TestAppContext) {
    for (text, is_link) in [("one two three four five", 1), ("one two three four", 0)] {
        let spans = vec![link(text, "a", false), span(" and six")];
        let (stage, cx) = page(cx, spans, false);
        cx.simulate_click(point(px(111.), px(8.)), Modifiers::none());
        assert_eq!(opened(&stage, cx).len(), is_link, "{text}");
    }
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

type Place = fn(Div, RichText) -> Div;

/// Draws a text of 30 px by 20 in a box of 201 by 61 device pixels, two for each pixel.
fn placed(cx: &mut TestAppContext, place: Place) -> DrawnText {
    let (stage, cx) = stage(
        cx,
        |_, _| (place, DrawnText::default()),
        |(place, drawn), _, _| {
            let text = RichText::new("text", [span("words")]).track_text(drawn);
            let area = div().relative().w(px(100.5)).h(px(30.5));
            let area = area.text_size(px(FONT)).line_height(relative(LINE / FONT));
            div().child(place(area, text)).into_any_element()
        },
    );
    stage.read_with(cx, |stage, _| stage.state.1.clone())
}

/// GPUI moves the box of an element to a whole device pixel. The words stay where they are.
#[gpui::test]
fn words_are_placed_at_parts_of_a_pixel(cx: &mut TestAppContext) {
    let centred = placed(cx, |area, text| {
        area.flex().items_center().justify_center().child(text)
    });
    let left = placed(cx, |area, text| {
        area.child(text.absolute().left(relative(0.75 / 201.)).top(px(5.)))
    });
    let centre = placed(cx, |area, text| {
        area.child(text.w_full().text_center().top(px(5.)))
    });
    let right = placed(cx, |area, text| {
        area.child(
            text.absolute()
                .right(relative(0.75 / 201.))
                .top(px(5.))
                .text_right(),
        )
    });
    for (name, drawn, start, top) in [
        ("centred box", centred, 35.25, 5.25),
        ("left", left, 0.375, 5.),
        ("centred row", centre, 35.25, 5.),
        ("right", right, 70.125, 5.),
    ] {
        let under = |x: f32, y: f32| drawn.place_at(point(px(x), px(y))).expect("a row").under;
        let (middle, end) = (top + 10., start + 30.);
        assert_eq!(
            under(start - 0.05, middle),
            None,
            "{name}: before the words"
        );
        assert_eq!(
            under(start + 0.05, middle),
            Some(0),
            "{name}: the first letter"
        );
        assert_eq!(
            under(end - 0.05, middle),
            Some(4),
            "{name}: the last letter"
        );
        assert_eq!(under(end + 0.05, middle), None, "{name}: after the words");
        assert_eq!(under(start + 1., top - 0.05), None, "{name}: above the row");
        assert_eq!(under(start + 1., top + 0.05), Some(0), "{name}: in the row");
    }
}

/// A browser cuts the height of a row to a sixty-fourth of a device pixel, which adds up: 20 rows
/// of 15.6 px are 623.75 device pixels high and not 624.
#[gpui::test]
fn many_short_texts_are_as_high_together_as_in_a_browser(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| DrawnText::default(),
        |drawn, _, _| {
            let text = |ix: usize| RichText::new(("text", ix), [span("words")]);
            div()
                .text_size(px(13.))
                .line_height(relative(1.2))
                .children((0..20).map(text))
                .child(text(20).track_text(drawn))
                .into_any_element()
        },
    );
    let drawn = stage.read_with(cx, |stage, _| stage.state.clone());
    let under = |y: f32| drawn.place_at(point(px(1.), px(y))).expect("a row").under;
    assert_eq!(under(311.8), None);
    assert_eq!(under(311.95), Some(0));
}

/// The row is as high as the large letters need it, which is 55.1875 device pixels at 23 px.
#[gpui::test]
fn rows_of_mixed_sizes_are_as_high_together_as_in_a_browser(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| DrawnText::default(),
        |drawn, _, _| {
            let text = |ix: usize| {
                let mut large = span("large");
                large.style.size = Some(px(23.));
                RichText::new(("text", ix), [span("small "), large])
            };
            div()
                .text_size(px(11.))
                .line_height(relative(1.2))
                .children((0..20).map(text))
                .child(text(20).track_text(drawn))
                .into_any_element()
        },
    );
    let drawn = stage.read_with(cx, |stage, _| stage.state.clone());
    let under = |y: f32| drawn.place_at(point(px(1.), px(y))).expect("a row").under;
    assert_eq!(under(551.8), None);
    assert_eq!(under(551.95), Some(0));
}

/// GPUI would round the 3.6 device pixels to 4.
#[gpui::test]
fn raised_text_is_at_a_part_of_a_pixel(cx: &mut TestAppContext) {
    let drawn = placed(cx, |area, text| area.pt(px(5.)).child(text.raised(px(1.8))));
    let under = |y: f32| drawn.place_at(point(px(1.), px(y))).expect("a row").under;
    assert_eq!(under(3.1), None);
    assert_eq!(under(3.3), Some(0));
}

#[gpui::test]
fn a_text_is_as_high_as_its_rows_at_each_scale_of_the_display(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| (0, 0.),
        |(rows, line), _, _| {
            let text = RichText::new("text", [span(&vec!["words"; *rows].join("\n"))]);
            div()
                .flex()
                .flex_col()
                .text_size(px(FONT))
                .line_height(px(*line))
                .child(text)
                .child(div().debug_selector(|| "below".into()).size(px(LINE)))
                .into_any_element()
        },
    );
    let mut wrong = Vec::new();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_scale_factor_change(scale);
        for line in [16.8, 18., 19.2, 20., 21., 48.] {
            for rows in 1..=26 {
                stage.update(cx, |stage, cx| {
                    stage.state = (rows, line);
                    cx.notify();
                });
                cx.run_until_parked();
                let below = cx.debug_bounds("below").expect("the box is drawn");
                let height = f32::from(below.origin.y);
                if (height - rows as f32 * line).abs() > 1.5 / scale {
                    let high = height / line;
                    wrong.push(format!("{scale}: {rows} rows of {line} px are {high:.1}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[gpui::test]
fn a_text_has_as_many_rows_at_each_width_whatever_its_line_height(cx: &mut TestAppContext) {
    const WORDS: &str = "Tell us what you think of the new delivery times and get a voucher";
    let (stage, cx) = stage(
        cx,
        |_, _| (0., 0.),
        |(width, line), _, _| {
            div()
                .flex()
                .flex_col()
                .items_start()
                .text_size(px(FONT))
                .line_height(px(*line))
                .child(
                    div()
                        .w(px(*width))
                        .child(RichText::new("text", [span(WORDS)])),
                )
                .child(div().debug_selector(|| "below".into()).size(px(LINE)))
                .into_any_element()
        },
    );
    let mut wrong = Vec::new();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_scale_factor_change(scale);
        for width in 60..240 {
            let mut rows = |line: f32| {
                stage.update(cx, |stage, cx| {
                    stage.state = (width as f32, line);
                    cx.notify();
                });
                cx.run_until_parked();
                let below = cx.debug_bounds("below").expect("the box is drawn");
                (f32::from(below.origin.y) / line).round()
            };
            let (part, whole) = (rows(19.2), rows(20.));
            if part != whole {
                wrong.push(format!(
                    "{scale}: {width} px, {part} rows instead of {whole}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// Both ways to measure a text agree, the exact one and the one for a row of whole pixels.
#[gpui::test]
fn a_line_break_at_the_end_adds_no_row(cx: &mut TestAppContext) {
    for line in [16.8, 20.] {
        for (words, rows) in [
            ("", 0.),
            (" ", 1.),
            ("\n", 1.),
            ("\n\n", 2.),
            ("one\n", 1.),
            ("one\n\n", 2.),
            ("\none", 2.),
            ("one\n\ntwo", 3.),
        ] {
            let (_, cx) = stage(
                cx,
                move |_, _| (words, line),
                |(words, line), _, _| {
                    div()
                        .flex()
                        .flex_col()
                        .text_size(px(FONT))
                        .line_height(px(*line))
                        .child(RichText::new("text", [span(words)]))
                        .child(div().debug_selector(|| "below".into()).size(px(LINE)))
                        .into_any_element()
                },
            );
            let below = cx.debug_bounds("below").expect("the box is drawn");
            let height = f32::from(below.origin.y);
            assert!((height - rows * line).abs() <= 0.5, "{words:?}: {height}");
        }
    }
}

/// Edge counts a blank before the end of a text and before a line break, and leaves out the one
/// where a row wraps. A character is 6 px wide.
#[gpui::test]
fn a_blank_at_the_end_of_a_row_counts_unless_the_row_wraps_there(cx: &mut TestAppContext) {
    for (words, width, starts) in [
        ("ten", 120., vec![51.]),
        ("ten ", 120., vec![48.]),
        ("ten    ", 120., vec![39.]),
        (" ten", 120., vec![48.]),
        ("ten \nletters", 120., vec![48., 39.]),
        ("ten letters", 60., vec![21., 9.]),
        // The blank does not fit, so it hangs over.
        ("ten letters", 66., vec![0.]),
        ("ten letters ", 66., vec![0.]),
    ] {
        let (stage, cx) = stage(
            cx,
            move |_, _| (words, width, DrawnText::default()),
            |(words, width, drawn), _, _| {
                let text = RichText::new("text", [span(words)]).track_text(drawn);
                let text = div().w(px(*width)).text_center().child(text);
                text.text_size(px(FONT))
                    .line_height(px(LINE))
                    .into_any_element()
            },
        );
        let drawn = stage.read_with(cx, |stage, _| stage.state.2.clone());
        let found = (0..starts.len()).map(|row| {
            let y = px(LINE * (row as f32 + 0.5));
            let is_word = |x: &i32| {
                let place = drawn.place_at(point(px(*x as f32 + 0.5), y));
                place.is_some_and(|it| it.under.is_some())
            };
            (0..120).find(is_word).expect("a character") as f32
        });
        assert_eq!(found.collect::<Vec<_>>(), starts, "{words:?} in {width}");
    }
}

/// The text at the top left of a box of 120 px, with its rows from 0 to 20, 20 to 40 and so on.
fn drawn<'a>(
    cx: &'a mut TestAppContext,
    words: &'static str,
) -> (DrawnText, &'a mut VisualTestContext) {
    let (stage, cx) = stage(
        cx,
        move |_, _| (words, DrawnText::default()),
        |(words, drawn), _, _| {
            let text = RichText::new("text", [span(words)]).track_text(drawn);
            let text = div().w(px(120.)).text_size(px(FONT)).child(text);
            text.line_height(px(LINE)).into_any_element()
        },
    );
    (stage.read_with(cx, |stage, _| stage.state.1.clone()), cx)
}

/// Edge gives the first pixel line of a row, 20 px down here, to that row.
#[gpui::test]
fn a_press_on_the_border_of_two_rows_is_in_the_lower_one(cx: &mut TestAppContext) {
    let (drawn, _) = drawn(cx, "ten\nsix\nred");
    let found = [-1., 0., 19.9, 20., 39.9, 40., 59.9, 60.].map(|y| {
        let place = drawn.place_at(point(px(7.), px(y))).expect("a place");
        (place.edge, place.under)
    });
    let rows = [
        (1, None),
        (1, Some(1)),
        (1, Some(1)),
        (5, Some(5)),
        (5, Some(5)),
        (9, Some(9)),
        (9, Some(9)),
        (9, None),
    ];
    assert_eq!(found, rows);
}

/// In Edge the caret can be before `\r\n` and after it, never between the two. The last text has
/// one row, which both presses are nearest to.
#[gpui::test]
fn a_row_ends_before_the_carriage_return_of_a_line_break(cx: &mut TestAppContext) {
    for (words, ends) in [
        ("ten\r\nsix", [3, 8]),
        ("ten \r\nsix\r\n", [4, 9]),
        ("ten\r\r\nsix", [3, 9]),
        ("ten\nsix", [3, 7]),
        ("ten\r", [3, 3]),
    ] {
        let (drawn, _) = drawn(cx, words);
        let found = [10., 30.].map(|y| {
            let place = drawn.place_at(point(px(110.), px(y)));
            place.expect("a place").edge
        });
        assert_eq!(found, ends, "{words:?}");
    }
}

#[gpui::test]
fn a_box_around_a_text_has_room_for_the_blank_at_its_end(cx: &mut TestAppContext) {
    for (words, width) in [("ten", 18.), ("ten ", 24.), ("ten \nsix", 24.)] {
        let (_, cx) = stage(
            cx,
            move |_, _| words,
            |words, _, _| {
                let text = RichText::new("text", [span(words)]);
                let text = div().debug_selector(|| "text".into()).child(text);
                div()
                    .flex()
                    .text_size(px(FONT))
                    .child(text)
                    .into_any_element()
            },
        );
        let text = cx.debug_bounds("text").expect("it is drawn");
        assert_eq!(text.size.width, px(width), "{words:?}");
    }
}

/// GPUI would round each text of 24.72 device pixels up to 25.
#[gpui::test]
fn texts_side_by_side_start_where_the_one_before_ends(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| DrawnText::default(),
        |drawn, _, _| {
            let text = |ix: usize| RichText::new(("text", ix), [span("at")]);
            div()
                .flex()
                .text_size(px(10.3))
                .line_height(px(LINE))
                .children((0..20).map(text))
                .child(text(20).track_text(drawn))
                .into_any_element()
        },
    );
    let drawn = stage.read_with(cx, |stage, _| stage.state.clone());
    let under = |x: f32| drawn.place_at(point(px(x), px(1.))).expect("a row").under;
    // A browser makes each a sixty-fourth of a device pixel wider at the most.
    assert_eq!(under(247.1), None);
    assert_eq!(under(247.5), Some(0));
}

/// "ten letter" is 60 px wide at this size and 61.8 px at 10.3 px.
#[gpui::test]
fn a_row_that_is_a_little_too_wide_wraps(cx: &mut TestAppContext) {
    for (font, width, rows) in [
        (10., 60., 1.),
        (10., 59.5, 2.),
        (10.3, 62., 1.),
        (10.3, 61.5, 2.),
    ] {
        let (stage, cx) = stage(
            cx,
            move |_, _| (font, width, DrawnText::default()),
            |(font, width, drawn), _, _| {
                let text = RichText::new("text", [span("ten letter")]).track_text(drawn);
                let text = div().w(px(*width)).child(text);
                let below = div().debug_selector(|| "below".into()).size(px(LINE));
                div()
                    .text_size(px(*font))
                    .line_height(px(LINE))
                    .child(text)
                    .child(below)
                    .into_any_element()
            },
        );
        let below = cx.debug_bounds("below").expect("the box is drawn");
        assert_eq!(below.top(), px(rows * LINE), "{font} px in {width} px");
        let drawn = stage.read_with(cx, |stage, _| stage.state.2.clone());
        let in_second_row = drawn.place_at(point(px(1.), px(1.5 * LINE)));
        let is_drawn = in_second_row.is_some_and(|it| it.under.is_some());
        assert_eq!(is_drawn, rows == 2., "{font} px in {width} px");
    }
}

/// What is drawn has the rows that were measured, wherever the text is.
#[gpui::test]
fn a_text_that_fits_exactly_stays_in_one_row(cx: &mut TestAppContext) {
    let (stage, cx) = stage(
        cx,
        |_, _| (0., 0., DrawnText::default()),
        |(font, left, drawn), _, _| {
            let text = RichText::new("text", [span("ten letter words")]).track_text(drawn);
            div()
                .flex()
                .pl(gpui::relative(*left))
                .text_size(px(*font))
                .line_height(px(LINE))
                .child(div().px(px(3.)).child(text))
                .into_any_element()
        },
    );
    let mut wrong = Vec::new();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_scale_factor_change(scale);
        for font in 0..20 {
            for left in 0..8 {
                let (font, left) = (10. + font as f32 * 0.37, left as f32 * 0.000_13);
                stage.update(cx, |stage, cx| {
                    (stage.state.0, stage.state.1) = (font, left);
                    cx.notify();
                });
                cx.run_until_parked();
                let drawn = stage.read_with(cx, |stage, _| stage.state.2.clone());
                let start = drawn.visible_bounds().expect("it is drawn").left();
                let lower = drawn.place_at(point(start + px(1.), px(1.5 * LINE)));
                if lower.is_some_and(|it| it.under.is_some()) {
                    wrong.push((scale, font, left));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:?}", wrong.len());
}

/// In Edge the left button ends without a click once another button went down and up.
#[gpui::test]
fn the_release_of_another_mouse_button_opens_no_link(cx: &mut TestAppContext) {
    let (stage, cx) = page(cx, vec![link("a link", "a", false)], false);
    let at = point(px(10.), px(8.));
    for other in [MouseButton::Right, MouseButton::Middle] {
        press_with(cx, at, other);
        assert!(opened(&stage, cx).is_empty(), "{other:?}");
    }
    cx.simulate_click(at, Modifiers::none());
    assert_eq!(opened(&stage, cx), ["a"]);
}
