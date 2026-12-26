//! Where a browser draws the caret between words of both directions, and which of those directions
//! counts there. The rules are those of Chromium.

use std::ops::Range;

use unicode_bidi::Level;

/// Characters of a row that follow each other and are drawn in one direction.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Run {
    pub(super) range: Range<usize>,
    pub(super) level: Level,
    /// Which characters of the row they are, counted from the left.
    pub(super) cells: Range<usize>,
}

/// Where a line goes on with its next row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Wraps {
    AfterBlanks,
    InWord,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Left,
    Right,
    Inside,
}

impl Run {
    fn side_of(&self, offset: usize) -> Side {
        if self.range.start < offset && offset < self.range.end {
            Side::Inside
        } else if (offset == self.range.start) == self.level.is_ltr() {
            Side::Left
        } else {
            Side::Right
        }
    }
}

/// The runs of a row, both from left to right.
pub(super) fn runs(characters: impl Iterator<Item = (Range<usize>, Level)>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (ix, (range, level)) in characters.enumerate() {
        if let Some(run) = runs.last_mut().filter(|run| run.level == level) {
            let follows = if level.is_ltr() {
                run.range.end == range.start
            } else {
                range.end == run.range.start
            };
            if follows {
                run.range.start = run.range.start.min(range.start);
                run.range.end = run.range.end.max(range.end);
                run.cells.end = ix + 1;
                continue;
            }
        }
        let cells = ix..ix + 1;
        runs.push(Run {
            range,
            level,
            cells,
        });
    }
    runs
}

/// The run that the caret at `offset` belongs to, and its side there. Of two runs that meet at
/// `offset` it is the left one at first. At the edge of words inside others the caret moves on to
/// the far side of those words.
pub(super) fn caret(runs: &[Run], offset: usize, base: Level) -> Option<(usize, Side)> {
    let touches = |run: &Run| run.range.start <= offset && offset <= run.range.end;
    let ix = runs.iter().position(touches)?;
    let own = runs[ix].level;
    let side = runs[ix].side_of(offset);
    let (outward, inward, other) = match side {
        Side::Left => (-1, 1, Side::Right),
        Side::Right => (1, -1, Side::Left),
        Side::Inside => return Some((ix, side)),
    };
    let next = |ix: usize, step| ix.checked_add_signed(step).filter(|ix| *ix < runs.len());
    let last = |from: usize, step: isize, belongs: &dyn Fn(Level) -> bool| {
        let mut at = from;
        while let Some(ix) = next(at, step).filter(|ix| belongs(runs[*ix].level)) {
            at = ix;
        }
        at
    };
    let beside = next(ix, outward);
    let level = beside.map(|ix| runs[ix].level);
    Some(if own.is_rtl() == base.is_rtl() {
        match beside.zip(level).filter(|(_, level)| *level < own) {
            None => (ix, side),
            Some((beside, level)) => {
                let first = next(last(ix, inward, &|it| it > level), inward);
                if first.is_some_and(|ix| runs[ix].level == level) {
                    (ix, side)
                } else {
                    let ix = last(beside, outward, &|it| it >= level);
                    let is_same_way = runs[ix].level.is_rtl() == own.is_rtl();
                    (ix, if is_same_way { other } else { side })
                }
            }
        }
    } else {
        match beside.zip(level) {
            Some((_, level)) if level == own => (ix, side),
            Some((beside, level)) if level > own => (last(beside, outward, &|it| it > own), side),
            _ => (last(ix, inward, &|it| it >= own), other),
        }
    })
}

