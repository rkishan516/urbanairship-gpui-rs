//! Soft hyphens in Times New Roman of 28 px, against where Edge 159 draws the same letters.

use airship_ui::DrawnText;
use gpui::{TestAppContext, point, px};

use crate::{
    kerning::directwrite,
    right_to_left::{Text, plain},
};

/// The letters of each row, with the left end of the first on the screen and the right end of the
/// last.
fn rows(
    cx: &mut TestAppContext,
    text: &'static str,
    is_rtl: bool,
    width: f32,
) -> Vec<(String, f32, f32)> {
    let drawn = DrawnText::default();
    let shown = Text {
        drawn: drawn.clone(),
        spans: vec![(text, plain())],
        is_rtl,
        width,
    };
    cx.add_window_view(|_, _| shown);
    let row = |ix: usize| {
        let y = px(33.6 * ix as f32 + 16.);
        let under = |x: &f32| drawn.place_at(point(px(*x), y))?.under;
        let is_letter = |it: &char| it.is_alphabetic();
        let letter = |x: &f32| text[under(x)?..].chars().next().filter(is_letter);
        let places = (0..(width * 8.) as usize).map(|x| x as f32 / 8.);
        let places: Vec<_> = places.filter(|x| letter(x).is_some()).collect();
        let mut starts: Vec<_> = places.iter().filter_map(under).collect();
        starts.sort_unstable();
        starts.dedup();
        let letters = starts.iter().filter_map(|at| text[*at..].chars().next());
        let ends = places.first().zip(places.last());
        let (left, right) = ends.map_or((0., 0.), |(left, right)| (*left, *right));
        (letters.collect(), left, right)
    };
    let mut rows: Vec<(String, f32, f32)> = (0..8).map(row).collect();
    // Below the last row there are no letters.
    while rows.pop_if(|row| row.0.is_empty()).is_some() {}
    rows
}

#[test]
fn a_row_that_ends_at_a_soft_hyphen_shows_one() {
    let mut cx = directwrite();
    for (text, is_rtl, width, wanted) in [
        (
            "won\u{ad}der\u{ad}ful",
            false,
            105.,
            &[("wonder", 0., 83.98), ("ful", 0., 31.11)][..],
        ),
        // The hyphen is on the right of the word, which moves it to the left.
        (
            "won\u{ad}der\u{ad}ful",
            true,
            105.,
            &[("wonder", 11.69, 95.67), ("ful", 73.89, 105.)],
        ),
        // Without the hyphen there would be room for the first two parts.
        (
            "won\u{ad}der\u{ad}ful",
            false,
            84.,
            &[("won", 0., 48.23), ("derful", 0., 66.86)],
        ),
        // Here the hyphen has no room, but the rest of the word has.
        (
            "won\u{ad}der\u{ad}l",
            true,
            92.5,
            &[("wonderl", 0.73, 92.5)],
        ),
        ("won\u{ad}der", true, 120., &[("wonder", 36.02, 120.)]),
        (
            "won\u{ad} der",
            true,
            70.,
            &[("won", 12.44, 60.67), ("der", 34.23, 70.)],
        ),
        (
            "שלום\u{ad}עולם",
            false,
            70.,
            &[("שלום", 9.33, 60.52), ("עולם", 0., 46.81)],
        ),
        (
            "שלום\u{ad}עולם",
            true,
            70.,
            &[("שלום", 18.81, 70.), ("עולם", 23.19, 70.)],
        ),
        (
            "wonderful\u{ad}ly",
            true,
            117.,
            &[("wonderfu", 9.7, 117.), ("lly", 87.44, 117.)],
        ),
    ] {
        let found = rows(&mut cx, text, is_rtl, width);
        let is_near = |a: &(String, f32, f32), b: &(&str, f32, f32)| {
            a.0 == b.0 && (a.1 - b.1).abs() < 0.3 && (a.2 - b.2).abs() < 0.3
        };
        let is_alike = found.len() == wanted.len()
            && found
                .iter()
                .zip(wanted)
                .all(|(found, wanted)| is_near(found, wanted));
        assert!(is_alike, "{found:?} and not {wanted:?} in {width}");
    }
    cx.quit();
}

#[test]
fn a_hyphen_without_room_has_a_row_of_its_own() {
    let mut cx = directwrite();
    let mut letters = |width| {
        let rows = rows(&mut cx, "won\u{ad}der", false, width);
        rows.into_iter().map(|row| row.0).collect::<Vec<_>>()
    };
    assert_eq!(letters(24.), ["w", "o", "n", "d", "er"]);
    assert_eq!(letters(20.), ["w", "o", "n", "", "d", "e", "r"]);
    cx.quit();
}
