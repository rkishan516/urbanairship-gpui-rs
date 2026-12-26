use std::ops::Range;

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};
use unicode_segmentation::UnicodeSegmentation;

use super::line_break::{hangs, without_hanging_blanks};

pub(super) const SOFT_HYPHEN: char = '\u{ad}';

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
    pub(super) level: Level,
}

/// A character of a row.
pub(super) struct Character {
    pub(super) range: Range<usize>,
    pub(super) level: Level,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PieceKind {
    LeftToRight,
    RightToLeft,
    /// A tab, or a `\r` inside a line, which takes no room.
    Gap,
    /// One character as it looks, such as a bracket between words from right to left or the hyphen
    /// at the end of a row.
    Mark(char),
}

impl Order {
    /// `is_rtl` is the direction of the paragraph, as `dir` in a browser.
    pub(super) fn of(text: &str, is_rtl: bool) -> Self {
        let is_simple = !is_rtl && text.chars().all(|it| !is_right_to_left(it));
        let levels = (!is_simple).then(|| {
            let mut levels = BidiInfo::new(text, Some(base_of(is_rtl))).levels;
            // It ends a paragraph, but a browser draws words of one level around it as one run.
            let mut next = 0;
            for (at, _) in text.match_indices('\r').filter(|it| it.0 > 0) {
                if at >= next {
                    next = text.len() - text[at..].trim_start_matches('\r').len();
                }
                if levels.get(next) == Some(&levels[at - 1]) {
                    levels[at] = levels[at - 1];
                }
            }
            // A tab and the blanks in front of it are in the direction of the paragraph.
            for (tab, _) in text.match_indices('\t') {
                let is_blank = |it| bidi_class(it) == BidiClass::WS;
                let words = text[..tab].trim_end_matches(is_blank);
                levels[words.len()..=tab].fill(base_of(is_rtl));
            }
            levels
        });
        Self { is_rtl, levels }
    }

    /// The level of the character at a byte, also where the end of a row draws it in another place.
    pub(super) fn level_at(&self, at: usize) -> Level {
        let level = self.levels.as_ref().and_then(|it| it.get(at));
        level.copied().unwrap_or(base_of(self.is_rtl))
    }

