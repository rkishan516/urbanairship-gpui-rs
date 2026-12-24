use std::ops::Range;

use gpui::{
    App, Bounds, Pixels, Point, SharedString, Size, TextAlign, TextRun, Window, WrappedLine, point,
    px, size,
};
use unicode_segmentation::UnicodeSegmentation;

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
}

/// Shaped text split into visual rows. Positions are relative to the top left of the text.
pub(super) struct TextLayout {
    pub(super) text: SharedString,
    lines: Vec<(usize, WrappedLine)>,
    rows: Vec<Row>,
    line_height: Pixels,
    align: TextAlign,
    align_width: Option<Pixels>,
}

impl TextLayout {
    pub(super) fn new(shape: &TextShape, wrap_width: Option<Pixels>, window: &Window) -> Self {
        let shaped = window
            .text_system()
            .shape_text(
                shape.text.clone(),
                shape.font_size,
                &shape.runs,
                wrap_width,
                None,
            )
            .unwrap_or_default();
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

    /// The offset one row above or below `offset`, as close to `x` as possible.
    pub(super) fn vertical(&self, offset: usize, x: Pixels, down: bool) -> usize {
        let row = self.row_of(offset).unwrap_or(0);
        if down && row + 1 >= self.rows.len() {
            self.text.len()
        } else if !down && row == 0 {
            0
        } else {
            let row = if down { row + 1 } else { row - 1 };
            self.offset_at(point(x, self.line_height * (row as f32 + 0.5)))
        }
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
