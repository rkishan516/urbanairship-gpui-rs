//! Where the word keys of a browser on Windows put the caret.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Class {
    /// Letters, digits and the underscore.
    Word,
    /// Punctuation, symbols and emoji.
    Sign,
    Space,
    /// A newline and the spaces after it.
    Newline,
}

impl Class {
    fn of(grapheme: &str) -> Self {
        match grapheme.chars().next() {
            Some('\n') => Self::Newline,
            Some(c) if c.is_whitespace() => Self::Space,
            Some(c) if c.is_alphanumeric() || c == '_' => Self::Word,
            _ => Self::Sign,
        }
    }
}

/// Whether `sign` is part of the word around it, as in "it's" and "1,000.5".
fn joins(before: &str, sign: &str, after: &str) -> bool {
    let both = |is: fn(char) -> bool| before.ends_with(is) && after.starts_with(is);
    match sign {
        "'" | "\u{2019}" => both(char::is_alphabetic),
        "." | "," => both(char::is_numeric),
        _ => false,
    }
}

/// Whether `grapheme` is a direction mark. It belongs to the word or the sign before it.
fn is_mark(grapheme: &str) -> bool {
    matches!(grapheme, "\u{200e}" | "\u{200f}")
}

/// Runs of one class.
fn runs(text: &str) -> Vec<(Range<usize>, Class)> {
    let mut runs: Vec<(Range<usize>, Class)> = Vec::new();
    for (start, grapheme) in text.grapheme_indices(true) {
        let end = start + grapheme.len();
        let class = match runs.last() {
            Some(&(_, before @ (Class::Word | Class::Sign))) if is_mark(grapheme) => before,
            _ if joins(&text[..start], grapheme, &text[end..]) => Class::Word,
            _ => Class::of(grapheme),
        };
        match runs.last_mut() {
            Some((run, of))
                if (*of == class && class != Class::Newline)
                    || (*of == Class::Newline && class == Class::Space) =>
            {
                run.end = end;
            }
            _ => runs.push((start..end, class)),
        }
    }
    runs
}

/// The runs, with those of letters split where the script has no spaces.
fn parts(text: &str) -> impl Iterator<Item = (Range<usize>, Class)> + '_ {
    runs(text).into_iter().flat_map(|(run, class)| {
        if class != Class::Word {
            return vec![(run, class)];
        }
        let words = text[run.clone()].split_word_bound_indices();
        words
            .map(|(ix, word)| (run.start + ix..run.start + ix + word.len(), class))
            .collect()
    })
}

/// The start of the word or run of signs after the one at `offset`. Spaces at
/// the end of the text are a stop of their own.
pub(super) fn next(text: &str, offset: usize) -> usize {
    let mut parts = parts(text).skip_while(|(part, _)| part.end <= offset);
    let Some((here, class)) = parts.next() else {
        return text.len();
    };
    match parts.next() {
        Some((spaces, Class::Space)) if class != Class::Space && spaces.end < text.len() => {
            spaces.end
        }
        _ => here.end,
    }
}

/// The start of the word or run of signs before `offset`. The start of a line is a stop that the
/// key does not leave, unless the line is empty.
pub(super) fn previous(text: &str, offset: usize) -> usize {
    let line = text[..offset].rfind('\n').map_or(0, |ix| ix + 1);
    if line == offset {
        let is_empty = text[offset..].is_empty() || text[offset..].starts_with('\n');
        return if is_empty {
            offset.saturating_sub(1)
        } else {
            offset
        };
    }
    parts(&text[line..])
        .take_while(|(part, _)| line + part.start < offset)
        .filter(|(_, class)| matches!(class, Class::Word | Class::Sign))
        .last()
        .map_or(line, |(part, _)| line + part.start)
}

/// The words of a line and what is between them, as a double click takes them.
pub(super) fn units(line: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    line.split_word_bound_indices().flat_map(move |(ix, word)| {
        let end = ix + word.len();
        let mut start = ix;
        let mut units = Vec::new();
        for (sign, text) in word.match_indices(['.', ':']) {
            let sign = ix + sign..ix + sign + text.len();
            if !joins(&line[..sign.start], text, &line[sign.end..]) {
                units.extend([start..sign.start, sign.clone()]);
                start = sign.end;
            }
        }
        units.push(start..end);
        units.retain(|unit| !unit.is_empty());
        units
    })
}

