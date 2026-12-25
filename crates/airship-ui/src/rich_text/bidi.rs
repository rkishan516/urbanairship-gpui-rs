use std::ops::Range;

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};
use unicode_segmentation::UnicodeSegmentation;

/// The order of the characters of a text on the screen, by the Unicode Bidirectional Algorithm.
pub(super) struct Order {
    pub(super) is_rtl: bool,
    /// One for each byte, or none if all is from left to right.
    levels: Option<Vec<Level>>,
}

/// Part of a row that is drawn in one direction.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    pub(super) range: Range<usize>,
    pub(super) kind: PieceKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PieceKind {
    LeftToRight,
    RightToLeft,
    /// One character without a direction between words from right to left, as it looks there.
    Mark(char),
}

impl Order {
    /// `is_rtl` is the direction of the paragraph, as `dir` in a browser.
    pub(super) fn of(text: &str, is_rtl: bool) -> Self {
        let is_simple = !is_rtl && text.chars().all(|it| !is_right_to_left(it));
        let levels = (!is_simple).then(|| {
            let base = if is_rtl { Level::rtl() } else { Level::ltr() };
            BidiInfo::new(text, Some(base)).levels
        });
        Self { is_rtl, levels }
    }

    /// The pieces of a part of a line, from left to right on the screen. `styles` are the places
    /// where a style starts. No piece from right to left has more than one.
    pub(super) fn pieces(&self, text: &str, range: Range<usize>, styles: &[usize]) -> Vec<Piece> {
        let Some(levels) = &self.levels else {
            let kind = PieceKind::LeftToRight;
            return vec![Piece { range, kind }];
        };
        let base = if self.is_rtl {
            Level::rtl()
        } else {
            Level::ltr()
        };
        let words_end = range.start + text[range.clone()].trim_end().len();
        let mut runs: Vec<(Range<usize>, Level)> = Vec::new();
        for (ix, character) in text[range.clone()].char_indices() {
            let at = range.start + ix;
            let level = if at < words_end { levels[at] } else { base };
            let end = at + character.len_utf8();
            let is_cut = level.is_rtl() && styles.contains(&at);
            match runs.last_mut() {
                Some((run, last)) if *last == level && !is_cut => run.end = end,
                _ => runs.push((at..end, level)),
            }
        }
        let levels: Vec<_> = runs.iter().map(|run| run.1).collect();
        let mut pieces = Vec::new();
        for ix in BidiInfo::reorder_visual(&levels) {
            let (run, level) = runs[ix].clone();
            if level.is_ltr() {
                let kind = PieceKind::LeftToRight;
                pieces.push(Piece { range: run, kind });
            } else {
                right_to_left(text, run, &mut pieces);
            }
        }
        pieces
    }
}

/// The system takes a text for one from left to right, so the marks at the ends of words from
/// right to left are pieces of their own.
fn right_to_left(text: &str, run: Range<usize>, pieces: &mut Vec<Piece>) {
    let characters: Vec<_> = text[run.clone()].grapheme_indices(true).collect();
    let is_word = |it: &(usize, &str)| it.1.chars().any(is_right_to_left);
    let first = characters.iter().position(is_word);
    let words = first.map(|first| {
        let last = characters.iter().rposition(is_word).unwrap_or(first);
        first..last + 1
    });
    let words = words.unwrap_or(characters.len()..characters.len());
    let range_of = |ix: usize| {
        let (at, character) = characters[ix];
        run.start + at..run.start + at + character.len()
    };
    let mark = |ix: usize| {
        let mut letters = characters[ix].1.chars();
        let kind = match (letters.next(), letters.next()) {
            (Some(only), None) => PieceKind::Mark(mirrored(only)),
            _ => PieceKind::RightToLeft,
        };
        let range = range_of(ix);
        Piece { range, kind }
    };
    pieces.extend((words.end..characters.len()).rev().map(mark));
    if !words.is_empty() {
        pieces.push(Piece {
            range: range_of(words.start).start..range_of(words.end - 1).end,
            kind: PieceKind::RightToLeft,
        });
    }
    pieces.extend((0..words.start).rev().map(mark));
}

