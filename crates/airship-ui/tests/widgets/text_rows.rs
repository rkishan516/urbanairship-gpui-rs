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
