//! Texts in the fonts of Windows, against what Edge 159 draws with the same fonts.

use airship_ui::{DrawnText, InputColors, RichText, SpanStyle, TextInput, TextSpan};
use gpui::{
    AppContext, Context, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, StyleRefinement, Styled, TestAppContext, TestDispatcher, Window, div, point, px,
    relative,
};

const PAIRS: &str = "Ta Te VA To Ty AVATAR";
const PROSE: &str = "Take VAT To Ty Tents. Your Table AV Tour Voted Types LT WAVE Toys and Yaks";

struct Text {
    drawn: DrawnText,
    text: &'static str,
    family: &'static str,
    size: f32,
    bold: bool,
    spacing: f32,
    /// The width of the box, or none for a box as wide as the text.
    width: Option<f32>,
}

impl Render for Text {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let style = SpanStyle {
            weight: self.bold.then_some(FontWeight::BOLD),
            ..Default::default()
        };
        let text = RichText::new("text", [TextSpan::new(self.text, style)])
            .letter_spacing(px(self.spacing))
            .track_text(&self.drawn);
        let area = div()
            .debug_selector(|| "text".into())
            .font_family(self.family)
            .text_size(px(self.size))
            .line_height(relative(1.2))
            .child(text);
        let area = match self.width {
            Some(width) => area.w(px(width)),
            None => area,
        };
        div().flex().items_start().child(area)
    }
}

fn plain(text: &'static str) -> Text {
    Text {
        drawn: DrawnText::default(),
        text,
        family: "Arial",
        size: 16.,
        bold: false,
        spacing: 0.,
        width: None,
    }
}

/// A window in which GPUI's test platform shapes text with DirectWrite.
pub fn directwrite() -> TestAppContext {
    let fonts = gpui_platform::current_platform(false).text_system();
    TestAppContext::build_with_text_system(TestDispatcher::new(0), None, fonts)
}

fn width(cx: &mut TestAppContext, text: Text) -> f32 {
    let (_, cx) = cx.add_window_view(|_, _| text);
    cx.debug_bounds("text")
        .expect("the text")
        .size
        .width
        .as_f32()
}

#[test]
fn pairs_of_letters_are_as_close_as_in_a_browser() {
    let mut cx = directwrite();
    for (family, size, bold, spacing, wanted) in [
        ("Arial", 16., false, 0., 166.61),
        ("Arial", 24., true, 0., 262.22),
        ("Arial", 16., false, 2., 208.61),
        ("Arial", 16., false, -1., 145.61),
        ("Segoe UI", 16., false, 0., 157.17),
        ("Segoe UI", 24., true, 0., 257.5),
        ("Segoe UI", 16., false, 2., 199.17),
        ("Times New Roman", 16., false, 0., 162.44),
        ("Times New Roman", 24., true, 0., 252.41),
        ("Times New Roman", 16., false, -1., 141.44),
    ] {
        let text = Text {
            family,
            size,
            bold,
            spacing,
            ..plain(PAIRS)
        };
        let width = width(&mut cx, text);
        // GPUI tells it to the nearest half pixel here.
        assert!(
            (width - wanted).abs() < 0.26,
            "{family} {size} {spacing}: {width} for {wanted}",
        );
    }
    cx.quit();
}

/// How many characters of a text get room after them.
#[test]
fn letters_that_are_joined_get_no_room_between_them() {
    let mut cx = directwrite();
    for (text, wanted) in [
        ("Hello", 5.),
        ("שלום!", 5.),
        ("سلام", 0.),
        ("ab سلام, سلام cd", 7.),
        ("ab (سلام) cd", 8.),
        ("سلام 12 ab", 4.),
    ] {
        let mut width = |spacing| {
            let text = Text {
                spacing,
                ..plain(text)
            };
            width(&mut cx, text)
        };
        let added = width(5.) - width(0.);
        assert!((added - 5. * wanted).abs() < 0.6, "{text}: {added}");
    }
    cx.quit();
}

