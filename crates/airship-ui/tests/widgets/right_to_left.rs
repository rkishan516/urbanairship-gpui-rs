//! Hebrew in Times New Roman of 28 px, against where Edge 159 draws the same characters.

use airship_ui::{DrawnText, RichText, SpanStyle, TextSpan};
use gpui::{
    Context, FontWeight, IntoElement, ParentElement, Render, Styled, TestAppContext, Window, div,
    point, prelude::FluentBuilder, px, red, relative,
};

use crate::kerning::directwrite;

pub type Spans = Vec<(&'static str, SpanStyle)>;

pub struct Text {
    pub drawn: DrawnText,
    pub spans: Spans,
    pub is_rtl: bool,
    pub width: f32,
}

impl Render for Text {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let spans = self.spans.iter().cloned();
        let text = RichText::new(
            "text",
            spans.map(|(text, style)| TextSpan::new(text, style)),
        )
        .right_to_left(self.is_rtl)
        .track_text(&self.drawn);
        let area = div()
            .font_family("Times New Roman")
            .text_size(px(28.))
            .line_height(relative(1.2))
            .w(px(self.width))
            .when(self.is_rtl, |area| area.text_right())
            .child(text);
        div().flex().items_start().child(area)
    }
}

/// The characters of each row from left to right.
fn shown(cx: &mut TestAppContext, spans: Spans, is_rtl: bool, width: f32, rows: usize) -> String {
    let whole: String = spans.iter().map(|span| span.0).collect();
    let drawn = DrawnText::default();
    let text = Text {
        drawn: drawn.clone(),
        spans,
        is_rtl,
        width,
    };
    cx.add_window_view(|_, _| text);
    let row = |ix: usize| {
        let y = px(33.6 * ix as f32 + 16.);
        let places = (0..400).filter_map(|x| drawn.place_at(point(px(x as f32 + 0.5), y))?.under);
        let mut places: Vec<_> = places.collect();
        places.dedup();
        let characters = places
            .into_iter()
            .filter_map(|at| whole[at..].chars().next());
        characters.collect::<String>()
    };
    (0..rows).map(row).collect::<Vec<_>>().join("/")
}

pub fn plain() -> SpanStyle {
    SpanStyle::default()
}

fn bold() -> SpanStyle {
    SpanStyle {
        weight: Some(FontWeight::BOLD),
        ..plain()
    }
}

fn colored() -> SpanStyle {
    SpanStyle {
        color: Some(red()),
        ..plain()
    }
}

fn link() -> SpanStyle {
    SpanStyle {
        link: Some("https://shop.example".into()),
        ..plain()
    }
}

/// As the characters stand on the screen, and not in the order in which they are read.
fn from_the_left(read: &str) -> String {
    read.chars().rev().collect()
}

#[test]
fn a_blank_between_two_styles_stands_between_their_words() {
    let mut cx = directwrite();
    let small = SpanStyle {
        size: Some(px(14.)),
        ..plain()
    };
    for (spans, wanted) in [
        (vec![("שלום", bold()), (" עולם", plain())], "שלום עולם"),
        (vec![("שלום ", plain()), ("עולם", bold())], "שלום עולם"),
        (vec![("שלום ", bold()), ("עולם", plain())], "שלום עולם"),
        (vec![("שלום", link()), (" עולם", plain())], "שלום עולם"),
        (vec![("שלום", colored()), (" עולם", plain())], "שלום עולם"),
        (vec![("שלום", small), (" עולם", plain())], "שלום עולם"),
        (vec![("שלום", bold()), ("   עולם", plain())], "שלום   עולם"),
        (vec![("שלום ", bold()), ("  עולם", plain())], "שלום   עולם"),
        (vec![("שלום", bold()), (", עולם", plain())], "שלום, עולם"),
        (vec![("שלום,", bold()), (" עולם", plain())], "שלום, עולם"),
        (vec![("שלום", bold()), (" - עולם", plain())], "שלום - עולם"),
        (
            vec![("שלום ", plain()), ("(עולם)", bold()), (" טוב", plain())],
            "שלום (עולם) טוב",
        ),
        (
            vec![("שלום (", plain()), ("עולם", bold()), (") טוב", plain())],
            "שלום (עולם) טוב",
        ),
        (
            vec![("שלום", bold()), (" 123 עולם", plain())],
            "שלום 321 עולם",
        ),
        (
            vec![("שלום ", plain()), ("123", bold()), (" עולם", plain())],
            "שלום 321 עולם",
        ),
        (vec![("של", bold()), ("ום עולם", plain())], "שלום עולם"),
    ] {
        for is_rtl in [false, true] {
            let shown = shown(&mut cx, spans.clone(), is_rtl, 400., 1);
            assert_eq!(shown, from_the_left(wanted), "{spans:?} {is_rtl}");
        }
    }
    cx.quit();
}

#[test]
fn latin_words_keep_their_side_between_styles_from_right_to_left() {
    let mut cx = directwrite();
    let hebrew = |word| from_the_left(word);
    let spans = vec![("שלום", bold()), (" abc עולם", plain())];
    let (one, two) = (hebrew("שלום"), hebrew("עולם"));
    let left = shown(&mut cx, spans.clone(), false, 400., 1);
    assert_eq!(left, format!("{one} abc {two}"));
    let right = shown(&mut cx, spans, true, 400., 1);
    assert_eq!(right, format!("{two} abc {one}"));

    let spans = vec![("ab ", plain()), ("שלום", bold()), (" עולם cd", plain())];
    let left = shown(&mut cx, spans.clone(), false, 400., 1);
    assert_eq!(left, format!("ab {two} {one} cd"));
    let right = shown(&mut cx, spans, true, 400., 1);
    assert_eq!(right, format!("cd {two} {one} ab"));
    cx.quit();
}

#[test]
fn styled_words_keep_their_order_in_rows_that_wrap() {
    let mut cx = directwrite();
    let spans = vec![("שלום ", plain()), ("עולם", bold()), (" טוב", plain())];
    let [first, second] = ["שלום עולם", "טוב"].map(from_the_left);
    for is_rtl in [false, true] {
        let shown = shown(&mut cx, spans.clone(), is_rtl, 115., 2);
        // The blank at which the row wraps is beside the end of its words.
        let first = if is_rtl {
            format!(" {first}")
        } else {
            format!("{first} ")
        };
        assert_eq!(shown, format!("{first}/{second}"), "{is_rtl}");
    }
    cx.quit();
}

#[test]
fn a_drag_over_a_bracket_after_a_hebrew_word_selects_only_the_bracket() {
    let mut cx = directwrite();
    let text = "ab (אבגד) cd";
    let drawn = DrawnText::default();
    let shown = Text {
        drawn: drawn.clone(),
        spans: vec![(text, plain())],
        is_rtl: false,
        width: 400.,
    };
    cx.add_window_view(|_, _| shown);
    let bracket = text.find(')').unwrap();
    let place = |x: usize| drawn.place_at(point(px(x as f32 + 0.5), px(16.))).unwrap();
    let over: Vec<_> = (0..400)
        .filter(|x| place(*x).under == Some(bracket))
        .collect();
    let (first, last) = (over[0], over[over.len() - 1]);
    assert_eq!(place(first).edge..place(last).edge, bracket..bracket + 1);
    cx.quit();
}