fn is_right_to_left(character: char) -> bool {
    use BidiClass::{AL, AN, R, RLE, RLI, RLO};
    matches!(bidi_class(character), AL | AN | R | RLE | RLI | RLO)
}

/// A bracket opens to the other side in text from right to left. Both of a pair take as many
/// bytes.
fn mirrored(character: char) -> char {
    const PAIRS: [(char, char); 7] = [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('<', '>'),
        ('\u{ab}', '\u{bb}'),
        ('\u{2039}', '\u{203a}'),
        ('\u{2264}', '\u{2265}'),
    ];
    for (open, close) in PAIRS {
        if character == open {
            return close;
        }
        if character == close {
            return open;
        }
    }
    character
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pieces of `text` as they stand on the screen, with `/` between them.
    fn shown(text: &str, is_rtl: bool) -> String {
        shown_in_styles(&[text], is_rtl)
    }

    fn shown_in_styles(styles: &[&str], is_rtl: bool) -> String {
        let text = &styles.concat();
        let starts = styles.iter().scan(0, |at, style| {
            *at += style.len();
            Some(*at - style.len())
        });
        let starts: Vec<_> = starts.collect();
        let pieces = Order::of(text, is_rtl).pieces(text, 0..text.len(), &starts);
        let pieces = pieces.into_iter().map(|piece| match piece.kind {
            PieceKind::Mark(mark) => mark.to_string(),
            PieceKind::LeftToRight | PieceKind::RightToLeft => text[piece.range].to_owned(),
        });
        pieces.collect::<Vec<_>>().join("/")
    }

    #[test]
    fn words_and_marks_stand_where_edge_shows_them() {
        for (text, left_to_right, right_to_left) in [
            ("until night.", "until night.", "./until night"),
            ("A (b)!", "A (b)!", "!/A (b)"),
            ("(b) x", "(b) x", "x/ /(/b/)"),
            (
                "F שלום, טקסט 123 abc",
                "F /123/ /שלום, טקסט/ abc",
                "abc/ /123/ /שלום, טקסט/ /F",
            ),
            ("שלום!", "שלום/!", "!/שלום"),
            ("", "", ""),
        ] {
            assert_eq!(shown(text, false), left_to_right, "{text}");
            assert_eq!(shown(text, true), right_to_left, "{text}");
        }
    }

    #[test]
    fn marks_at_the_edge_of_a_style_stand_between_its_words() {
        for (styles, left_to_right, right_to_left) in [
            (&["שלום", " עולם"][..], "עולם/ /שלום", "עולם/ /שלום"),
            (&["שלום ", "עולם"], "עולם/ /שלום", "עולם/ /שלום"),
            (&["שלום, ", " עולם"], "עולם/ / /,/שלום", "עולם/ / /,/שלום"),
            (
                &["אב ", "(גד)", " הו"],
                "הו/ /(/גד/)/ /אב",
                "הו/ /(/גד/)/ /אב",
            ),
            (&["אב", " 12 גד"], "גד/ /12/ /אב", "גד/ /12/ /אב"),
            (&["אב", " x גד"], "אב/ x /גד", "גד/ /x/ /אב"),
            (&["a", "b אב"], "ab /אב", "אב/ /ab"),
        ] {
            let shown = |is_rtl| shown_in_styles(styles, is_rtl);
            assert_eq!(shown(false), left_to_right, "{styles:?}");
            assert_eq!(shown(true), right_to_left, "{styles:?}");
        }
    }

    #[test]
    fn blanks_at_the_end_of_a_row_are_at_the_end_of_its_paragraph() {
        assert_eq!(shown("one two  ", true), " / /one two");
        assert_eq!(shown("שלום  ", false), "שלום/  ");
    }
}