/// How wide the marks of the rows of a field are that is 40 px wide, if all of it is selected.
/// Digits belong to the words before them, also if a row starts between the two. The mark goes on
/// for a blank with its letter spacing where a row ends, unless the end is not of the direction of
/// the field.
#[test]
fn the_rows_of_a_selection_are_as_wide_as_in_a_browser() {
    for (text, spacing, wanted) in [
        ("محل 12.5 34.6 77 11", 3., &[29.89, 35., 35., 39.][..]),
        ("محل 12.5 34.6 77 11", 5., &[31.89, 37., 37., 25., 16.]),
        (
            "abcd 12.5 34.6 77 11",
            5.,
            &[46.2, 31., 44., 31., 44., 31., 44., 25.41],
        ),
        ("ab\n\ncd", 5., &[34.1, 9., 25.1]),
        ("ab\n\ncd", -2., &[13.1, 2., 11.1]),
    ] {
        let mut cx = directwrite();
        let (stage, cx) = crate::stage(
            &mut cx,
            |window, cx| {
                let input = cx.new(|cx| TextInput::multi_line(window, cx));
                window.focus(&input.focus_handle(cx), cx);
                input
            },
            |input, _, _| div().w(px(40.)).child(input.clone()).into_any_element(),
        );
        let input = stage.read_with(cx, |stage, _| stage.state.clone());
        input.update(cx, |input, cx| {
            let style = |style: StyleRefinement| {
                let style = style.font_family("Times New Roman").text_size(px(16.));
                style.p_0().border_0()
            };
            input.set_style(style, cx);
            input.set_letter_spacing(px(spacing), cx);
            input.set_text(text, cx);
            input.select_all(cx);
        });
        cx.run_until_parked();
        let color = InputColors::default().selection.into();
        let quads = cx.update(|window, _| window.painted_quads());
        let rows = quads.iter().filter(|it| it.background == color);
        let rows: Vec<_> = rows.map(|it| it.bounds.size.width.0 / 2.).collect();
        // The mark of a selected row may end at the next whole pixel.
        let is_near = |(width, wanted): (&f32, &f32)| (width - wanted).abs() < 0.6;
        let is_alike = rows.len() == wanted.len() && rows.iter().zip(wanted).all(is_near);
        assert!(is_alike, "{text} {spacing}: {rows:?} for {wanted:?}");
    }
}

/// Edge has room for one letter more from these widths on, and one px less is too narrow for it.
#[test]
fn an_ellipsis_gets_no_letter_spacing() {
    let mut cx = directwrite();
    for (spacing, width, wanted) in [(0., 48., 4), (12., 56., 2), (12., 76., 3)] {
        let left = letters_before_ellipsis(&mut cx, "nnnnnnnn", spacing, width);
        assert_eq!(left, wanted, "{spacing} {width}");
        let left = letters_before_ellipsis(&mut cx, "nnnnnnnn", spacing, width - 1.);
        assert_eq!(left, wanted - 1, "{spacing} {width}");
    }
    // Letters that are joined get none either, so the whole row is as without it.
    for width in 24..90 {
        let mut left =
            |spacing| letters_before_ellipsis(&mut cx, "سسسسسسسسسسسس", spacing, width as f32);
        assert_eq!(left(12.), left(0.), "{width}");
    }
    cx.quit();
}

/// How many letters are left of a text that is cut to one row.
fn letters_before_ellipsis(
    cx: &mut TestAppContext,
    text: &'static str,
    spacing: f32,
    width: f32,
) -> usize {
    let drawn = DrawnText::default();
    let shown = drawn.clone();
    crate::stage(
        cx,
        |_, _| (text, spacing, width, shown),
        |(text, spacing, width, shown), _, _| {
            let text = RichText::new("text", [TextSpan::new(*text, SpanStyle::default())])
                .right_to_left(text.starts_with('\u{628}'))
                .letter_spacing(px(*spacing))
                .max_lines(1)
                .track_text(shown);
            let area = div().font_family("Times New Roman").text_size(px(16.));
            area.w(px(*width)).child(text).into_any_element()
        },
    );
    let under = |x: i32| drawn.place_at(point(px(x as f32 + 0.5), px(5.)))?.under;
    let mut letters: Vec<_> = (0..100).filter_map(under).collect();
    letters.dedup();
    letters.len()
}