    /// The pieces of a part of a line, from left to right on the screen. `styles` are the places
    /// where a style starts, in order. No piece from right to left has more than one.
    pub(super) fn pieces(&self, text: &str, range: Range<usize>, styles: &[usize]) -> Vec<Piece> {
        let base = base_of(self.is_rtl);
        let mut words = without_hanging_blanks(&text[range.clone()]);
        if words.len() < range.len() || text[range.end..].starts_with(hangs) {
            // The other blanks in front of those are at the end of the paragraph too.
            words = words.trim_end_matches(|it| bidi_class(it) == BidiClass::WS);
        }
        let words_end = range.start + words.len();
        let mut runs: Vec<(Range<usize>, Level)> = Vec::new();
        for (ix, character) in text[range.clone()].char_indices() {
            let at = range.start + ix;
            let level = if at < words_end {
                self.level_at(at)
            } else {
                base
            };
            let end = at + character.len_utf8();
            let is_beside_gap = is_gap(character) || text[..at].ends_with(is_gap);
            let is_cut = is_beside_gap || level.is_rtl() && styles.binary_search(&at).is_ok();
            match runs.last_mut() {
                Some((run, last)) if *last == level && !is_cut => run.end = end,
                _ => runs.push((at..end, level)),
            }
        }
        let levels: Vec<_> = runs.iter().map(|run| run.1).collect();
        let mut pieces = Vec::new();
        for ix in BidiInfo::reorder_visual(&levels) {
            let (run, level) = runs[ix].clone();
            let is_gap = text[run.clone()].starts_with(is_gap);
            if is_gap || level.is_ltr() {
                let kind = if is_gap {
                    PieceKind::Gap
                } else {
                    PieceKind::LeftToRight
                };
                let range = run;
                pieces.push(Piece { range, kind, level });
            } else {
                right_to_left(text, run, level, &mut pieces);
            }
        }
        pieces
    }
}

/// The place in the text of the left or the right edge of a character.
pub(super) fn edge_of(character: &Character, is_right: bool) -> usize {
    if is_right == character.level.is_ltr() {
        character.range.end
    } else {
        character.range.start
    }
}

/// Whether the blank at which a row wraps is in one run with a character of the row. The ends of
/// such a run are no change of direction to a browser.
pub(super) fn continues(row: &[Character], character: &Character, blank: &Character) -> bool {
    let is_same_run =
        |it: &Character| it.range.start < character.range.start || it.level >= blank.level;
    character.level == blank.level && row.iter().all(is_same_run)
}

/// Shows the soft hyphen with which a row ends at `end`.
pub(super) fn show_hyphen(pieces: &mut Vec<Piece>, end: usize) {
    let start = end - SOFT_HYPHEN.len_utf8();
    let Some(ix) = pieces.iter().position(|it| it.range.contains(&start)) else {
        return;
    };
    let piece = &mut pieces[ix];
    let hyphen = Piece {
        range: start..end,
        kind: PieceKind::Mark('-'),
        level: piece.level,
    };
    if piece.range.start == start {
        *piece = hyphen;
    } else {
        piece.range.end = start;
        pieces.insert(ix + 1, hyphen);
    }
}

fn base_of(is_rtl: bool) -> Level {
    if is_rtl { Level::rtl() } else { Level::ltr() }
}

/// The words that begin or end at the left edge of `row[ix]`, or at the right end of the row, and
/// are embedded in the others there. `None` if the direction does not change.
fn embedded_at(row: &[Character], ix: usize, is_rtl: bool) -> Option<Range<usize>> {
    let level = |it: Option<&Character>| it.map_or(base_of(is_rtl), |it| it.level);
    let (before, after) = (level(row[..ix].last()), level(row.get(ix)));
    if before < after {
        let len = row[ix..].iter().take_while(|it| it.level >= after).count();
        Some(ix..ix + len)
    } else if before > after {
        let words = row[..ix].iter().rev();
        let len = words.take_while(|it| it.level >= before).count();
        Some(ix - len..ix)
    } else {
        None
    }
}

/// Where in the text a browser puts the caret for a press at the left edge of `row[ix]`, or at
/// the right end of the row. The characters are in the order in which they are drawn. Where
/// the direction changes, two places in the text share an edge on the screen. The words that
/// are embedded in the others decide then, and their left end is their start in a paragraph
/// from left to right.
pub(super) fn caret(row: &[Character], ix: usize, is_rtl: bool) -> Option<usize> {
    if let Some(words) = embedded_at(row, ix, is_rtl) {
        let starts_words = words.start == ix;
        let words = row[words].iter();
        return if starts_words == is_rtl {
            words.map(|it| it.range.end).max()
        } else {
            words.map(|it| it.range.start).min()
        };
    }
    let before = ix.checked_sub(1).map(|ix| edge_of(&row[ix], true));
    let after = row.get(ix).map(|it| edge_of(it, false));
    if row.get(ix).is_some_and(|it| it.level.is_rtl()) {
        after.or(before)
    } else {
        before.or(after)
    }
}

/// The ends of what a browser selects when the mouse is dragged from `anchor` to `head`, which are
/// places of [`caret`] in one row. An end where the direction changes stands for either of two
/// places. If the other end is inside the words that are embedded there, it is the place from
/// which the selection covers what the pointer went over. `blank` is the one at which the row wraps.
pub(super) fn dragged(
    row: &[Character],
    blank: Option<&Character>,
    (anchor, head): (usize, usize),
    is_rtl: bool,
) -> (usize, usize) {
    let edge = |at| (0..=row.len()).find(|ix| caret(row, *ix, is_rtl) == Some(at));
    let (Some(from), Some(to)) = (edge(anchor), edge(head)) else {
        return (anchor, head);
    };
    // Whether the direction changes at `at`, and the place there that covers up to `other`.
    let change = |at: usize, other: usize| {
        let words = embedded_at(row, at, is_rtl)?;
        let starts_words = words.start == at;
        let character = &row[if starts_words { at } else { at - 1 }];
        if blank.is_some_and(|blank| continues(row, character, blank)) {
            return None;
        }
        let is_inside = words.start < other && other < words.end;
        // Words that are embedded once more, as a number is, can end what the pointer went over.
        let is_far_end = embedded_at(row, other, is_rtl)
            .is_some_and(|inner| (inner.start == other) != starts_words);
        Some((is_inside && !is_far_end).then(|| edge_of(character, !starts_words)))
    };
    if let Some(place) = change(from, to) {
        (place.unwrap_or(anchor), head)
    } else {
        let place = change(to, from).flatten();
        (anchor, place.unwrap_or(head))
    }
}

/// The system takes a text for one from left to right, so the marks at the ends of words from
/// right to left are pieces of their own.
fn right_to_left(text: &str, run: Range<usize>, level: Level, pieces: &mut Vec<Piece>) {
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
        Piece { range, kind, level }
    };
    pieces.extend((words.end..characters.len()).rev().map(mark));
    if !words.is_empty() {
        pieces.push(Piece {
            range: range_of(words.start).start..range_of(words.end - 1).end,
            kind: PieceKind::RightToLeft,
            level,
        });
    }
    pieces.extend((0..words.start).rev().map(mark));
}

