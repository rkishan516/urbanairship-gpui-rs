//! The characters of a row as they stand on the screen, and the places of the caret between them.
//!
//! Where text of the other direction starts, two places in the text share an edge on the screen.
//! The rules for that are those of Edge.

use std::ops::Range;

use gpui::{Pixels, px};
use unicode_bidi::{BidiClass, Level, bidi_class};
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Glyph {
    pub(super) offset: usize,
    pub(super) left: Pixels,
}

struct Cell {
    range: Range<usize>,
    left: Pixels,
    right: Pixels,
    /// As it is drawn. Blanks at the end of a row have the level of the paragraph.
    level: Level,
    /// As it is in the whole line.
    level_in_line: Level,
}

/// The characters of a row from left to right.
pub(super) struct Cells {
    cells: Vec<Cell>,
    /// The part of `cells` that goes on with the next row, if that part is of the other direction
    /// than the paragraph.
    continued: Range<usize>,
    is_rtl: bool,
    /// All cells run from left to right, as the paragraph does.
    is_plain: bool,
    range: Range<usize>,
}

pub(super) fn base_of(is_rtl: bool) -> Level {
    if is_rtl { Level::rtl() } else { Level::ltr() }
}

pub(super) fn is_right_to_left(character: char) -> bool {
    use BidiClass::{AL, AN, R, RLE, RLI, RLO};
    matches!(bidi_class(character), AL | AN | R | RLE | RLI | RLO)
}

pub(super) fn is_left_to_right(character: char) -> bool {
    bidi_class(character) == BidiClass::L
}