/// Edge with `white-space: nowrap`, as a label with room for one row has it.
#[test]
fn an_ellipsis_leaves_what_a_browser_leaves() {
    let mut cx = directwrite();
    for (text, width, wanted) in [
        ("tea pot tea pot", 38., 3),
        ("tea pot tea pot", 40., 4),
        ("ab  cd   ef  gh  ij", 37., 3),
        ("ab  cd   ef  gh  ij", 42., 3),
        ("ab\tcd\tef\tgh", 50., 4),
        // The first letter stays also where the ellipsis has no room behind it.
        ("mimimimimimi", 20., 1),
        // Letters in front of the ellipsis keep the form that joins them to the next.
        ("\u{628}".repeat(20).leak(), 30., 3),
        ("\u{628}".repeat(20).leak(), 37., 5),
    ] {
        let letters = letters_before_ellipsis(&mut cx, text, 0., width);
        assert_eq!(letters, wanted, "{text:?} in {width}");
    }
    cx.quit();
}

#[test]
fn a_tab_ends_at_the_stops_of_a_browser() {
    let mut cx = directwrite();
    // Where the letters behind the tabs start, and their place in the text.
    for (text, spacing, wanted) in [
        ("7\t8\t9", 0., &[(2, 32.), (4, 64.)][..]),
        ("7\t8\t9", 2., &[(2, 48.), (4, 96.)]),
        ("abc\td\te", -1., &[(4, 24.), (6, 48.)]),
        ("\t\tq", 0., &[(2, 64.)]),
        ("a \t b", 0., &[(4, 36.)]),
        ("abcdefghij\tk", 0., &[(11, 96.)]),
        // A stop that is closer than half a space is left out: 3.6 px are enough, 0.9 px are not.
        ("aaaa\tb", 0., &[(5, 32.)]),
        ("aaart\tb", 0., &[(6, 64.)]),
        ("טוב\t12\tעולם", 0., &[(7, 32.), (16, 64.)]),
    ] {
        let drawn = DrawnText::default();
        let text = Text {
            drawn: drawn.clone(),
            family: "Times New Roman",
            spacing,
            ..plain(text)
        };
        let name = format!("{:?} {spacing}", text.text);
        cx.add_window_view(|_, _| text);
        for (at, wanted) in wanted {
            let starts = |x: &f32| {
                let place = drawn.place_at(point(px(*x), px(5.)));
                place.and_then(|it| it.under) == Some(*at)
            };
            let left = (0..1200).map(|x| x as f32 / 8.).find(starts);
            let is_near = left.is_some_and(|it| (it - wanted).abs() < 0.3);
            assert!(is_near, "{name}: {at} at {left:?} for {wanted}");
        }
    }
    cx.quit();
}