fn is_gap(character: char) -> bool {
    matches!(character, '\t' | '\r')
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
            _ => text[piece.range].to_owned(),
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
            (
                "a \tשלום \tטקסט",
                "a /\t/שלום/ /\t/טקסט",
                "טקסט/\t/ /שלום/\t/ /a",
            ),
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

    fn row_of(text: &str, words: Range<usize>, is_rtl: bool) -> Vec<Character> {
        let mut row = Vec::new();
        for piece in Order::of(text, is_rtl).pieces(text, words, &[]) {
            let characters = text[piece.range.clone()].char_indices().map(|(ix, it)| {
                let start = piece.range.start + ix;
                let range = start..start + it.len_utf8();
                let level = piece.level;
                Character { range, level }
            });
            if piece.level.is_rtl() {
                row.extend(characters.rev());
            } else {
                row.extend(characters);
            }
        }
        row
    }

    /// Where the caret goes at each edge of the characters of a row, from left to right, in
    /// characters from the start.
    fn carets(text: &str, is_rtl: bool) -> Vec<usize> {
        let row = row_of(text, 0..text.len(), is_rtl);
        let places = (0..=row.len()).filter_map(|ix| caret(&row, ix, is_rtl));
        places.map(|at| text[..at].chars().count()).collect()
    }

    #[test]
    fn a_press_puts_the_caret_where_edge_puts_it() {
        for (text, left_to_right, right_to_left) in [
            (
                "ab (אבגד) cd",
                &[0, 1, 2, 3, 4, 7, 6, 5, 8, 9, 10, 11, 12][..],
                &[12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0][..],
            ),
            (
                "שלום 50% עולם",
                &[0, 12, 11, 10, 9, 5, 6, 7, 8, 4, 3, 2, 1, 13],
                &[13, 12, 11, 10, 9, 8, 6, 7, 5, 4, 3, 2, 1, 0],
            ),
            (
                "שלום 12 ab",
                &[5, 6, 7, 4, 3, 2, 1, 7, 8, 9, 10],
                &[10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
            ),
            (
                "אב cd 12 גד",
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
                &[11, 10, 9, 8, 4, 5, 6, 7, 3, 2, 1, 0],
            ),
            ("אב!", &[0, 1, 2, 3], &[3, 2, 1, 0]),
        ] {
            assert_eq!(carets(text, false), left_to_right, "{text}");
            assert_eq!(carets(text, true), right_to_left, "{text}");
        }
    }

    /// Drags with the mouse in Edge, in characters. The row ends at a blank or at the end.
    #[test]
    fn a_drag_past_words_of_the_other_direction_selects_what_it_went_over() {
        for (text, is_rtl, drag, there) in [
            ("office", true, (4, 0), (4, 6)),
            ("office", true, (1, 0), (1, 6)),
            ("office", true, (3, 6), (3, 0)),
            ("office", true, (6, 4), (0, 4)),
            ("office", true, (6, 0), (6, 0)),
            ("office", true, (3, 1), (3, 1)),
            ("office| apple", true, (4, 6), (4, 6)),
            ("office| apple", true, (6, 1), (6, 1)),
            ("red שלוםא", false, (7, 9), (7, 4)),
            ("red שלוםא", false, (4, 7), (9, 7)),
            ("red שלוםא", false, (7, 0), (7, 0)),
            ("red שלוםא", false, (3, 9), (3, 9)),
            ("שלום 12 עולם", false, (0, 5), (12, 5)),
            ("שלום 12 עולם", false, (0, 7), (0, 7)),
            ("red שלוםא| עולםא", false, (7, 9), (7, 9)),
            ("red שלוםא| עולםא", false, (9, 7), (9, 7)),
        ] {
            let end = text.find('|');
            let text = &text.replace('|', "");
            let words = 0..end.unwrap_or(text.len());
            let level = Order::of(text, is_rtl).level_at(words.end);
            let blank = end.map(|end| Character {
                range: end..end + 1,
                level,
            });
            let row = row_of(text, words, is_rtl);
            let byte = |at| text.char_indices().nth(at).map_or(text.len(), |it| it.0);
            let character = |at| text[..at].chars().count();
            let drag = (byte(drag.0), byte(drag.1));
            let (anchor, head) = dragged(&row, blank.as_ref(), drag, is_rtl);
            assert_eq!((character(anchor), character(head)), there, "{text}");
        }
    }

    #[test]
    fn blanks_at_the_end_of_a_row_are_at_the_end_of_its_paragraph() {
        assert_eq!(shown("one two  ", true), " / /one two");
        assert_eq!(shown("שלום  ", false), "שלום/  ");
    }

    /// The words on both sides are paragraphs of their own, but without a blank or a mark between
    /// them they are one run.
    #[test]
    fn words_around_a_carriage_return_stand_where_edge_shows_them() {
        for (text, left_to_right, right_to_left) in [
            ("ab\rcd", "ab/\r/cd", "ab/\r/cd"),
            ("ab\r cd", "ab/\r/ cd", "cd/ /\r/ab"),
            ("ab \r cd", "ab /\r/ cd", "cd/ /\r/ /ab"),
            ("ab\r, cd", "ab/\r/, cd", "cd/ /,/\r/ab"),
            ("a\rשלום\rb", "a/\r/שלום/\r/b", "b/\r/שלום/\r/a"),
        ] {
            assert_eq!(shown(text, false), left_to_right, "{text:?}");
            assert_eq!(shown(text, true), right_to_left, "{text:?}");
        }
    }

    /// The first row of a text that goes on after the blank, with that blank left out.
    #[test]
    fn wide_blanks_before_the_blank_of_a_wrap_are_at_the_end_of_its_paragraph() {
        for (row, next, is_rtl, wanted) in [
            ("one\u{2003}", " two", true, "\u{2003}/one"),
            ("one\u{a0}\u{2003}", " two", true, "\u{2003}/one\u{a0}"),
            ("one.\u{2003}", " two", true, "\u{2003}/one."),
            ("שלום\u{2003}", "\u{3000}עולם", false, "שלום/\u{2003}"),
            // A blank that does not hang and one that is the last of its row stay with the words.
            ("one\u{a0}", " two", true, "one\u{a0}"),
            ("one\u{2003}\u{a0}", " two", true, "one\u{2003}\u{a0}"),
            ("one\u{2003}\u{200b}", " two", true, "one\u{2003}\u{200b}"),
            ("one\u{2003}", "two", true, "one\u{2003}"),
        ] {
            let text = [row, next].concat();
            let order = Order::of(&text, is_rtl);
            let pieces = order.pieces(&text, 0..row.len(), &[]);
            let pieces = pieces.iter().map(|it| &text[it.range.clone()]);
            assert_eq!(pieces.collect::<Vec<_>>().join("/"), wanted, "{text:?}");
        }
    }
}
