//! Texts in the fonts of Windows, against what Edge 159 draws with the same fonts.

use airship_ui::{DrawnText, RichText, SpanStyle, TextSpan};
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, Styled, TestAppContext,
    TestDispatcher, Window, div, point, px, relative,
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
            bold: self.bold,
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
