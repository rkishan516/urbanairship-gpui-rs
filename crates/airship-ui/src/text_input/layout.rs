use std::{ops::Range, sync::Arc};

use gpui::{
    App, Bounds, DecorationRun, Hsla, LineLayout, Pixels, Point, ShapedGlyph, ShapedRun,
    SharedString, Size, TextAlign, TextRun, Window, WrapBoundary, WrappedLine, WrappedLineLayout,
    point, px, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::rich_text::{break_points, spaced};

/// How much of what a field shows a page key moves past.
const PAGE: f32 = 0.875;

/// How far the caret goes up or down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Leap {
    Row,
    /// Onto another hard line.
    Paragraph,
    /// By as many rows as fit into most of the field.
    Page,
}

/// The mark drawn for a selected line break.
const NEWLINE_WIDTH: Pixels = px(6.);

struct Row {
    line: usize,
    /// Which hard line of the text it belongs to.
    paragraph: usize,
    range: Range<usize>,
    /// The glyphs of the row, each as the place of its run in the line and its own in the run.
    glyphs: Range<(usize, usize)>,
    /// Where the row starts in its line before wrapping.
    unwrapped_x: Pixels,
    width: Pixels,
    indent: Pixels,
    /// The line continues on the next row.
    wraps: bool,
}

pub(super) struct TextShape {
    pub(super) text: SharedString,
    pub(super) runs: Vec<TextRun>,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    /// How far below the top of a row the letters stand.
    pub(super) baseline: Pixels,
    pub(super) letter_spacing: Pixels,
}

impl TextShape {
    /// Breaks a line in which some text runs from right to left into rows, each a line of its own.
    /// GPUI breaks a line from left to right on the screen, so such text would end on the first
    /// row and start on the last.
    fn parts(&self, line: WrappedLine, width: Pixels, window: &Window) -> Vec<WrappedLine> {
        let edges = edges(&line.unwrapped_layout);
        let x = |at| {
            let after = edges.partition_point(|(index, _)| *index < at);
            after.checked_sub(1).map_or(px(0.), |ix| edges[ix].1)
        };
        let mut starts = row_starts(&line.text, x, width);
        starts.insert(0, 0);
        let ends = starts.iter().skip(1).copied().chain([line.len()]);
        let shape_part = |(start, end): (usize, usize)| {
            let run = TextRun {
                len: end - start,
                ..self.runs[0].clone()
            };
            let text = SharedString::from(line.text[start..end].to_owned());
            let shaped = window
                .text_system()
                .shape_text(text, self.font_size, &[run], None, None);
            let mut part = shaped.ok()?.pop()?;
            if self.letter_spacing != px(0.) {
                space(&mut part, self.letter_spacing, None);
            }
            Some(part)
        };
        let ranges = starts.iter().copied().zip(ends);
        let parts: Option<Vec<_>> = ranges.map(shape_part).collect();
        parts.unwrap_or_else(|| vec![line])
    }
}

/// Shaped text split into visual rows. Positions are relative to the top left of the text.
pub(super) struct TextLayout {
    pub(super) text: SharedString,
    lines: Vec<(usize, WrappedLine)>,
    rows: Vec<Row>,
    /// The colours and lines of the whole text.
    decorations: Vec<DecorationRun>,
    font_size: Pixels,
    line_height: Pixels,
    baseline: Pixels,
    is_wrapped: bool,
}

impl TextLayout {
    pub(super) fn new(shape: &TextShape, wrap_width: Option<Pixels>, window: &Window) -> Self {
        let is_spaced = shape.letter_spacing != px(0.);
        let shaped = window
            .text_system()
            .shape_text(
                shape.text.clone(),
                shape.font_size,
                &shape.runs,
                wrap_width.filter(|_| !is_spaced),
                None,
            )
            .unwrap_or_default();
        let mut lines = Vec::with_capacity(shaped.len());
        let mut rows = Vec::with_capacity(shaped.len());
        let mut start = 0;
        for (paragraph, mut line) in shaped.into_iter().enumerate() {
            let next = start + line.len() + 1;
            let split_at = wrap_width.filter(|_| runs_backward(&line.unwrapped_layout));
            if is_spaced {
                let wrap_width = wrap_width.filter(|_| split_at.is_none());
                space(&mut line, shape.letter_spacing, wrap_width);
            }
            let parts = match split_at {
                Some(width) => shape.parts(line, width, window),
                None => vec![line],
            };
            let last = parts.len() - 1;
            for (ix, part) in parts.into_iter().enumerate() {
                push_rows(&mut rows, (paragraph, lines.len()), start, &part);
                if let Some(row) = rows.last_mut() {
                    row.wraps = ix < last;
                }
                let end = start + part.len();
                lines.push((start, part));
                start = end;
            }
            start = next;
        }
        let decorations = shape.runs.iter().map(|run| DecorationRun {
            len: run.len as u32,
            color: run.color,
            background_color: None,
            underline: run.underline,
            strikethrough: run.strikethrough,
        });
        Self {
            text: shape.text.clone(),
            lines,
            rows,
            decorations: decorations.collect(),
            font_size: shape.font_size,
            line_height: shape.line_height,
            baseline: shape.baseline,
            is_wrapped: wrap_width.is_some(),
        }
    }

