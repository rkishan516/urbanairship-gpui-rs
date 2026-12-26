use std::{cell::OnceCell, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, DecorationRun, Font, Hsla, LineLayout, Pixels, Point, ShapedGlyph, ShapedLine,
    ShapedRun, SharedString, Size, TextAlign, TextRun, Window, WrapBoundary, WrappedLine,
    WrappedLineLayout, point, px, size,
};
use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

use super::cells::{Cells, Glyph, base_of, is_left_to_right, is_right_to_left};
use crate::rich_text::{break_points, is_in, joined, spaced, without_hanging_blanks};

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
    cells: OnceCell<Cells>,
}

/// Where the caret is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) offset: usize,
    /// Where a line wraps, the end of a row is the same offset as the start of the next one.
    pub(super) at_row_end: bool,
}

impl From<usize> for Place {
    fn from(offset: usize) -> Self {
        let at_row_end = false;
        Self { offset, at_row_end }
    }
}

/// The fonts that there are. GPUI shapes a line anew once an app has added some.
#[derive(Clone)]
pub(super) struct Fonts(ShapedLine);

impl Fonts {
    pub(super) fn now(font: &Font, font_size: Pixels, window: &Window) -> Self {
        let run = TextRun {
            len: 1,
            font: font.clone(),
            ..TextRun::default()
        };
        let system = window.text_system();
        Self(system.shape_line("x".into(), font_size, &[run], None))
    }
}

impl PartialEq for Fonts {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct TextShape {
    pub(super) text: SharedString,
    pub(super) runs: Vec<TextRun>,
    pub(super) fonts: Fonts,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    /// How far below the top of a row the letters stand.
    pub(super) baseline: Pixels,
    pub(super) letter_spacing: Pixels,
    /// How wide a blank with its letter spacing is, and with it the mark for a selected
    /// end of a row.
    pub(super) blank: Pixels,
    pub(super) align: TextAlign,
    pub(super) is_rtl: bool,
}

/// Marks that DirectWrite takes for a letter of either direction and does not draw.
const LEFT_TO_RIGHT: char = '\u{200e}';
const RIGHT_TO_LEFT: char = '\u{200f}';
/// Everything after it stands in a text from right to left.
const FROM_RIGHT_TO_LEFT: char = '\u{202b}';

fn mark(is_rtl: bool) -> char {
    if is_rtl { RIGHT_TO_LEFT } else { LEFT_TO_RIGHT }
}

impl TextShape {
    /// Breaks a line that does not run from left to right only into rows, each a line of its own.
    /// GPUI breaks a line from left to right on the screen, so such text would end on the first
    /// row and start on the last.
    fn parts(
        &self,
        line: WrappedLine,
        levels: &[Level],
        width: Option<Pixels>,
        held: &mut Vec<Arc<WrappedLineLayout>>,
        window: &Window,
    ) -> Vec<WrappedLine> {
        let joined = joined(&line.text);
        let edges = edges(&line.unwrapped_layout);
        let x = |at| {
            let after = edges.partition_point(|(index, _)| *index < at);
            after.checked_sub(1).map_or(px(0.), |ix| edges[ix].1)
        };
        let mut starts = width.map_or(Vec::new(), |width| row_starts(&line.text, x, width));
        starts.insert(0, 0);
        let ends = starts.iter().skip(1).copied().chain([line.len()]);
        let shape_part = |(start, end): (usize, usize)| {
            let (before, after) = self.marks(&line.text, levels, start..end);
            let row = &line.text[start..end];
            let words = row.trim_end().len();
            let text = [&before, &row[..words], &after, &row[words..]].concat();
            let text = if self.is_rtl { text + "\u{200f}" } else { text };
            let run = TextRun {
                len: text.len(),
                ..self.runs[0].clone()
            };
            let shaped =
                window
                    .text_system()
                    .shape_text(text.into(), self.font_size, &[run], None, None);
            let mut part = shaped.ok()?.pop()?;
            let marks = (before.len(), before.len() + words, after.len());
            let mut layout = without_marks(&part.unwrapped_layout, marks, row.len());
            if self.letter_spacing != px(0.) {
                let is_joined = |at| is_in(&joined, start + at);
                layout = spaced(&layout, row, self.letter_spacing, is_joined);
            }
            let layout = Arc::new(WrappedLineLayout {
                unwrapped_layout: Arc::new(layout),
                wrap_boundaries: Default::default(),
                wrap_width: None,
            });
            held.push(std::mem::replace(&mut *part, layout));
            Some(part)
        };
        let ranges = starts.iter().copied().zip(ends);
        let parts: Option<Vec<_>> = ranges.map(shape_part).collect();
        parts.unwrap_or_else(|| vec![line])
    }