/// The end of the word after `offset`, where the word key goes on macOS and Linux.
pub(super) fn next_end(text: &str, offset: usize) -> usize {
    text[offset..]
        .unicode_word_indices()
        .next()
        .map_or(text.len(), |(ix, word)| offset + ix + word.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The offsets that `step` reaches one after the other from `start`.
    fn stops(text: &str, start: usize, step: fn(&str, usize) -> usize) -> Vec<usize> {
        let mut at = start;
        std::iter::from_fn(|| {
            let next = step(text, at);
            (next != at).then(|| {
                at = next;
                next
            })
        })
        .collect()
    }

    /// Takes the marks out of `marked` and returns where they were.
    fn unmarked(marked: &str) -> (String, Vec<usize>) {
        let mut marks = Vec::new();
        let mut text = String::new();
        for part in marked.split('|') {
            text.push_str(part);
            marks.push(text.len());
        }
        (text, marks)
    }

    #[test]
    fn both_ways_stop_where_a_browser_does() {
        // Measured in Edge 159 on Windows. A mark is a stop.
        let table = [
            "one |two  |thr|-|ee|, |four|.|five |(|six|) |7a_b",
            "don't |it\u{2019}s |3.14 |a|,|b |x|:|y |(?! |--|z|) |n\u{e9}e |e\u{301}t",
            "\u{1F469}\u{200d}\u{1F469}\u{200d}\u{1F467} |ok|\u{1F600}|ok |#|tag |a|@|b|.|c",
            "1,000 |$|5 |\u{30ab}\u{30bf}\u{30ab}\u{30ca}|\u{3072}|\u{3089} |\u{ab} |q |\u{bb}",
            "world  \t x\u{a0}|y |a_b |_ |__c |'|q|' |\"|r|\" |(\"|s|\") |e|.|g|. |U|.|S|.|A|. |z",
            "http|://|a|.|b|/|c|?|d|=|1 |3|.|a |a|.|3 |1|:|2 |\u{1F600}\u{1F600}! |$+|5|% |x",
            "x|' |'|tis |+-= |\u{20ac}|5 |a|-|b |... |end",
        ];
        for marked in table {
            let marked = marked.replace("\t x", "\t |x");
            let (text, mut marks) = unmarked(&marked);
            assert_eq!(stops(&text, 0, next), marks, "{marked}, to the right");
            marks.pop();
            marks.reverse();
            marks.push(0);
            assert_eq!(
                stops(&text, text.len(), previous),
                marks,
                "{marked}, to the left"
            );
        }
    }

    #[test]
    fn spaces_at_the_ends_and_newlines() {
        // Stops to the right, measured the same way.
        let table = [
            "7a_b|  ",
            "  |ab |\"|c |d|\"|  ",
            "ab |cd|\n|\n  |ef |gh|\n|ij",
            "ab  |\n  |\n|cd|.|\n  ",
        ];
        for marked in table {
            let (text, marks) = unmarked(marked);
            assert_eq!(stops(&text, 0, next), marks, "{marked:?}");
        }
        assert_eq!(stops("  ab \"c d\"  ", 12, previous), [9, 8, 6, 5, 2, 0]);
        // The key stays at the start of a line that has text.
        let table: [(&str, usize, &[usize]); 5] = [
            ("ab cd\n\n  ef", 11, &[9, 7]),
            ("ab\n\ncd", 6, &[4]),
            ("ab\n\ncd", 3, &[2, 0]),
            ("a\tb\n\tc\nd", 7, &[]),
            ("a\tb\n\tc\nd", 6, &[5, 4]),
        ];
        for (text, start, marks) in table {
            assert_eq!(stops(text, start, previous), marks, "{text:?} from {start}");
        }
    }

    #[test]
    fn a_direction_mark_belongs_to_what_is_before_it() {
        let text = "ab\u{200f} (c)\u{200e} d";
        assert_eq!(stops(text, 0, next), [6, 7, 8, 13, 14]);
        assert_eq!(stops(text, 14, previous), [13, 8, 7, 6, 0]);
    }

    #[test]
    fn a_double_click_takes_the_words_of_a_browser() {
        // Measured in Edge 159 on Windows. A mark is an end of what a double click takes.
        let table = [
            "a|.|b| |a|:|b| |1|:|2| |3.14| |1,5| |1;2",
            "a|.|.|b| |x|.|y|.|z| |a_b| |x's| |a\u{b7}b| |\u{5d4}\"\u{5e8}",
        ];
        for marked in table {
            let (text, marks) = unmarked(marked);
            let ends: Vec<usize> = units(&text).map(|unit| unit.end).collect();
            assert_eq!(ends, marks, "{marked}");
        }
    }
}