    pub(super) fn align(&mut self, align: TextAlign, width: Pixels) {
        for row in &mut self.rows {
            let spare = width - row.width;
            let spare = if self.is_wrapped {
                spare
            } else {
                spare.max(px(0.))
            };
            row.indent = match align {
                TextAlign::Left => px(0.),
                TextAlign::Center => spare / 2.,
                TextAlign::Right => spare,
            };
        }
    }

    pub(super) fn size(&self) -> Size<Pixels> {
        let width = self.rows.iter().fold(px(0.), |w, row| w.max(row.width));
        size(width, self.line_height * self.rows.len().max(1) as f32)
    }

    fn row_of(&self, offset: usize) -> Option<usize> {
        self.rows.iter().rposition(|row| row.range.start <= offset)
    }

    fn x_in_row(&self, row: &Row, offset: usize) -> Pixels {
        let (start, line) = &self.lines[row.line];
        let offset = offset.min(row.range.end) - start;
        row.indent + line.unwrapped_layout.x_for_index(offset) - row.unwrapped_x
    }

    /// The top left of the caret at `offset`.
    pub(super) fn position(&self, offset: usize) -> Point<Pixels> {
        self.row_of(offset).map_or_else(Point::default, |ix| {
            point(
                self.x_in_row(&self.rows[ix], offset),
                self.line_height * ix as f32,
            )
        })
    }