/// Characters that take no room, such as a mark of direction.
fn is_invisible(character: &str) -> bool {
    let is_format = |it| {
        matches!(it, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    character.chars().all(is_format)
}

/// Glyphs of the same characters.
struct Cluster {
    range: Range<usize>,
    left: Pixels,
    right: Pixels,
}

fn clusters(glyphs: &[Glyph], width: Pixels, end: usize) -> Vec<Cluster> {
    let mut clusters: Vec<Cluster> = Vec::new();
    for (ix, glyph) in glyphs.iter().enumerate() {
        let right = glyphs.get(ix + 1).map_or(width, |next| next.left);
        match clusters.last_mut() {
            Some(last) if last.range.start == glyph.offset => last.right = right,
            _ => clusters.push(Cluster {
                range: glyph.offset..end,
                left: glyph.left,
                right,
            }),
        }
    }
    clusters.sort_by_key(|it| it.range.start);
    for ix in 1..clusters.len() {
        clusters[ix - 1].range.end = clusters[ix].range.start;
    }
    clusters
}

impl Cells {
    /// `start` is the place of the row in the text. The glyphs are in the order of the screen.
    pub(super) fn new(
        text: &str,
        start: usize,
        (glyphs, width): (&[Glyph], Pixels),
        levels: Option<&[Level]>,
        (is_rtl, wraps): (bool, bool),
    ) -> Self {
        let range = start..start + text.len();
        let base = base_of(is_rtl);
        let words_end = start + text.trim_end().len();
        let clusters = clusters(glyphs, width, range.end);
        let mut clusters = clusters.iter().peekable();
        let mut cells: Vec<Cell> = Vec::new();
        let mut characters = text.grapheme_indices(true).peekable();
        let mut x = px(0.);
        while let Some((at, first)) = characters.next() {
            let at = start + at;
            // The characters that share glyphs, which are one if they do not.
            let mut shared = vec![(at, first)];
            let mut end = at + first.len();
            let (mut left, mut right) = (None::<Pixels>, None::<Pixels>);
            while let Some(cluster) = clusters.next_if(|it| it.range.start < end) {
                left = Some(left.map_or(cluster.left, |it| it.min(cluster.left)));
                right = Some(right.map_or(cluster.right, |it| it.max(cluster.right)));
                while let Some((at, next)) =
                    characters.next_if(|it| start + it.0 < cluster.range.end)
                {
                    shared.push((start + at, next));
                    end = start + at + next.len();
                }
            }
            let (left, right) = (left.unwrap_or(x), right.unwrap_or(x));
            let level = |at: usize| levels.map_or(base, |levels| levels[at - start]);
            let is_backward = level(at).is_rtl();
            let is_seen = |ix: usize| ix == 0 || !is_invisible(shared[ix].1);
            let count = (0..shared.len()).filter(|ix| is_seen(*ix)).count();
            let part = (right - left) / count as f32;
            let mut done = 0;
            for (ix, (at, character)) in shared.iter().enumerate() {
                let from = done;
                done += usize::from(is_seen(ix));
                let ends = [from, done].map(|parts| part * parts as f32);
                let (left, right) = if is_backward {
                    (right - ends[1], right - ends[0])
                } else {
                    (left + ends[0], left + ends[1])
                };
                x = if is_backward { left } else { right };
                let in_line = level(*at);
                cells.push(Cell {
                    range: *at..at + character.len(),
                    left,
                    right,
                    level: if *at < words_end { in_line } else { base },
                    level_in_line: in_line,
                });
            }
        }
        let is_plain = !is_rtl && cells.iter().all(|it| it.level_in_line == base);
        let is_other = |cell: &&Cell| cell.level_in_line > base;
        let has_blank = cells.last().is_some_and(|it| it.range.start >= words_end);
        let count = cells.iter().rev().take_while(is_other).count();
        let continued_from = if wraps && has_blank && count > 0 {
            cells[cells.len() - count].range.start
        } else {
            range.end
        };
        if levels.is_some() {
            let middle = |it: &Cell| it.left + it.right;
            cells.sort_by(|a, b| middle(a).partial_cmp(&middle(b)).expect("numbers"));
        }
        let is_continued = |cell: &Cell| cell.range.start >= continued_from;
        let first = cells.iter().position(is_continued);
        let last = cells.iter().rposition(is_continued);
        let continued = first
            .zip(last)
            .map_or(0..0, |(first, last)| first..last + 1);
        Self {
            cells,
            continued,
            is_rtl,
            is_plain,
            range,
        }
    }

    /// The place in the text for a press on one half of a cell.
    fn place(&self, ix: usize, on_right: bool) -> usize {
        if self.continued.contains(&ix) {
            let cells = &self.cells[self.continued.clone()];
            let ix = ix - self.continued.start;
            let outside = cells[ix].level_in_line;
            place(
                cells,
                (ix, on_right),
                |it| it.level_in_line,
                outside,
                self.is_rtl,
            )
        } else {
            let outside = base_of(self.is_rtl);
            place(
                &self.cells,
                (ix, on_right),
                |it| it.level,
                outside,
                self.is_rtl,
            )
        }
    }

    pub(super) fn hit(&self, x: Pixels) -> usize {
        let Some(last) = self.cells.len().checked_sub(1) else {
            return self.range.start;
        };
        let ix = self.cells.partition_point(|it| it.right <= x).min(last);
        let cell = &self.cells[ix];
        self.place(ix, x >= (cell.left + cell.right) / 2.)
    }

    /// The places at the start and at the end of the row.
    pub(super) fn ends(&self) -> [usize; 2] {
        let Some(last) = self.cells.len().checked_sub(1) else {
            return [self.range.start; 2];
        };
        let (left, right) = (self.place(0, false), self.place(last, true));
        if self.is_rtl {
            [right, left]
        } else {
            [left, right]
        }
    }

    /// Where the caret is drawn: where a press would put it there.
    pub(super) fn x_of(&self, offset: usize) -> Pixels {
        // In a row of one direction only the cells beside the place can have a side there.
        let near = if self.is_plain {
            let next = self.cells.partition_point(|it| it.range.start < offset);
            next.saturating_sub(1)..(next + 1).min(self.cells.len())
        } else {
            0..self.cells.len()
        };
        let sides = near.rev().flat_map(|ix| [(ix, true), (ix, false)]);
        let x_at = |(ix, on_right): (usize, bool)| {
            let cell: &Cell = &self.cells[ix];
            if on_right { cell.right } else { cell.left }
        };
        let is_wanted = |(ix, on_right): &(usize, bool)| self.place(*ix, *on_right) == offset;
        let mut sides = sides.filter(is_wanted);
        let continued = self.cells[self.continued.clone()].iter();
        let side = if continued.map(|it| it.range.start).min() == Some(offset) {
            sides.next_back()
        } else {
            sides.next()
        };
        if let Some(side) = side {
            return x_at(side);
        }
        let holds = |it: &&Cell| it.range.contains(&offset);
        let cell = self
            .cells
            .iter()
            .find(holds)
            .filter(|_| offset > self.range.start);
        match cell {
            Some(cell) if cell.level.is_rtl() => cell.right,
            Some(cell) => cell.left,
            None => {
                let at_right = self.is_rtl != (offset >= self.range.end);
                let end = if at_right {
                    self.cells.last()
                } else {
                    self.cells.first()
                };
                end.map_or(px(0.), |it| if at_right { it.right } else { it.left })
            }
        }
    }

    /// Whether the text at the end of the row is not of the direction of the paragraph.
    pub(super) fn ends_inside_words(&self) -> bool {
        let last = self.cells.iter().max_by_key(|it| it.range.start);
        last.is_some_and(|it| it.level_in_line > base_of(self.is_rtl))
    }

    pub(super) fn is_rtl_at(&self, offset: usize) -> Option<bool> {
        let cell = self.cells.iter().find(|it| it.range.contains(&offset));
        cell.map(|it| it.level.is_rtl())
    }

    /// What `range` covers, from left to right.
    pub(super) fn spans(&self, range: &Range<usize>) -> Vec<Range<Pixels>> {
        let is_inside = |cell: &Cell| cell.range.start < range.end && range.start < cell.range.end;
        let runs = self.cells.chunk_by(|a, b| is_inside(a) == is_inside(b));
        let runs = runs.filter(|run| is_inside(&run[0]));
        runs.map(|run| run[0].left..run[run.len() - 1].right)
            .collect()
    }
}

/// Of two directions at an edge, the words of the inner one decide. Their left end is their start
/// in a paragraph from left to right. `outside` is the direction beside the row.
fn place(
    cells: &[Cell],
    (ix, on_right): (usize, bool),
    level_of: impl Fn(&Cell) -> Level,
    outside: Level,
    is_rtl: bool,
) -> usize {
    let own = level_of(&cells[ix]);
    let edge = ix + usize::from(on_right);
    let (left, right) = cells.split_at(edge);
    let beside = if on_right { right.first() } else { left.last() };
    let other = beside.map_or(outside, &level_of);
    if own == other {
        let range = &cells[ix].range;
        return if on_right == own.is_ltr() {
            range.end
        } else {
            range.start
        };
    }
    let inner = own.max(other);
    let are_right = (own > other) != on_right;
    let is_word = |it: &&Cell| level_of(it) >= inner;
    let start = |it: &Cell| it.range.start;
    let end = |it: &Cell| it.range.end;
    let of_end = are_right == is_rtl;
    let words: Vec<&Cell> = if are_right {
        right.iter().take_while(is_word).collect()
    } else {
        left.iter().rev().take_while(is_word).collect()
    };
    let place = if of_end {
        words.into_iter().map(end).max()
    } else {
        words.into_iter().map(start).min()
    };
    place.expect("one side of the edge has words")
}
