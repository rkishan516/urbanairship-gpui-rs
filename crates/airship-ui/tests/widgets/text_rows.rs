//! Rows of text in Times New Roman of 28 px, against where Edge 159 breaks and draws the same
//! text with `white-space: pre-wrap` and `overflow-wrap: break-word`, as the Web SDK shows it.

use airship_ui::DrawnText;
use gpui::{TestAppContext, point, px};

use crate::{
    kerning::directwrite,
    right_to_left::{Text, plain},
};

fn draw(cx: &mut TestAppContext, text: &'static str, is_rtl: bool, width: f32) -> DrawnText {
    let drawn = DrawnText::default();
    let shown = Text {
        drawn: drawn.clone(),
        spans: vec![(text, plain())],
        is_rtl,
        width,
    };
    cx.add_window_view(|_, _| shown);
    drawn
}

/// What `find` gives for the places in a row from left to right, each different from the last.
fn over_row<T: PartialEq>(
    row: usize,
    find: impl Fn(gpui::Point<gpui::Pixels>) -> Option<T>,
) -> Vec<T> {
    let y = px(33.6 * row as f32 + 16.);
    let places = (-900..2000).filter_map(|x| find(point(px(x as f32 / 8.), y)));
    let mut places: Vec<_> = places.collect();
    places.dedup();
    places
}

/// Where the rows start, in characters.
#[test]
fn only_blanks_that_hang_in_a_browser_take_no_room() {
    let mut cx = directwrite();
    for (text, wanted) in [
        ("aaaa   bbbb", &[0, 7, 10][..]),
        ("aaaa \tbbbb", &[0, 6, 9]),
        ("aaaa\u{3000}bbbb", &[0, 5, 8]),
        ("aaaa\u{2003}bbbb", &[0, 4, 5, 8]),
        ("aaaa\u{a0}bbbb", &[0, 4, 8]),
        ("aaaa\u{202f}bbbb", &[0, 4, 8]),
        ("aaaa\u{a0} bbbb", &[0, 4, 6, 9]),
        ("aa\u{2003} bbbb", &[0, 2, 4, 7]),
        ("aa\u{a0} bbbb", &[0, 4, 7]),
    ] {
        for is_rtl in [false, true] {
            let drawn = draw(&mut cx, text, is_rtl, 52.);
            let starts = (0..wanted.len()).map(|row| {
                let under = over_row(row, |place| drawn.place_at(place)?.under);
                let first = under.into_iter().min().expect("a character");
                text[..first].chars().count()
            });
            assert_eq!(starts.collect::<Vec<_>>(), wanted, "{text:?} {is_rtl}");
        }
    }
    cx.quit();
}

#[test]
fn a_letter_wider_than_its_box_runs_out_at_the_end_of_its_row() {
    let mut cx = directwrite();
    for (text, is_rtl, width, wanted) in [
        ("WM", false, 20., [(0., 26.44), (0., 24.91)]),
        ("WM", true, 20., [(-6.44, 20.), (-4.91, 20.)]),
        ("של", false, 10., [(0., 17.09), (0., 12.09)]),
        ("של", true, 10., [(-7.09, 10.), (-2.09, 10.)]),
    ] {
        let drawn = draw(&mut cx, text, is_rtl, width);
        for (row, (left, right)) in wanted.into_iter().enumerate() {
            let covered = |place| Some((place, drawn.place_at(place)?.under?)).map(|it| it.0.x);
            let covered = over_row(row, covered);
            let found = [covered[0], covered[covered.len() - 1]].map(|it| it.as_f32());
            assert!(
                (found[0] - left).abs() < 0.3 && (found[1] - right).abs() < 0.3,
                "{text} {is_rtl} row {row}: {found:?} for {left}..{right}",
            );
        }
    }
    cx.quit();
}

/// Where a drag over the first row ends, in characters, from left to right.
#[test]
fn a_drag_past_the_words_of_a_row_takes_the_blanks_at_which_it_wraps() {
    let mut cx = directwrite();
    for (text, is_rtl, width, wanted) in [
        (
            "big red apple pie one",
            false,
            196.,
            &[
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
            ][..],
        ),
        (
            "big red apple pie one",
            true,
            196.,
            &[
                17, 18, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17,
            ],
        ),
        (
            "aaaa      bbbb",
            false,
            70.,
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
        ),
        (
            "aaaa      bbbb",
            true,
            70.,
            &[4, 5, 6, 7, 8, 9, 10, 0, 1, 2, 3, 4],
        ),
        (
            "abc שלום שלום שלום",
            false,
            140.,
            &[0, 1, 2, 3, 4, 8, 7, 6, 5, 4, 9, 8],
        ),
        (
            "abc שלום שלום שלום",
            true,
            140.,
            &[9, 8, 7, 6, 5, 4, 3, 1, 2, 0],
        ),
        (
            "שלום שלום שלום",
            false,
            140.,
            &[9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 10, 9],
        ),
        (
            "שלום שלום שלום",
            true,
            140.,
            &[10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
        ),
        (
            "שלום שלום abc",
            false,
            140.,
            &[0, 8, 7, 6, 5, 4, 3, 2, 1, 9, 10],
        ),
    ] {
        let drawn = draw(&mut cx, text, is_rtl, width);
        let edges = over_row(0, |place| Some(drawn.place_at(place)?.edge));
        let edges: Vec<_> = edges.iter().map(|at| text[..*at].chars().count()).collect();
        assert_eq!(edges, wanted, "{text:?} {is_rtl}");
    }
    cx.quit();
}

/// A browser shows nothing for a carriage return that ends no line, and never wraps there.
#[test]
fn a_lone_carriage_return_takes_no_room() {
    let mut cx = directwrite();
    for (with, without, is_rtl) in [
        ("ab\rcd", "abcd", false),
        ("a\r\rb\nc\rd", "ab\ncd", false),
        ("one two\rthree four", "one twothree four", false),
        ("ab\rcd", "abcd", true),
        ("שלום\rעולם", "שלוםעולם", false),
        ("שלום\rעולם", "שלוםעולם", true),
    ] {
        for width in [300., 60.] {
            let mut places = |text: &'static str| {
                let drawn = draw(&mut cx, text, is_rtl, width);
                let shown = |at: usize| text[..at].replace('\r', "").len();
                let row = |row| over_row(row, |at| Some(shown(drawn.place_at(at)?.edge)));
                [0, 1, 2].map(row)
            };
            let wanted = places(without);
            assert_eq!(places(with), wanted, "{with:?} in {width}, {is_rtl}");
        }
    }
    cx.quit();
}
