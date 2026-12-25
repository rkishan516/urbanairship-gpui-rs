use std::ops::Range;

use gpui::{
    Bounds, Pixels, Point, ShapedLine, SharedString, Size, TextAlign, TextRun, Window, point, px,
    size,
};
use unicode_segmentation::UnicodeSegmentation;

const ELLIPSIS: &str = "\u{2026}";
/// Rounding must not wrap text that was measured to fit.
const TOLERANCE: Pixels = px(0.5);

/// A stretch of text in one style.
#[derive(Clone)]
pub(super) struct Run {
    pub(super) range: Range<usize>,
    pub(super) style: TextRun,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    pub(super) link: Option<usize>,
}

/// The styled text of an element. The runs cover the text in order, and there is
/// at least one.
pub(super) struct Source {
    pub(super) text: SharedString,
    pub(super) runs: Vec<Run>,
    /// How high a row without any style of its own is.
    pub(super) line_height: Pixels,
}

/// Part of a row in one font size.
struct Segment {
    x: Pixels,
    /// Where the segment starts in the source, or `None` for the ellipsis.
    start: Option<usize>,
    line: ShapedLine,
    line_height: Pixels,
    baseline: Pixels,
}

struct Row {
    y: Pixels,
    height: Pixels,
    baseline: Pixels,
    width: Pixels,
    indent: Pixels,
    segments: Vec<Segment>,
}

/// Text broken into rows. Unlike GPUI's own text element it mixes font sizes on
/// one baseline, and it finds links in centred and right-aligned rows.
pub(super) struct Flow {
    rows: Vec<Row>,
    size: Size<Pixels>,
}

struct BrokenRow {
    range: Range<usize>,
    width: Pixels,
}

impl Flow {
    /// Breaks the text at the width of `area`. If a height is given, the rows that
    /// fit are in the middle of it, and one row is there in any case.
    pub(super) fn new(
        source: &Source,
        area: Size<Option<Pixels>>,
        max_lines: Option<usize>,
        window: &Window,
    ) -> Self {
        let Size { width, height } = area;
        let fitting = height.map(|it| ((it + TOLERANCE) / source.line_height).max(1.) as usize);
        let max_lines = fitting.into_iter().chain(max_lines).min();
        let max_lines = max_lines.unwrap_or(usize::MAX);
        let mut broken = Vec::new();
        let mut start = 0;
        for line in source.text.split('\n') {
            if broken.len() > max_lines {
                break;
            }
            source.break_line(start..start + line.len(), width, window, &mut broken);
            start += line.len() + 1;
        }
        let truncated = broken.len() > max_lines;
        broken.truncate(max_lines);

        let mut flow = Self {
            rows: Vec::with_capacity(broken.len()),
            size: Size::default(),
        };
        let last = broken.len().saturating_sub(1);
        for (ix, row) in broken.into_iter().enumerate() {
            let segments = if truncated && ix == last {
                source.shape_truncated(row.range.clone(), width, window)
            } else {
                source.shape(source.trim_end(row.range.clone()), window)
            };
            flow.push(source, row, segments);
        }
        if let Some(height) = height {
            let above = ((height - flow.size.height) / 2.).max(px(0.));
            flow.rows.iter_mut().for_each(|row| row.y += above);
        }
        flow
    }

    fn push(&mut self, source: &Source, row: BrokenRow, segments: Vec<Segment>) {
        let above = segments.iter().map(|it| it.baseline).reduce(Pixels::max);
        let below = segments.iter().map(|it| it.line_height - it.baseline);
        let height = match above.zip(below.reduce(Pixels::max)) {
            Some((above, below)) => above + below,
            None => source.run_at(row.range.start).line_height,
        };
        let shaped = width_of(&segments);
        self.rows.push(Row {
            y: self.size.height,
            height,
            baseline: above.unwrap_or_default(),
            width: shaped,
            indent: px(0.),
            segments,
        });
        self.size.height += height;
        self.size.width = self.size.width.max(shaped).max(row.width);
    }

    pub(super) fn align(&mut self, align: TextAlign, width: Pixels) {
        for row in &mut self.rows {
            let spare = (width - row.width).max(px(0.));
            row.indent = match align {
                TextAlign::Left => px(0.),
                TextAlign::Center => spare / 2.,
                TextAlign::Right => spare,
            };
        }
    }

    pub(super) fn size(&self) -> Size<Pixels> {
        // GPUI rounds up to whole pixels, and a sum of many fractions of a pixel
        // is a little too large.
        size(self.size.width.ceil(), self.size.height - px(0.01))
    }