    /// What to put before a row and after its last word, so that it looks as it does inside of its
    /// line. GPUI has the system lay out every text as one from left to right.
    fn marks(&self, line: &str, levels: &[Level], row: Range<usize>) -> (String, String) {
        let mut before = String::new();
        if self.is_rtl {
            before.push(FROM_RIGHT_TO_LEFT);
        }
        let is_letter = |it: &char| is_right_to_left(*it) || is_left_to_right(*it);
        let last = line[..row.start].chars().rev().find(is_letter);
        if let Some(letter) = last {
            before.push(mark(is_right_to_left(letter)));
        }
        let words = line[row.clone()].trim_end().len();
        let last = words.checked_sub(1).map(|ix| levels[row.start + ix]);
        let after = last.map(|level| mark(level.is_rtl()).to_string());
        (before, after.unwrap_or_default())
    }
}

/// The layout of a row that was laid out with marks, whose lengths before and after the words are
/// the first and the last of `marks`. The words end between them.
fn without_marks(
    layout: &LineLayout,
    (before, words_end, after): (usize, usize, usize),
    len: usize,
) -> LineLayout {
    let place = |index: usize| {
        let index = match index {
            _ if index >= words_end + after => index - after,
            _ if index >= words_end => return None,
            _ => index,
        };
        let index = index.checked_sub(before)?;
        (index < len).then_some(index)
    };
    let runs = layout.runs.iter().map(|run| {
        let glyphs = run.glyphs.iter().filter_map(|glyph| {
            Some(ShapedGlyph {
                index: place(glyph.index)?,
                ..glyph.clone()
            })
        });
        ShapedRun {
            font_id: run.font_id,
            glyphs: glyphs.collect(),
        }
    });
    LineLayout {
        font_size: layout.font_size,
        width: layout.width,
        ascent: layout.ascent,
        descent: layout.descent,
        runs: runs.collect(),
        len,
    }
}

/// A line of the text, or a row of one that does not run from left to right only.
struct Line {
    start: usize,
    part: WrappedLine,
    /// The direction of each byte, unless all run from left to right.
    levels: Option<Box<[Level]>>,
}

/// The layouts of the last texts, widths and looks. One frame asks for the same several times, and
/// most frames for the same as the one before.
#[derive(Default)]
pub(super) struct Layouts(Vec<(Wanted, Rc<TextLayout>)>);

/// A text, the width for it and whether it wraps there.
type Wanted = (TextShape, Option<Pixels>, bool);

impl Layouts {
    /// A frame needs the text and its hint, each with a scroll bar and without.
    const MOST: usize = 4;

