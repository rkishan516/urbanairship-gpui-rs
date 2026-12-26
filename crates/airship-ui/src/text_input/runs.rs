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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Left,
    Right,
    Inside,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Inside => Self::Inside,
        }
    }

    /// From a run to the one beside it on this side.
    fn step(self) -> isize {
        match self {
            Self::Left => -1,
            Self::Right => 1,
            Self::Inside => 0,
        }
    }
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

    fn offset_at(&self, side: Side) -> usize {
        if (side == Side::Left) == self.level.is_ltr() {
            self.range.start
        } else {
            self.range.end
        }
    }
}

fn next(runs: &[Run], ix: usize, step: isize) -> Option<usize> {
    ix.checked_add_signed(step).filter(|ix| *ix < runs.len())
}

/// The last of the runs beside `from` that belong to each other.
fn last(runs: &[Run], from: usize, step: isize, belongs: impl Fn(Level) -> bool) -> usize {
    let mut at = from;
    while let Some(ix) = next(runs, at, step).filter(|ix| belongs(runs[*ix].level)) {
        at = ix;
    }
    at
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
    if side == Side::Inside {
        return Some((ix, side));
    }
    let (outward, inward) = (side.step(), -side.step());
    let beside = next(runs, ix, outward).map(|ix| (ix, runs[ix].level));
    Some(if own.is_rtl() == base.is_rtl() {
        let is_outer = |level: Level| level < own && level.is_rtl() != own.is_rtl();
        match beside.filter(|(_, level)| is_outer(*level)) {
            None => (ix, side),
            Some((beside, level)) => {
                let words = last(runs, ix, inward, |it| it > level);
                let after = next(runs, words, inward);
                if after.is_some_and(|ix| runs[ix].level == level) {
                    (ix, side)
                } else {
                    (last(runs, beside, outward, |it| it >= level), side)
                }
            }
        }
    } else {
        match beside {
            Some((_, level)) if level == own => (ix, side),
            Some((beside, level)) if level > own => {
                (last(runs, beside, outward, |it| it > own), side)
            }
            _ => (last(runs, ix, inward, |it| it >= own), side.other()),
        }
    })
}

/// The places from which and to which a drag selects. If one is at an edge of words inside others
/// and the other one in those words, the browser selects what lies between the two on the screen.
/// The place at the edge is then the one that the words have there, and not the one of the text
/// around them.
pub(super) fn dragged(runs: &[Run], (from, to): (usize, usize), base: Level) -> (usize, usize) {
    // Where the caret is drawn, taken as the edge of the inner words if it is at one.
    let edge = |offset: usize| {
        let (ix, side) = caret(runs, offset, base)?;
        let beside = next(runs, ix, side.step()).filter(|_| side != Side::Inside);
        Some(match beside.map(|beside| (beside, runs[beside].level)) {
            Some((beside, level)) if level > runs[ix].level => (beside, side.other()),
            Some((_, level)) if level == runs[ix].level => (ix, Side::Inside),
            _ => (ix, side),
        })
    };
    let (Some(start), Some(end)) = (edge(from), edge(to)) else {
        return (from, to);
    };
    let is_in_words_of = |(ix, side): (usize, Side), other: usize| {
        let level = runs[ix].level;
        runs[other].level >= level && last(runs, other, side.step(), |it| it >= level) == ix
    };
    let place = |(ix, side): (usize, Side)| runs[ix].offset_at(side);
    if start == end {
        return (from, to);
    }
    if start.1 != Side::Inside {
        let is_opposite = end.1 == start.1.other() && runs[end.0].level >= runs[start.0].level;
        if !is_opposite && is_in_words_of(start, end.0) {
            return (place(start), to);
        }
    } else if end.1 != Side::Inside && is_in_words_of(end, start.0) {
        return (from, place(end));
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
            let found = dragged(&runs, dragged_to, base);
            assert_eq!(found, wanted, "{text:?} {base:?} {dragged_to:?}");
        }
    }
}