    /// The link under a position relative to the top left of the text.
    pub(super) fn link_at(&self, source: &Source, position: Point<Pixels>) -> Option<usize> {
        let row = self
            .rows
            .iter()
            .find(|row| position.y >= row.y && position.y < row.y + row.height)?;
        let x = position.x - row.indent;
        // The last segment that starts before `x`. A shaped line takes any `x` before its own start.
        let segment = row.segments.iter().rfind(|segment| segment.x <= x)?;
        let offset = segment.start? + segment.line.index_for_x(x - segment.x)?;
        source.run_at(offset).link
    }

    /// Where each link can be clicked, one rectangle as high as the row for each run and row.
    pub(super) fn link_bounds(&self, source: &Source) -> Vec<(usize, Bounds<Pixels>)> {
        self.bounds_of_links(source, |row, _| (row.y, row.height))
    }

    /// The same rectangles, but only as high as the font.
    pub(super) fn letter_bounds(&self, source: &Source) -> Vec<(usize, Bounds<Pixels>)> {
        self.bounds_of_links(source, |row, segment| {
            let ascent = segment.line.ascent.round();
            let height = ascent + segment.line.descent.round();
            (row.y + row.baseline - ascent, height)
        })
    }

    fn bounds_of_links(
        &self,
        source: &Source,
        top_and_height: impl Fn(&Row, &Segment) -> (Pixels, Pixels),
    ) -> Vec<(usize, Bounds<Pixels>)> {
        let mut found = Vec::new();
        for row in &self.rows {
            for segment in &row.segments {
                let Some(start) = segment.start else { continue };
                let covered = start..start + segment.line.len();
                for run in &source.runs {
                    let (Some(link), Some(part)) = (run.link, overlap(&run.range, &covered)) else {
                        continue;
                    };
                    let from = segment.line.x_for_index(part.start - start);
                    let to = segment.line.x_for_index(part.end - start);
                    let (top, height) = top_and_height(row, segment);
                    let origin = point(row.indent + segment.x + from.min(to), top);
                    let extent = size((to - from).abs(), height);
                    found.push((link, Bounds::new(origin, extent)));
                }
            }
        }
        found
    }

    /// Every segment with its top left corner and line height.
    pub(super) fn segments(&self) -> impl Iterator<Item = (Point<Pixels>, &ShapedLine, Pixels)> {
        self.rows.iter().flat_map(|row| {
            row.segments.iter().map(|segment| {
                let y = row.y + row.baseline - segment.baseline;
                let origin = point(row.indent + segment.x, y);
                (origin, &segment.line, segment.line_height)
            })
        })
    }
}

impl Source {
    fn run_at(&self, offset: usize) -> &Run {
        self.runs
            .iter()
            .find(|run| run.range.contains(&offset))
            .unwrap_or(&self.runs[self.runs.len() - 1])
    }

    fn trim_end(&self, range: Range<usize>) -> Range<usize> {
        range.start..range.start + self.text[range.clone()].trim_end().len()
    }

    /// Shapes a range without line breaks, one segment for each change of font size.
    fn shape(&self, range: Range<usize>, window: &Window) -> Vec<Segment> {
        let mut segments = Vec::new();
        let mut x = px(0.);
        let mut runs = self
            .runs
            .iter()
            .filter_map(|run| Some((run, overlap(&run.range, &range)?)))
            .peekable();
        while let Some((first, mut part)) = runs.next() {
            let mut styles = vec![TextRun {
                len: part.len(),
                ..first.style.clone()
            }];
            while let Some((run, next)) = runs.next_if(|(run, _)| run.font_size == first.font_size)
            {
                styles.push(TextRun {
                    len: next.len(),
                    ..run.style.clone()
                });
                part.end = next.end;
            }
            let text = SharedString::from(self.text[part.clone()].to_owned());
            let segment = shape_segment(text, Some(part.start), first, &styles, x, window);
            x += segment.line.width();
            segments.push(segment);
        }
        segments
    }

    /// Shapes the longest start of `range` that leaves room for an ellipsis.
    fn shape_truncated(
        &self,
        range: Range<usize>,
        width: Option<Pixels>,
        window: &Window,
    ) -> Vec<Segment> {
        let mut kept = self.trim_end(range);
        loop {
            let mut segments = self.shape(kept.clone(), window);
            let x = width_of(&segments);
            let run = self.run_at(kept.end.saturating_sub(1).max(kept.start));
            let style = TextRun {
                len: ELLIPSIS.len(),
                ..run.style.clone()
            };
            let ellipsis = shape_segment(ELLIPSIS.into(), None, run, &[style], x, window);
            let fits = width.is_none_or(|width| x + ellipsis.line.width() <= width + TOLERANCE);
            if fits || kept.is_empty() {
                segments.push(ellipsis);
                return segments;
            }
            let last = self.text[kept.clone()].graphemes(true).next_back();
            kept.end -= last.map_or(0, str::len);
            kept = self.trim_end(kept);
        }
    }