    pub(super) fn get(&mut self, wanted: Wanted, window: &Window) -> Rc<TextLayout> {
        let known = self.0.iter().position(|(it, _)| *it == wanted);
        let entry = known.map(|ix| self.0.remove(ix)).unwrap_or_else(|| {
            let (shape, width, wraps) = &wanted;
            let layout = Rc::new(TextLayout::new(shape, *width, *wraps, window));
            self.0.truncate(Self::MOST - 1);
            (wanted, layout)
        });
        let layout = entry.1.clone();
        self.0.insert(0, entry);
        layout
    }
}

/// Shaped text split into visual rows. Positions are relative to the top left of the text.
pub(super) struct TextLayout {
    pub(super) text: SharedString,
    lines: Vec<Line>,
    rows: Vec<Row>,
    /// The colours and lines of the whole text.
    decorations: Vec<DecorationRun>,
    /// GPUI shapes a line again if nobody holds what it made of it before.
    _held: Vec<Arc<WrappedLineLayout>>,
    font_size: Pixels,
    line_height: Pixels,
    baseline: Pixels,
    is_wrapped: bool,
    blank: Pixels,
    is_rtl: bool,
}

impl TextLayout {
    /// Lays the text out in `width`, or without an end if there is none.
    fn new(shape: &TextShape, width: Option<Pixels>, wraps: bool, window: &Window) -> Self {
        let wrap_width = width.filter(|_| wraps);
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
        let mut held = Vec::with_capacity(shaped.len());
        let mut start = 0;
        for (paragraph, mut line) in shaped.into_iter().enumerate() {
            let next = start + line.len() + 1;
            held.push(Arc::clone(&line));
            let is_simple = !shape.is_rtl && !line.text.chars().any(is_right_to_left);
            let levels = (!is_simple && !line.text.is_empty()).then(|| {
                let base = Some(base_of(shape.is_rtl));
                BidiInfo::new(&line.text, base).levels
            });
            if is_spaced {
                let wrap_width = wrap_width.filter(|_| levels.is_none());
                space(&mut line, shape.letter_spacing, wrap_width);
            }
            let parts = match &levels {
                Some(levels) => shape.parts(line, levels, wrap_width, &mut held, window),
                None => vec![line],
            };
            let last = parts.len() - 1;
            for (ix, part) in parts.into_iter().enumerate() {
                push_rows(&mut rows, (paragraph, lines.len()), start, &part);
                if let Some(row) = rows.last_mut() {
                    row.wraps = ix < last;
                }
                let end = start + part.len();
                let levels = levels.as_ref().map(|levels| {
                    let first = start - (next - 1 - levels.len());
                    levels[first..first + part.len()].into()
                });
                lines.push(Line {
                    start,
                    part,
                    levels,
                });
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
        let mut layout = Self {
            text: shape.text.clone(),
            lines,
            rows,
            decorations: decorations.collect(),
            _held: held,
            font_size: shape.font_size,
            line_height: shape.line_height,
            baseline: shape.baseline,
            is_wrapped: wrap_width.is_some(),
            blank: shape.blank,
            is_rtl: shape.is_rtl,
        };
        if let Some(width) = width {
            layout.align(shape.align, width);
        }
        layout
    }

    fn align(&mut self, align: TextAlign, width: Pixels) {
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

    fn row_of(&self, place: Place) -> Option<usize> {
        let below = self
            .rows
            .partition_point(|row| row.range.start <= place.offset);
        let ix = below.checked_sub(1)?;
        let is_above = |ix: &usize| self.rows[*ix].wraps;
        let above = ix.checked_sub(1).filter(is_above);
        let is_start = self.rows[ix].range.start == place.offset;
        Some(above.filter(|_| place.at_row_end && is_start).unwrap_or(ix))
    }

    fn cells<'a>(&self, row: &'a Row) -> &'a Cells {
        row.cells.get_or_init(|| {
            let line = &self.lines[row.line];
            let layout = &line.part.unwrapped_layout;
            let mut glyphs = Vec::new();
            for (ix, run) in layout.runs.iter().enumerate() {
                for (at, glyph) in run.glyphs.iter().enumerate() {
                    if (row.glyphs.start..row.glyphs.end).contains(&(ix, at)) {
                        let offset = line.start + glyph.index;
                        let left = glyph.position.x - row.unwrapped_x;
                        glyphs.push(Glyph { offset, left });
                    }
                }
            }
            let start = row.range.start - line.start;
            let levels = line.levels.as_ref().map(|levels| &levels[start..]);
            Cells::new(
                &self.text[row.range.clone()],
                row.range.start,
                (&glyphs, row.width),
                levels,
                (self.is_rtl, row.wraps),
            )
        })
    }

    /// The top left of the caret at `place`.
    pub(super) fn position(&self, place: Place) -> Point<Pixels> {
        self.row_of(place).map_or_else(Point::default, |ix| {
            let row = &self.rows[ix];
            let x = self.cells(row).x_of(place.offset);
            point(row.indent + x, self.line_height * ix as f32)
        })
    }

    fn place_in(&self, row: &Row, offset: usize) -> Place {
        let at_row_end = row.wraps && offset == row.range.end;
        Place { offset, at_row_end }
    }

    /// The place closest to `position`, which may lie outside the text.
    pub(super) fn place_at(&self, position: Point<Pixels>) -> Place {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return 0.into();
        };
        let ix = ((position.y / self.line_height).floor().max(0.) as usize).min(last);
        let row = &self.rows[ix];
        self.place_in(row, self.cells(row).hit(position.x - row.indent))
    }

    /// Where Home and End go from `place`.
    pub(super) fn row_ends(&self, place: Place) -> [Place; 2] {
        self.row_of(place).map_or([place; 2], |ix| {
            let row = &self.rows[ix];
            self.cells(row).ends().map(|end| self.place_in(row, end))
        })
    }