/// The places from which and to which a drag selects. If one is at an end of words that run
/// against the paragraph and the other inside them, the browser selects what lies between the two
/// on the screen, which goes on to the other end of those words. Words that wrap have one end on
/// the row, which is that of its blanks if it has some.
pub(super) fn dragged(
    runs: &[Run],
    (from, to): (usize, usize),
    base: Level,
    wraps: Option<Wraps>,
) -> (usize, usize) {
    let row_end = runs.iter().map(|run| run.range.end).max();
    let against = runs.chunk_by(|a, b| (a.level > base) == (b.level > base));
    let against = against.filter(|words| words[0].level > base);
    for words in against {
        let start = words.iter().map(|run| run.range.start).min();
        let end = words.iter().map(|run| run.range.end).max();
        let Some((start, end)) = start.zip(end) else {
            continue;
        };
        let wraps = wraps.filter(|_| Some(end) == row_end);
        let is_end = |at: usize| {
            at == start && wraps != Some(Wraps::AfterBlanks)
                || at == end && wraps != Some(Wraps::InWord)
        };
        let is_inside = |at: usize| {
            let is_in = |run: &Run| run.range.start < at && at < run.range.end;
            words.iter().any(is_in)
        };
        let other_end = |at: usize| start + end - at;
        if is_end(from) && is_inside(to) {
            return (other_end(from), to);
        }
        if is_end(to) && is_inside(from) {
            return (from, other_end(to));
        }
    }
    (from, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_bidi::BidiInfo;

    fn runs_of(text: &str, base: Level) -> Vec<Run> {
        let info = BidiInfo::new(text, Some(base));
        let line = 0..text.len();
        let levels = info.reordered_levels(&info.paragraphs[0], line);
        let characters: Vec<_> = text.char_indices().collect();
        let of_characters: Vec<_> = characters.iter().map(|(ix, _)| levels[*ix]).collect();
        let order = BidiInfo::reorder_visual(&of_characters);
        runs(order.into_iter().map(|at| {
            let (ix, character) = characters[at];
            (ix..ix + character.len_utf8(), levels[ix])
        }))
    }

    /// How many characters of the row are left of the caret at each place.
    fn carets(text: &str, base: Level) -> Vec<usize> {
        let runs = runs_of(text, base);
        let places = text.char_indices().map(|(ix, _)| ix).chain([text.len()]);
        let left_of = |offset| {
            let (ix, side) = caret(&runs, offset, base).expect("a run");
            let Run {
                range,
                level,
                cells,
            } = &runs[ix];
            match side {
                Side::Left => cells.start,
                Side::Right => cells.end,
                Side::Inside => {
                    let before = text[range.start..offset].chars().count();
                    if level.is_rtl() {
                        cells.end - before
                    } else {
                        cells.start + before
                    }
                }
            }
        };
        places.map(left_of).collect()
    }

    #[test]
    fn the_caret_is_on_the_side_that_a_browser_takes() {
        let [ltr, rtl] = [Level::ltr(), Level::rtl()];
        // Read from where Edge 159 draws it.
        for (text, base, wanted) in [
            ("boats", rtl, &[5, 1, 2, 3, 4, 0][..]),
            ("שלום", ltr, &[0, 3, 2, 1, 4]),
            ("שלום 12 ab", ltr, &[0, 6, 5, 4, 3, 0, 1, 7, 8, 9, 10]),
            (
                "שלום 50% עולם",
                ltr,
                &[0, 12, 11, 10, 9, 5, 6, 7, 8, 4, 3, 2, 1, 13],
            ),
            (
                "שלום 50% עולם",
                rtl,
                &[13, 12, 11, 10, 9, 8, 6, 7, 5, 4, 3, 2, 1, 0],
            ),
        ] {
            assert_eq!(carets(text, base), wanted, "{text:?} {base:?}");
        }
    }

    #[test]
    fn a_drag_inside_words_against_the_paragraph_selects_what_it_covers() {
        let [ltr, rtl] = [Level::ltr(), Level::rtl()];
        // Read from what Edge 159 selects.
        for (text, base, dragged_to, wanted) in [
            ("boats", rtl, (2, 5), (2, 0)),
            ("boats", rtl, (2, 0), (2, 5)),
            ("boats", rtl, (2, 3), (2, 3)),
            ("boats", ltr, (2, 5), (2, 5)),
            ("boats", rtl, (0, 5), (0, 5)),
        ] {
            let runs = runs_of(text, base);
            let found = dragged(&runs, dragged_to, base, None);
            assert_eq!(found, wanted, "{text:?} {base:?} {dragged_to:?}");
        }
    }
}