    /// The offset closest to `position`, which may lie outside the text.
    pub(super) fn offset_at(&self, position: Point<Pixels>) -> usize {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return 0;
        };
        let ix = ((position.y / self.line_height).floor().max(0.) as usize).min(last);
        let row = &self.rows[ix];
        let (start, line) = &self.lines[row.line];
        let x = position.x - row.indent + row.unwrapped_x;
        let offset = start + closest_index(&line.unwrapped_layout, x);
        offset.clamp(row.range.start, self.row_end(row))
    }

    /// The last caret position on the row. After a wrap, the end of the row is the next row.
    fn row_end(&self, row: &Row) -> usize {
        if !row.wraps {
            return row.range.end;
        }
        self.text[row.range.clone()]
            .grapheme_indices(true)
            .next_back()
            .map_or(row.range.end, |(ix, _)| row.range.start + ix)
    }

    /// The caret positions at both ends of the row that holds `offset`.
    pub(super) fn row_at(&self, offset: usize) -> Range<usize> {
        self.row_of(offset).map_or(offset..offset, |ix| {
            let row = &self.rows[ix];
            row.range.start..self.row_end(row)
        })
    }

    /// The offset one `leap` below `offset`, or above, in a field that is
    /// `height` high. It is as close to `x` as possible, or an end of the text
    /// if there is no such row.
    pub(super) fn vertical(
        &self,
        (offset, x): (usize, Pixels),
        leap: Leap,
        down: bool,
        height: Pixels,
    ) -> usize {
        let from = self.row_of(offset).unwrap_or(0);
        let page = ((height * PAGE / self.line_height) as usize).max(1);
        let is_wanted = |ix: &usize| match leap {
            Leap::Row => true,
            Leap::Paragraph => self.rows[*ix].paragraph != self.rows[from].paragraph,
            Leap::Page => ix.abs_diff(from) == page,
        };
        let (row, end) = if down {
            let mut below = from + 1..self.rows.len();
            (below.find(is_wanted), self.text.len())
        } else {
            ((0..from).rev().find(is_wanted), 0)
        };
        row.map_or(end, |row| {
            self.offset_at(point(x, self.line_height * (row as f32 + 0.5)))
        })
    }

    /// The rows whose letters can reach into `area`.
    pub(super) fn rows_in(&self, area: Bounds<Pixels>) -> Range<usize> {
        let reach = self.line_height + self.font_size * 2.;
        let row = |y: Pixels| ((y / self.line_height).max(0.) as usize).min(self.rows.len());
        row(area.top() - reach)..row(area.bottom() + reach)
    }

    /// One rectangle for each of `rows` that `range` touches.
    pub(super) fn bounds_for_range(
        &self,
        range: &Range<usize>,
        rows: Range<usize>,
    ) -> Vec<Bounds<Pixels>> {
        rows.map(|ix| (ix, &self.rows[ix]))
            .filter(|(_, row)| row.range.start < range.end && range.start <= row.range.end)
            .filter(|(_, row)| !row.wraps || range.start < row.range.end)
            .map(|(ix, row)| {
                let left = self.x_in_row(row, range.start.max(row.range.start));
                let mut right = self.x_in_row(row, range.end);
                if !row.wraps && range.end > row.range.end {
                    right += NEWLINE_WIDTH;
                }
                Bounds::new(
                    point(left, self.line_height * ix as f32),
                    size(right - left, self.line_height),
                )
            })
            .collect()
    }

    pub(super) fn all_rows(&self) -> Range<usize> {
        0..self.rows.len()
    }

    /// Paints the letters that show, all in `color` if there is one. GPUI walks a whole text for
    /// every call, however little of it shows, so it only gets those.
    pub(super) fn paint(
        &self,
        origin: Point<Pixels>,
        color: Option<Hsla>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut decorations = self.decorations.clone();
        if let Some(color) = color {
            for run in &mut decorations {
                run.color = color;
                if let Some(underline) = &mut run.underline {
                    underline.color = Some(color);
                }
            }
        }
        let area = window.content_mask().bounds - origin;
        for ix in self.rows_in(area) {
            let row = &self.rows[ix];
            let line = self.line_of(row, area);
            let y = self.line_height * ix as f32 + self.below_gpui(&line, window);
            let at = origin + point(row.indent, y);
            let align = TextAlign::Left;
            // Only fails for a glyph that cannot be rasterised, which leaves a gap.
            line.paint(at, self.line_height, align, None, &decorations, window, cx)
                .ok();
        }
    }

    /// What shows of the row in `area`, as a line of its own. Its glyphs have their places in the
    /// whole text.
    fn line_of(&self, row: &Row, area: Bounds<Pixels>) -> LineLayout {
        let reach = self.font_size * 4.;
        let shown = area.left() - reach..area.right() + reach;
        let to_row = row.indent - row.unwrapped_x;
        let (start, line) = &self.lines[row.line];
        let line = &line.unwrapped_layout;
        let (first, last) = (row.glyphs.start, row.glyphs.end);
        let runs = line.runs.iter().enumerate();
        let runs = runs.take(last.0 + 1).skip(first.0).map(|(ix, run)| {
            let from = if ix == first.0 { first.1 } else { 0 };
            let to = if ix == last.0 {
                last.1
            } else {
                run.glyphs.len()
            };
            let glyphs = run.glyphs[from..to].iter();
            let glyphs = glyphs.filter(|glyph| shown.contains(&(glyph.position.x + to_row)));
            let glyphs = glyphs.map(|glyph| ShapedGlyph {
                position: glyph.position - point(row.unwrapped_x, px(0.)),
                index: start + glyph.index,
                ..glyph.clone()
            });
            ShapedRun {
                font_id: run.font_id,
                glyphs: glyphs.collect(),
            }
        });
        let runs: Vec<_> = runs.collect();
        let first = runs.iter().find_map(|run| run.glyphs.first());
        LineLayout {
            font_size: line.font_size,
            // GPUI counts it from the first glyph.
            width: row.width - first.map_or(px(0.), |glyph| glyph.position.x),
            ascent: line.ascent,
            descent: line.descent,
            runs,
            len: self.text.len(),
        }
    }

    /// How much lower a line belongs than GPUI paints it. GPUI centres the letters of all fonts
    /// in the line and rounds nothing.
    fn below_gpui(&self, line: &LineLayout, window: &Window) -> Pixels {
        let LineLayout {
            ascent, descent, ..
        } = *line;
        let baseline = (self.line_height - ascent - descent) / 2. + ascent;
        // GPUI rounds a glyph at half a pixel up on the screen, and a browser down.
        let nudge = px(1. / 128. / window.scale_factor());
        self.baseline - baseline + nudge
    }
}

/// GPUI takes all of the last letter for the end of the line.
fn closest_index(line: &LineLayout, x: Pixels) -> usize {
    let last = line.runs.iter().rev().find_map(|run| run.glyphs.last());
    match last {
        Some(last) if x >= last.position.x => {
            let middle = (last.position.x + line.width) / 2.;
            if x < middle { last.index } else { line.len }
        }
        _ => line.closest_index_for_x(x),
    }
}

/// Whether some glyphs stand left of glyphs of earlier text.
fn runs_backward(line: &LineLayout) -> bool {
    let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    !glyphs.is_sorted_by_key(|glyph| glyph.index)
}