    fn width(&self, range: Range<usize>, window: &Window) -> Pixels {
        width_of(&self.shape(range, window))
    }

    fn break_line(
        &self,
        line: Range<usize>,
        width: Option<Pixels>,
        window: &Window,
        rows: &mut Vec<BrokenRow>,
    ) {
        let Some(limit) = width.map(|width| width + TOLERANCE) else {
            let width = self.width(self.trim_end(line.clone()), window);
            rows.push(BrokenRow { range: line, width });
            return;
        };
        let mut row = line.start;
        // The row's width with and without the spaces at its end.
        let (mut full, mut solid) = (px(0.), px(0.));
        let mut chunk = line.start;
        for end in break_points(&self.text[line.clone()])
            .map(|end| line.start + end)
            .chain([line.end])
        {
            let word = self.width(self.trim_end(chunk..end), window);
            if chunk > row && full + word > limit {
                rows.push(BrokenRow {
                    range: row..chunk,
                    width: solid,
                });
                row = chunk;
                full = px(0.);
            }
            if word > limit {
                // A word wider than the row breaks anywhere.
                for (ix, grapheme) in self.text[chunk..end].grapheme_indices(true) {
                    let at = chunk + ix;
                    let next = self.width(at..at + grapheme.len(), window);
                    if at > row && full + next > limit {
                        rows.push(BrokenRow {
                            range: row..at,
                            width: full,
                        });
                        row = at;
                        full = px(0.);
                    }
                    full += next;
                }
                solid = full;
            } else {
                solid = full + word;
                full += self.width(chunk..end, window);
            }
            chunk = end;
        }
        rows.push(BrokenRow {
            range: row..line.end,
            width: solid,
        });
    }
}

fn shape_segment(
    text: SharedString,
    start: Option<usize>,
    run: &Run,
    styles: &[TextRun],
    x: Pixels,
    window: &Window,
) -> Segment {
    let line = window
        .text_system()
        .shape_line(text, run.font_size, styles, None);
    Segment {
        x,
        start,
        line_height: run.line_height,
        baseline: (run.line_height - line.ascent - line.descent) / 2. + line.ascent,
        line,
    }
}

fn width_of(segments: &[Segment]) -> Pixels {
    segments
        .last()
        .map_or(px(0.), |last| last.x + last.line.width())
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> Option<Range<usize>> {
    let shared = a.start.max(b.start)..a.end.min(b.end);
    (!shared.is_empty()).then_some(shared)
}

/// The offsets inside `line` where a new row may start: after spaces and hyphens,
/// and between the characters of scripts written without spaces.
fn break_points(line: &str) -> impl Iterator<Item = usize> {
    let mut previous: Option<char> = None;
    line.split_word_bound_indices()
        .filter_map(move |(ix, word)| {
            let before = previous.replace(word.chars().next_back()?)?;
            let after = word.chars().next()?;
            let breaks = if before.is_whitespace() {
                !after.is_whitespace()
            } else if before == '-' {
                after.is_alphabetic()
            } else {
                (is_unspaced(before) && after.is_alphanumeric())
                    || (before.is_alphanumeric() || is_closing(before)) && is_unspaced(after)
            };
            breaks.then_some(ix)
        })
}

/// Chinese characters and Japanese kana.
fn is_unspaced(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

fn is_closing(c: char) -> bool {
    matches!(
        c,
        '\u{3001}'
            | '\u{3002}'
            | '\u{300d}'
            | '\u{300f}'
            | '\u{ff01}'
            | '\u{ff09}'
            | '\u{ff0c}'
            | '\u{ff1f}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(line: &str) -> Vec<&str> {
        let mut start = 0;
        break_points(line)
            .chain([line.len()])
            .map(|end| &line[std::mem::replace(&mut start, end)..end])
            .collect()
    }

    #[test]
    fn rows_start_at_words_and_never_at_punctuation() {
        assert_eq!(rows("Hi, (you)  there"), ["Hi, ", "(you)  ", "there"]);
        assert_eq!(rows("re-enter 3-4"), ["re-", "enter ", "3-4"]);
        assert_eq!(rows("漢字。です"), ["漢", "字。", "で", "す"]);
        assert_eq!(rows(""), [""]);
    }
}
