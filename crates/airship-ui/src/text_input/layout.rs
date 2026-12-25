use std::{ops::Range, sync::Arc};

use gpui::{
    App, Bounds, Hsla, LineLayout, Pixels, Point, SharedString, Size, TextAlign, TextRun,
    UnderlineStyle, Window, WrapBoundary, WrappedLine, WrappedLineLayout, point, px, size,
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
    range: Range<usize>,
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
    /// The same text in another colour.
    pub(super) fn in_color(&self, color: Hsla) -> Self {
        let runs = self.runs.iter().map(|run| TextRun {
            color,
            underline: run.underline.map(|line| UnderlineStyle {
                color: Some(color),
                ..line
            }),
            ..run.clone()
        });
        Self {
            text: self.text.clone(),
            runs: runs.collect(),
            ..*self
        }
    }
}

/// Shaped text split into visual rows. Positions are relative to the top left of the text.
pub(super) struct TextLayout {
    pub(super) text: SharedString,
    lines: Vec<(usize, WrappedLine)>,
    rows: Vec<Row>,
    line_height: Pixels,
    baseline: Pixels,
    align: TextAlign,
    align_width: Option<Pixels>,
}

impl TextLayout {
    pub(super) fn new(shape: &TextShape, wrap_width: Option<Pixels>, window: &Window) -> Self {
        let is_spaced = shape.letter_spacing != px(0.);
        let mut shaped = window
            .text_system()
            .shape_text(
                shape.text.clone(),
                shape.font_size,
                &shape.runs,
                wrap_width.filter(|_| !is_spaced),
                None,
            )
            .unwrap_or_default();
        if is_spaced {
            for line in &mut shaped {
                space(line, shape.letter_spacing, wrap_width);
            }
        }
        let mut lines = Vec::with_capacity(shaped.len());
        let mut rows = Vec::with_capacity(shaped.len());
        let mut start = 0;
        for line in shaped {
            push_rows(&mut rows, lines.len(), start, &line);
            let next = start + line.len() + 1;
            lines.push((start, line));
            start = next;
        }
        Self {
            text: shape.text.clone(),
            lines,
            rows,
            line_height: shape.line_height,
            baseline: shape.baseline,
            align: TextAlign::Left,
            align_width: wrap_width,
        }
    }

    pub(super) fn align(&mut self, align: TextAlign, width: Pixels) {
        let wrapped = self.align_width.is_some();
        self.align = align;
        for row in &mut self.rows {
            let spare = width - row.width;
            let spare = if wrapped { spare } else { spare.max(px(0.)) };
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
        let offset = start + line.unwrapped_layout.closest_index_for_x(x);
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
            Leap::Paragraph => self.rows[*ix].line != self.rows[from].line,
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

    /// One rectangle for each row that `range` touches.
    pub(super) fn bounds_for_range(&self, range: &Range<usize>) -> Vec<Bounds<Pixels>> {
        self.rows
            .iter()
            .enumerate()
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

    pub(super) fn paint(
        &self,
        origin: Point<Pixels>,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut origin = origin;
        let mut row = 0;
        for (_, line) in &self.lines {
            // A line that is not wrapped can be wider than the viewport, where GPUI
            // would align it to a negative offset. The row indent never is.
            let (at, align) = if self.align_width.is_some() {
                (origin, self.align)
            } else {
                let indent = self.rows.get(row).map_or(px(0.), |row| row.indent);
                (origin + point(indent, px(0.)), TextAlign::Left)
            };
            let at = at + point(px(0.), self.below_gpui(line, window));
            let bounds = Bounds::new(at, size(width, self.line_height));
            // Only fails for a glyph that cannot be rasterised, which leaves a gap.
            line.paint(at, self.line_height, align, Some(bounds), window, cx)
                .ok();
            let count = line.wrap_boundaries().len() + 1;
            origin.y += self.line_height * count as f32;
            row += count;
        }
    }
}

impl TextLayout {
    /// How much lower a line belongs than GPUI paints it. GPUI centres the letters of all fonts
    /// in the line and rounds nothing.
    fn below_gpui(&self, line: &WrappedLine, window: &Window) -> Pixels {
        let LineLayout {
            ascent, descent, ..
        } = *line.unwrapped_layout;
        let baseline = (self.line_height - ascent - descent) / 2. + ascent;
        // GPUI rounds a glyph at half a pixel up on the screen, and a browser down.
        let nudge = px(1. / 128. / window.scale_factor());
        self.baseline - baseline + nudge
    }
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

fn push_rows(rows: &mut Vec<Row>, line_ix: usize, line_start: usize, line: &WrappedLine) {
    let mut start = line_start;
    let mut x = px(0.);
    for boundary in line.wrap_boundaries() {
        let glyph = &line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix];
        let end = line_start + glyph.index;
        rows.push(Row {
            line: line_ix,
            range: start..end,
            unwrapped_x: x,
            width: glyph.position.x - x,
            indent: px(0.),
            wraps: true,
        });
        start = end;
        x = glyph.position.x;
    }
    rows.push(Row {
        line: line_ix,
        range: start..line_start + line.len(),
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