/// The glyphs of a line in the order of the text, each with the width of the text up to its end.
fn edges(line: &LineLayout) -> Vec<(usize, Pixels)> {
    let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    let ends = glyphs.clone().map(|glyph| glyph.position.x).skip(1);
    let widths = glyphs
        .zip(ends.chain([line.width]))
        .map(|(glyph, end)| (glyph.index, end - glyph.position.x));
    let mut edges: Vec<_> = widths.collect();
    edges.sort_by_key(|(index, _)| *index);
    let mut sum = px(0.);
    for (_, width) in &mut edges {
        sum += *width;
        *width = sum;
    }
    edges
}

/// Moves the letters of a line apart, and wraps it only then.
fn space(line: &mut WrappedLine, spacing: Pixels, wrap_width: Option<Pixels>) {
    let layout = spaced(&line.unwrapped_layout, &line.text, spacing);
    let starts = wrap_width.map(|width| {
        let x = |at| layout.x_for_index(at);
        row_starts(&line.text, x, width)
    });
    let starts = starts.into_iter().flatten();
    let boundaries = starts.filter_map(|at| glyph_at(&layout, at));
    let boundaries = boundaries.collect();
    **line = Arc::new(WrappedLineLayout {
        unwrapped_layout: Arc::new(layout),
        wrap_boundaries: boundaries,
        wrap_width,
    });
}

/// The first glyph of the text from `at` on.
fn glyph_at(layout: &LineLayout, at: usize) -> Option<WrapBoundary> {
    let mut runs = layout.runs.iter().enumerate();
    runs.find_map(|(run_ix, run)| {
        let glyph_ix = run.glyphs.iter().position(|glyph| glyph.index >= at)?;
        Some(WrapBoundary { run_ix, glyph_ix })
    })
}

/// Where a line that is wrapped to `width` starts its second and later rows. `x` says how far
/// from the start of the line an offset is.
fn row_starts(text: &str, x: impl Fn(usize) -> Pixels, width: Pixels) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut row = 0;
    let mut word = 0;
    for end in break_points(text).into_iter().chain([text.len()]) {
        // The spaces after the last word may stand out.
        let solid = word + text[word..end].trim_end().len();
        if word > row && x(solid) - x(row) > width {
            starts.push(word);
            row = word;
        }
        // A word wider than the row breaks anywhere.
        let is_too_wide = x(solid) - x(row) > width;
        let word_in_parts = is_too_wide.then(|| text[word..solid].grapheme_indices(true));
        for (ix, character) in word_in_parts.into_iter().flatten() {
            let at = word + ix;
            if at > row && x(at + character.len()) - x(row) > width {
                starts.push(at);
                row = at;
            }
        }
        word = end;
    }
    starts
}

fn push_rows(
    rows: &mut Vec<Row>,
    (paragraph, line_ix): (usize, usize),
    line_start: usize,
    line: &WrappedLine,
) {
    let mut start = line_start;
    let mut x = px(0.);
    let mut first = (0, 0);
    for boundary in line.wrap_boundaries() {
        let glyph = &line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix];
        let end = line_start + glyph.index;
        let next = (boundary.run_ix, boundary.glyph_ix);
        rows.push(Row {
            line: line_ix,
            paragraph,
            range: start..end,
            glyphs: first..next,
            unwrapped_x: x,
            width: glyph.position.x - x,
            indent: px(0.),
            wraps: true,
        });
        start = end;
        x = glyph.position.x;
        first = next;
    }
    rows.push(Row {
        line: line_ix,
        paragraph,
        range: start..line_start + line.len(),
        glyphs: first..(line.unwrapped_layout.runs.len(), 0),
        unwrapped_x: x,
        width: line.unwrapped_layout.width - x,
        indent: px(0.),
        wraps: false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character is 10 px wide.
    #[test]
    fn rows_start_at_words_that_do_not_fit_and_inside_words_wider_than_a_row() {
        for (text, width, wanted) in [
            ("", 50., &[][..]),
            ("Words", 50., &[]),
            ("Two words", 50., &["Two ", "words"]),
            ("Words are", 50., &["Words ", "are"]),
            ("One to three", 65., &["One to ", "three"]),
            ("Unbreakable", 50., &["Unbre", "akabl", "e"]),
            ("An unbreakable", 50., &["An ", "unbre", "akabl", "e"]),
            ("Any", 5., &["A", "n", "y"]),
        ] {
            let mut starts = row_starts(text, |at| px(at as f32 * 10.), px(width));
            let mut rows = Vec::new();
            if !starts.is_empty() {
                starts.push(text.len());
                let mut start = 0;
                for end in starts {
                    rows.push(&text[start..end]);
                    start = end;
                }
            }
            assert_eq!(rows, wanted, "{text}");
        }
    }
}