    /// Whether `range` starts and ends in text from right to left, or the paragraph runs so if
    /// only one of them does.
    pub(super) fn runs_from_right_to_left(&self, range: &Range<usize>) -> bool {
        let is_rtl = |offset: usize| {
            let row = &self.rows[self.row_of(offset.into())?];
            self.cells(row).is_rtl_at(offset)
        };
        match (is_rtl(range.start), is_rtl(range.end.saturating_sub(1))) {
            (Some(start), Some(end)) if start == end => start,
            _ => self.is_rtl,
        }
    }

    /// The place one `leap` below `from`, or above, in a field that is
    /// `height` high. It is as close to `x` as possible, or an end of the text
    /// if there is no such row.
    pub(super) fn vertical(
        &self,
        (from, x): (Place, Pixels),
        leap: Leap,
        down: bool,
        height: Pixels,
    ) -> Place {
        let from = self.row_of(from).unwrap_or(0);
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
        row.map_or(end.into(), |row| {
            self.place_at(point(x, self.line_height * (row as f32 + 0.5)))
        })
    }

    /// The rows whose letters can reach into `area`.
    pub(super) fn rows_in(&self, area: Bounds<Pixels>) -> Range<usize> {
        let reach = self.line_height + self.font_size * 2.;
        let row = |y: Pixels| ((y / self.line_height).max(0.) as usize).min(self.rows.len());
        row(area.top() - reach)..row(area.bottom() + reach)
    }

    /// The rectangles of `range` in each of `rows`, from left to right. There are several in a row
    /// if text of the other direction stands between them.
    pub(super) fn bounds_for_range(
        &self,
        range: &Range<usize>,
        rows: Range<usize>,
    ) -> Vec<Bounds<Pixels>> {
        let mut areas = Vec::new();
        for ix in rows {
            let row = &self.rows[ix];
            let is_past = if row.wraps {
                range.start >= row.range.end
            } else {
                range.start > row.range.end
            };
            if row.range.start >= range.end || is_past {
                continue;
            }
            let cells = self.cells(row);
            let mut spans = cells.spans(range);
            let has_mark = range.end > row.range.end && !(row.wraps && cells.ends_inside_words());
            if has_mark {
                let (first, last) = (px(0.), row.width);
                if self.is_rtl {
                    match spans.first_mut().filter(|span| span.start <= first) {
                        Some(span) => span.start = first - self.blank,
                        None => spans.insert(0, first - self.blank..first),
                    }
                } else {
                    match spans.last_mut().filter(|span| span.end >= last) {
                        Some(span) => span.end = last + self.blank,
                        None => spans.push(last..last + self.blank),
                    }
                }
            }
            let y = self.line_height * ix as f32;
            areas.extend(spans.into_iter().map(|span| {
                let at = point(row.indent + span.start, y);
                Bounds::new(at, size(span.end - span.start, self.line_height))
            }));
        }
        areas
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
        // Letters and their marks stand out of their place in the line.
        let reach = self.font_size * 2.;
        let shown = area.left() - reach..area.right() + reach;
        let to_row = row.indent - row.unwrapped_x;
        let Line { start, part, .. } = &self.lines[row.line];
        let line = &part.unwrapped_layout;
        let (first, last) = (row.glyphs.start, row.glyphs.end);
        let runs = line.runs.iter().enumerate();
        let runs = runs.take(last.0 + 1).skip(first.0).map(|(ix, run)| {
            let from = if ix == first.0 { first.1 } else { 0 };
            let to = if ix == last.0 {
                last.1
            } else {
                run.glyphs.len()
            };
            let mut after = line.runs[ix + 1..].iter().flat_map(|run| &run.glyphs);
            let end = after.next().map_or(line.width, |glyph| glyph.position.x);
            let shows = |(at, glyph): &(usize, &ShapedGlyph)| {
                let next = run.glyphs.get(at + 1);
                let end = next.map_or(end, |glyph| glyph.position.x);
                glyph.position.x + to_row < shown.end && end + to_row > shown.start
            };
            let glyphs = run.glyphs.iter().enumerate().take(to).skip(from);
            let glyphs = glyphs.filter(shows).map(|(_, glyph)| glyph);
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
    let joined = joined(&line.text);
    let is_joined = |at| is_in(&joined, at);
    let layout = spaced(&line.unwrapped_layout, &line.text, spacing, is_joined);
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
        let solid = word + without_hanging_blanks(&text[word..end]).len();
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
            cells: OnceCell::new(),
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
        cells: OnceCell::new(),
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
