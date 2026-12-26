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
    /// How much of its blanks at the left end is left out when it is centred.
    left_out: Pixels,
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
    /// How far the stops of tabs are from each other.
    fn tab(&self) -> Pixels {
        self.blank * 8.
    }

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
        let x = |at| x_in(&edges, at);
        let mut starts = width.map_or(Vec::new(), |width| {
            row_starts(&line.text, x, width, self.tab())
        });
        starts.insert(0, 0);
        let ends = starts.iter().skip(1).copied().chain([line.len()]);
        let shape_part = |(start, end): (usize, usize)| {
            let row = &line.text[start..end];
            let Marked { text, parts } = self.marked(&line.text, levels, start..end);
            let run = TextRun {
                len: text.len(),
                ..self.runs[0].clone()
            };
            let shaped =
                window
                    .text_system()
                    .shape_text(text.into(), self.font_size, &[run], None, None);
            let mut part = shaped.ok()?.pop()?;
            let mut layout = without_marks(&part.unwrapped_layout, &parts, row.len());
            if self.letter_spacing != px(0.) {
                let is_joined = |at| is_in(&joined, start + at);
                layout = spaced(&layout, row, self.letter_spacing, is_joined);
            }
            if row.contains('\t') {
                layout = with_tabs(&layout, row, &[], self.tab(), self.is_rtl);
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

    /// A row with marks around its words, so that it looks as it does inside of its line. GPUI has
    /// the system lay out every text as one from left to right.
    fn marked(&self, line: &str, levels: &[Level], row: Range<usize>) -> Marked {
        let is_letter = |it: &char| is_right_to_left(*it) || is_left_to_right(*it);
        let last_letter = |text: &str| text.chars().rev().find(is_letter);
        let mut marked = Marked::default();
        if self.is_rtl {
            marked.text.push(FROM_RIGHT_TO_LEFT);
        }
        let mut letter = last_letter(&line[..row.start]);
        let mut at = row.start;
        for part in line[row].split_inclusive('\t') {
            let words = part.trim_end();
            if let Some(letter) = letter {
                marked.text.push(mark(is_right_to_left(letter)));
            }
            marked.keep(words);
            if let Some(last) = words.len().checked_sub(1) {
                marked.text.push(mark(levels[at + last].is_rtl()));
            }
            // The system puts a tab where it stands in a text from left to right, but not a blank.
            let blanks = &part[words.len()..];
            if blanks.ends_with('\t') {
                marked.text.push(mark(self.is_rtl));
                marked.keep(&blanks.replace('\t', " "));
                marked.text.push(mark(self.is_rtl));
            } else {
                marked.keep(blanks);
            }
            letter = last_letter(words).or(letter);
            at += part.len();
        }
        if self.is_rtl {
            marked.text.push(RIGHT_TO_LEFT);
        }
        marked
    }
}

/// A row with marks between its parts.
#[derive(Default)]
struct Marked {
    text: String,
    /// Where each part of the row starts in `text`, and its place in the row.
    parts: Vec<(usize, Range<usize>)>,
}

impl Marked {
    fn keep(&mut self, part: &str) {
        let start = self.parts.last().map_or(0, |(_, part)| part.end);
        self.parts
            .push((self.text.len(), start..start + part.len()));
        self.text.push_str(part);
    }
}

/// The layout of a row that was laid out as a [`Marked`] of these parts.
fn without_marks(layout: &LineLayout, parts: &[(usize, Range<usize>)], len: usize) -> LineLayout {
    let place = |index: usize| {
        let after = parts.partition_point(|(start, _)| *start <= index);
        let (start, part) = &parts[after.checked_sub(1)?];
        let at = part.start + (index - start);
        (at < part.end).then_some(at)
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
        let shaped = window
            .text_system()
            .shape_text(shape.text.clone(), shape.font_size, &shape.runs, None, None)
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
                let info = BidiInfo::new(&line.text, base);
                // A tab and the blanks in front of it are in the direction of the paragraph.
                info.reordered_levels(&info.paragraphs[0], 0..line.text.len())
            });
            let is_too_wide = wrap_width.is_some_and(|it| line.unwrapped_layout.width > it);
            if is_too_wide || shape.letter_spacing != px(0.) || line.text.contains('\t') {
                let wrap_width = wrap_width.filter(|_| levels.is_none());
                space(&mut line, shape, wrap_width);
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
        for ix in 0..self.rows.len() {
            let row = &self.rows[ix];
            // Blanks where a line wraps do not count, and at its end only as far as there is room.
            let hanging = if self.is_wrapped && (self.is_rtl || align != TextAlign::Left) {
                let blanks = self.blanks_at_end(row);
                if row.wraps {
                    blanks
                } else {
                    blanks.min((row.width - width).max(px(0.)))
                }
            } else {
                px(0.)
            };
            let spare = width - (row.width - hanging);
            let spare = if self.is_wrapped {
                spare
            } else {
                spare.max(px(0.))
            };
            let indent = match align {
                TextAlign::Left => px(0.),
                TextAlign::Center => spare / 2.,
                TextAlign::Right => spare,
            };
            let before = if self.is_rtl { hanging } else { px(0.) };
            let row = &mut self.rows[ix];
            row.indent = indent - before;
            if align != TextAlign::Right {
                row.left_out = before;
            }
        }
    }

    /// How wide the blanks at the end of a row are.
    fn blanks_at_end(&self, row: &Row) -> Pixels {
        let line = &self.lines[row.line];
        let words = without_hanging_blanks(&self.text[row.range.clone()]).len();
        if words == row.range.len() {
            return px(0.);
        }
        let words_end = row.range.start - line.start + words;
        let is_blank = |it: &&ShapedGlyph| it.index >= words_end;
        let left = |it: &ShapedGlyph| it.position.x - row.unwrapped_x;
        if self.is_rtl {
            let first = glyphs_of(line, row).find(|it| !is_blank(it));
            first.map_or(row.width, left)
        } else {
            let first = glyphs_of(line, row).find(is_blank);
            row.width - first.map_or(row.width, left)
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
            let glyphs = glyphs_of(line, row).map(|glyph| Glyph {
                offset: line.start + glyph.index,
                left: glyph.position.x - row.unwrapped_x,
            });
            let glyphs: Vec<_> = glyphs.collect();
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
            point(
                row.indent + x.max(row.left_out),
                self.line_height * ix as f32,
            )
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

    /// Whether the carets at both ends of `range` belong to text from right to left, or the
    /// paragraph runs so if only one of them does.
    pub(super) fn runs_from_right_to_left(&self, range: &Range<usize>) -> bool {
        let is_rtl = |offset: usize| {
            let row = &self.rows[self.row_of(offset.into())?];
            self.cells(row).is_rtl_at(offset)
        };
        match (is_rtl(range.start), is_rtl(range.end)) {
            (Some(start), Some(end)) if start == end => start,
            _ => self.is_rtl,
        }
    }

    /// The places from which and to which a drag selects.
    pub(super) fn dragged(&self, from: usize, to: Place) -> (usize, usize) {
        let row = self.row_of(from.into());
        let row = row.filter(|_| row == self.row_of(to.offset.into()));
        row.map_or((from, to.offset), |ix| {
            self.cells(&self.rows[ix]).dragged(from, to.offset)
        })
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
        // A browser has its caret on whole pixels.
        let x = x.floor();
        let page = ((height * PAGE / self.line_height) as usize).max(1);
        let is_wanted = |ix: &usize| match leap {
            Leap::Row => true,
            Leap::Paragraph => self.rows[*ix].paragraph != self.rows[from].paragraph,
            // A browser goes to the end of the text if that takes no more than a page.
            Leap::Page => ix.abs_diff(from) == page && (1..self.rows.len() - 1).contains(ix),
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

fn glyphs_of<'a>(line: &'a Line, row: &'a Row) -> impl Iterator<Item = &'a ShapedGlyph> {
    let (first, last) = (row.glyphs.start, row.glyphs.end);
    let runs = line.part.unwrapped_layout.runs.iter().enumerate();
    let runs = runs.take(last.0 + 1).skip(first.0);
    runs.flat_map(move |(ix, run)| {
        let from = if ix == first.0 { first.1 } else { 0 };
        let to = if ix == last.0 {
            last.1
        } else {
            run.glyphs.len()
        };
        &run.glyphs[from..to]
    })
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

/// How far from the start of a line with these [`edges`] an offset is.
fn x_in(edges: &[(usize, Pixels)], at: usize) -> Pixels {
    let after = edges.partition_point(|(index, _)| *index < at);
    after.checked_sub(1).map_or(px(0.), |ix| edges[ix].1)
}

/// Moves the letters of a line apart and what follows a tab to the next stop, and wraps it only
/// then.
fn space(line: &mut WrappedLine, shape: &TextShape, wrap_width: Option<Pixels>) {
    let mut layout = Arc::clone(&line.unwrapped_layout);
    if shape.letter_spacing != px(0.) {
        let joined = joined(&line.text);
        let is_joined = |at| is_in(&joined, at);
        let spacing = shape.letter_spacing;
        layout = Arc::new(spaced(&layout, &line.text, spacing, is_joined));
    }
    let starts = wrap_width.map_or(Vec::new(), |width| {
        let edges = edges(&layout);
        row_starts(&line.text, |at| x_in(&edges, at), width, shape.tab())
    });
    if line.text.contains('\t') {
        let widened = with_tabs(&layout, &line.text, &starts, shape.tab(), false);
        layout = Arc::new(widened);
    }
    let boundaries = first_glyphs(&layout, &starts);
    **line = Arc::new(WrappedLineLayout {
        unwrapped_layout: layout,
        wrap_boundaries: boundaries.into_iter().collect(),
        wrap_width,
    });
}

/// How wide a tab is after so much of its row, with a stop every `step`. It is never narrower
/// than half a blank.
fn tab_width(before: Pixels, step: Pixels) -> Pixels {
    if step <= px(0.) {
        return px(0.);
    }
    let width = step - px(before.max(px(0.)).as_f32() % step.as_f32());
    if width < step / 16. {
        width + step
    } else {
        width
    }
}

/// Makes each tab as wide as it is up to the next stop of its row. The second and later rows
/// begin at `starts`.
fn with_tabs(
    line: &LineLayout,
    text: &str,
    starts: &[usize],
    step: Pixels,
    is_rtl: bool,
) -> LineLayout {
    let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    let lefts = glyphs.clone().map(|it| it.position.x);
    let ends = lefts.clone().skip(1).chain([line.width]);
    let mut widths: Vec<_> = glyphs
        .zip(lefts.zip(ends))
        .map(|(glyph, (left, right))| (glyph.index, right - left))
        .collect();
    let mut starts = starts.iter().peekable();
    let mut before = px(0.);
    let mut widen = |(index, width): &mut (usize, Pixels)| {
        if starts.next_if(|start| **start <= *index).is_some() {
            before = px(0.);
        }
        if text.as_bytes()[*index] == b'\t' {
            *width = tab_width(before, step);
        }
        before += *width;
    };
    // Tabs are in the direction of the paragraph, so all that is before one is on one side of it.
    if is_rtl {
        widths.iter_mut().rev().for_each(&mut widen);
    } else {
        widths.iter_mut().for_each(&mut widen);
    }
    let mut widths = widths.into_iter();
    let mut x = None;
    let runs = line.runs.iter().map(|run| {
        let glyphs = run
            .glyphs
            .iter()
            .zip(&mut widths)
            .map(|(glyph, (_, width))| {
                let mut glyph = glyph.clone();
                glyph.position.x = *x.get_or_insert(glyph.position.x);
                x = Some(glyph.position.x + width);
                glyph
            });
        ShapedRun {
            font_id: run.font_id,
            glyphs: glyphs.collect(),
        }
    });
    let runs = runs.collect();
    LineLayout {
        font_size: line.font_size,
        width: x.unwrap_or(line.width),
        ascent: line.ascent,
        descent: line.descent,
        runs,
        len: line.len,
    }
}

/// The first glyph of each row of a line from left to right.
fn first_glyphs(layout: &LineLayout, starts: &[usize]) -> Vec<WrapBoundary> {
    let mut starts = starts.iter().peekable();
    let mut boundaries = Vec::with_capacity(starts.len());
    for (run_ix, run) in layout.runs.iter().enumerate() {
        for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
            while starts.next_if(|at| **at <= glyph.index).is_some() {
                boundaries.push(WrapBoundary { run_ix, glyph_ix });
            }
        }
    }
    boundaries
}

/// How far along a row the text up to an offset reaches.
#[derive(Clone, Copy)]
struct Pen {
    at: usize,
    /// Where the row would start if its tabs had the width that `x` has for them.
    origin: Pixels,
}

/// Where a line that is wrapped to `width` starts its second and later rows. `x` says how far
/// from the start of the line an offset is, with tabs of any width. Those reach to the next stop,
/// and there is one every `tab`.
fn row_starts(text: &str, x: impl Fn(usize) -> Pixels, width: Pixels, tab: Pixels) -> Vec<usize> {
    let start = |at| Pen { at, origin: x(at) };
    let go = |pen: &mut Pen, to: usize| {
        for (ix, _) in text[pen.at..to].match_indices('\t') {
            let at = pen.at + ix;
            let before = x(at) - pen.origin;
            pen.origin = x(at + 1) - before - tab_width(before, tab);
        }
        pen.at = to;
        x(to) - pen.origin
    };
    let mut starts = Vec::new();
    let mut row = 0;
    let mut pen = start(0);
    for end in break_points(text).into_iter().chain([text.len()]) {
        // The spaces after the last word may stand out.
        let word = pen.at;
        let solid = word + without_hanging_blanks(&text[word..end]).len();
        let mut is_too_wide = go(&mut pen.clone(), solid) > width;
        if word > row && is_too_wide {
            starts.push(word);
            row = word;
            pen = start(word);
            is_too_wide = go(&mut pen.clone(), solid) > width;
        }
        // A word wider than the row breaks anywhere.
        let word_in_parts = is_too_wide.then(|| text[word..solid].grapheme_indices(true));
        for (ix, character) in word_in_parts.into_iter().flatten() {
            let at = word + ix;
            if go(&mut pen.clone(), at + character.len()) > width && at > row {
                starts.push(at);
                row = at;
                pen = start(at);
            }
            go(&mut pen, at + character.len());
        }
        go(&mut pen, end);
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
            left_out: px(0.),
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
        left_out: px(0.),
        wraps: false,
        cells: OnceCell::new(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_reaches_to_the_next_stop_that_is_half_a_blank_away() {
        // The stops are 8 blanks of 4 px apart. The width before the tab and Edge's of the tab.
        for (before, wanted) in [(0., 32.), (28.4, 3.6), (31.1, 32.9), (32., 32.)] {
            let width = tab_width(px(before), px(32.));
            assert!((width - px(wanted)).abs() < px(0.01), "{before}: {width}");
        }
    }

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
            let mut starts = row_starts(text, |at| px(at as f32 * 10.), px(width), px(40.));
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