#[test]
fn the_stops_of_a_tab_are_those_of_its_block() {
    let mut cx = directwrite();
    let of_size = |size: f32| SpanStyle {
        size: Some(px(size)),
        ..Default::default()
    };
    let other_font = SpanStyle {
        font_family: Some("Arial".into()),
        weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    for (block, style, wanted) in [
        (16., of_size(12.), 32.),
        (16., of_size(32.), 32.),
        (16., other_font, 32.),
        (32., of_size(16.), 64.),
    ] {
        let drawn = DrawnText::default();
        let shown = drawn.clone();
        let name = format!("{block} {style:?}");
        crate::stage(
            &mut cx,
            |_, _| (style, px(block), shown),
            |(style, block, shown), _, _| {
                let plain = SpanStyle::default();
                let spans = [("a", &plain), ("\t", &*style), ("b", &plain)];
                let spans = spans.map(|(text, style)| TextSpan::new(text, style.clone()));
                let area = div().font_family("Times New Roman").text_size(*block);
                let text = RichText::new("text", spans).track_text(shown);
                area.child(text).into_any_element()
            },
        );
        let is_behind = |x: &i32| {
            let place = drawn.place_at(point(px(*x as f32 / 8.), px(5.)));
            place.and_then(|it| it.under) == Some(2)
        };
        let left = (0..1200).find(is_behind).map(|x| x as f32 / 8.);
        let is_near = left.is_some_and(|it| (it - wanted).abs() < 0.3);
        assert!(is_near, "{name}: {left:?} for {wanted}");
    }
    cx.quit();
}

/// The rows of the prose in a box of this width.
fn rows(cx: &mut TestAppContext, width: f32) -> Vec<&'static str> {
    let text = Text {
        size: 14.,
        width: Some(width),
        ..plain(PROSE)
    };
    let drawn = text.drawn.clone();
    let (_, cx) = cx.add_window_view(|_, _| text);
    let bottom = cx.debug_bounds("text").expect("the text").bottom();
    let mut rows = Vec::new();
    let (mut start, mut y) = (0, px(8.));
    while y < bottom {
        let end = drawn.place_at(point(px(1000.), y)).expect("a row").edge;
        rows.push(PROSE[start..end].trim());
        start = end;
        y += px(16.8);
    }
    rows
}

#[test]
fn rows_break_where_a_browser_breaks_them() {
    let mut cx = directwrite();
    for (width, wanted) in [
        (
            150.,
            &[
                "Take VAT To Ty Tents.",
                "Your Table AV Tour",
                "Voted Types LT WAVE",
                "Toys and Yaks",
            ][..],
        ),
        (
            170.,
            &[
                "Take VAT To Ty Tents. Your",
                "Table AV Tour Voted Types",
                "LT WAVE Toys and Yaks",
            ],
        ),
        (
            190.,
            &[
                "Take VAT To Ty Tents. Your",
                "Table AV Tour Voted Types LT",
                "WAVE Toys and Yaks",
            ],
        ),
        (
            210.,
            &[
                "Take VAT To Ty Tents. Your Table",
                "AV Tour Voted Types LT WAVE",
                "Toys and Yaks",
            ],
        ),
        (
            // Edge needs 230.09 px for one more word, and rounding must not decide it.
            229.,
            &[
                "Take VAT To Ty Tents. Your Table AV",
                "Tour Voted Types LT WAVE Toys",
                "and Yaks",
            ],
        ),
        (
            250.,
            &[
                "Take VAT To Ty Tents. Your Table AV",
                "Tour Voted Types LT WAVE Toys and",
                "Yaks",
            ],
        ),
        (
            270.,
            &[
                "Take VAT To Ty Tents. Your Table AV Tour",
                "Voted Types LT WAVE Toys and Yaks",
            ],
        ),
        (
            310.,
            &[
                "Take VAT To Ty Tents. Your Table AV Tour Voted",
                "Types LT WAVE Toys and Yaks",
            ],
        ),
        (
            350.,
            &[
                "Take VAT To Ty Tents. Your Table AV Tour Voted Types",
                "LT WAVE Toys and Yaks",
            ],
        ),
        (
            370.,
            &[
                "Take VAT To Ty Tents. Your Table AV Tour Voted Types LT",
                "WAVE Toys and Yaks",
            ],
        ),
        (
            410.,
            &[
                "Take VAT To Ty Tents. Your Table AV Tour Voted Types LT WAVE",
                "Toys and Yaks",
            ],
        ),
    ] {
        assert_eq!(rows(&mut cx, width), wanted, "{width}");
    }
    cx.quit();
}
