use std::{cell::OnceCell, collections::HashMap, ops::Range, sync::Arc};

use gpui::{
    Bounds, Corners, Font, Hsla, LineLayout, PaintQuad, Pixels, Point, ShapedGlyph, ShapedLine,
    ShapedRun, SharedString, Size, TextAlign, TextRun, Window, fill, point, px, size,
};
use unicode_bidi::Level;
use unicode_segmentation::UnicodeSegmentation;

use super::{
    bidi::{Character, Order, PieceKind, caret},
    placement,
};

const ELLIPSIS: &str = "\u{2026}";
/// How much too long a text may be, so that no inexact sum makes a row or an ellipsis.
const TOLERANCE: Pixels = px(0.01);
/// GPUI rounds the height of a box, which must not hide the last row.
const HEIGHT_TOLERANCE: Pixels = px(0.5);

/// A stretch of text in one style.
#[derive(Clone)]
pub(super) struct Run {
    pub(super) range: Range<usize>,
    pub(super) style: TextRun,
    pub(super) font_size: Pixels,
    pub(super) line_height: Pixels,
    /// How far above the baseline of the row the text is.
    pub(super) raise: Pixels,
    pub(super) letter_spacing: Pixels,
    pub(super) link: Option<usize>,
}

impl Run {
    /// How far below the top of a row the baseline of this style is.
    pub(super) fn baseline(&self, window: &Window) -> Pixels {
        text_baseline(&self.style.font, self.font_size, self.line_height, window)
    }
}

/// How far below the top of a row the baseline of a font is in a browser.
pub fn text_baseline(
    font: &Font,
    font_size: Pixels,
    line_height: Pixels,
    window: &Window,
) -> Pixels {
    Letters::of(font, font_size, window).baseline(line_height, window)
}

/// How far the letters of a font reach above and below their baseline, in whole device pixels.
/// Other fonts in the same line do not count, so these are not the numbers of a shaped line.
#[derive(Clone, Copy)]
struct Letters {
    ascent: Pixels,
    descent: Pixels,
}

impl Letters {
    fn of(font: &Font, font_size: Pixels, window: &Window) -> Self {
        let fonts = window.text_system();
        let font = fonts.resolve_font(font);
        let scale = window.scale_factor();
        let whole = |length: Pixels| (length.abs() * scale).round() / scale;
        Self {
            ascent: whole(fonts.ascent(font, font_size)),
            descent: whole(fonts.descent(font, font_size)),
        }
    }

    fn height(self) -> Pixels {
        self.ascent + self.descent
    }

    fn baseline(self, line_height: Pixels, window: &Window) -> Pixels {
        let scale = window.scale_factor();
        let [row, ascent, descent] =
            [line_height, self.ascent, self.descent].map(|it| it.as_f32() * scale);
        px(placement::baseline(row, ascent, descent) / scale)
    }
}

/// A colour behind a stretch of text, round at both ends.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Mark {
    pub(super) color: Hsla,
    pub(super) radius: Pixels,
}

/// The styled text of an element. The runs cover the text in order, and there is
/// at least one.
pub(super) struct Source {
    pub(super) text: SharedString,
    pub(super) order: Order,
    pub(super) runs: Vec<Run>,
    pub(super) marks: Vec<(Range<usize>, Mark)>,
    /// How high a row without any style of its own is, and where its baseline is.
    pub(super) line_height: Pixels,
    pub(super) baseline: Pixels,
    pub(super) longest_word: OnceCell<Pixels>,
}

/// Part of a row in one font size and at one height.
struct Segment {
    x: Pixels,
    /// Where the segment starts in the source, or `None` for the ellipsis.
    start: Option<usize>,
    /// Whether its letters follow each other to the left.
    is_rtl: bool,
    level: Level,
    line: ShapedLine,
    line_height: Pixels,
    letters: Letters,
    baseline: Pixels,
    raise: Pixels,
}

struct Row {
    /// What it covers of the source, with the spaces at its end but without a line break.
    range: Range<usize>,
    y: Pixels,
    height: Pixels,
    baseline: Pixels,
    width: Pixels,
    indent: Pixels,
    segments: Vec<Segment>,
    /// What is drawn behind the words, from the top left of the row.
    marks: Vec<PaintQuad>,
}

/// Text broken into rows. Unlike GPUI's own text element it mixes font sizes on
/// one baseline, and it finds links in centred and right-aligned rows.
pub(super) struct Flow {
    rows: Vec<Row>,
    size: Size<Pixels>,
    is_rtl: bool,
}

/// A place in a text, in bytes from its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextPlace {
    /// The edge of a character that is nearest.
    pub edge: usize,
    /// The start of the character that covers the place.
    pub under: Option<usize>,
}

/// A row of which something is selected. All places are from the top left of the text.
pub(super) struct SelectedRow {
    /// From left to right. Text in two directions can be selected in more than one place.
    pub(super) areas: Vec<Bounds<Pixels>>,
    /// All its words in the colour of a selection, with the place where their baseline starts.
    pub(super) words: Vec<(Point<Pixels>, ShapedLine)>,
}

struct BrokenRow {
    range: Range<usize>,
    /// What counts in its width, which is not the blanks at which it wraps.
    words: Range<usize>,
    width: Pixels,
}

impl Segment {
    /// Where the edge before a byte of the segment's text is in the row.
    fn x_at(&self, index: usize) -> Pixels {
        if !self.is_rtl {
            return self.x + self.line.x_for_index(index);
        }
        let glyphs = self.line.runs.iter().flat_map(|run| run.glyphs.iter());
        let before = glyphs.filter(|glyph| glyph.index < index);
        let left = before.map(|glyph| glyph.position.x).reduce(Pixels::min);
        self.x + left.unwrap_or(self.line.width())
    }

    /// The left and the right end of a part of the source in the row.
    fn extent(&self, range: &Range<usize>) -> Option<(Pixels, Pixels)> {
        let start = self.start?;
        let part = overlap(range, &(start..start + self.line.len()))?;
        let (a, b) = (self.x_at(part.start - start), self.x_at(part.end - start));
        Some((a.min(b), a.max(b)))
    }
}

impl Flow {
    /// Breaks the text at the width of `area`. If a height is given, the rows that
    /// fit are in the middle of it, and the first is there in any case. As in a browser, a line
    /// break at the end adds no row, so an empty text has none.
    pub(super) fn new(
        source: &Source,
        area: Size<Option<Pixels>>,
        max_lines: Option<usize>,
        window: &Window,
    ) -> Self {
        let Size { width, height } = area;
        let fitting =
            height.map(|it| ((it + HEIGHT_TOLERANCE) / source.line_height).max(1.) as usize);
        let max_lines = fitting.into_iter().chain(max_lines).min();
        let max_lines = max_lines.unwrap_or(usize::MAX);
        let mut broken = Vec::new();
        let mut start = 0;
        for line in source.text.split_terminator('\n') {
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
            is_rtl: source.order.is_rtl,
        };
        let last = broken.len().saturating_sub(1);
        for (ix, row) in broken.into_iter().enumerate() {
            let segments = if truncated && ix == last {
                source.shape_truncated(row.range.clone(), width, window)
            } else {
                source.shape(row.words.clone(), window)
            };
            flow.push(source, row, segments, window);
        }
        if let Some(height) = height {
            let above = ((height - flow.size.height) / 2.).max(px(0.));
            flow.rows.iter_mut().for_each(|row| row.y += above);
        }
        flow
    }

    fn push(&mut self, source: &Source, row: BrokenRow, segments: Vec<Segment>, window: &Window) {
        let is_level = |it: &&Segment| it.raise == px(0.);
        let rooms = segments.iter().filter(is_level);
        let rooms = rooms.map(|it| (it.baseline, it.line_height - it.baseline));
        let first = source.run_at(row.range.start);
        let (baseline, below) = rooms
            .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
            .unwrap_or_else(|| {
                if first.raise == px(0.) {
                    (px(0.), first.line_height)
                } else {
                    (source.baseline, source.line_height - source.baseline)
                }
            });
        let height = baseline + below;
        let shaped = width_of(&segments);
        self.rows.push(Row {
            range: row.range.clone(),
            y: self.size.height,
            height,
            baseline,
            marks: source.marks_in(row.range, baseline, &segments, window),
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
        self.size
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
            let top = row.y + row.baseline - segment.letters.ascent;
            (top, segment.letters.height())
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
                for run in &source.runs {
                    let (Some(link), Some((left, right))) = (run.link, segment.extent(&run.range))
                    else {
                        continue;
                    };
                    let (top, height) = top_and_height(row, segment);
                    let origin = point(row.indent + left, top);
                    let extent = size(right - left, height);
                    found.push((link, Bounds::new(origin, extent)));
                }
            }
        }
        found
    }

    /// The place in the text that is nearest to a position relative to its top left.
    pub(super) fn place_at(&self, position: Point<Pixels>) -> Option<TextPlace> {
        let distance = |row: &Row| {
            let above = row.y - position.y;
            above.max(position.y - row.y - row.height).max(px(0.))
        };
        let mut rows = self.rows.iter();
        let mut row = rows.next()?;
        for other in rows {
            if distance(other) < distance(row) {
                row = other;
            }
        }
        let x = position.x - row.indent;
        let is_in_row = position.y >= row.y && position.y < row.y + row.height;
        let mut characters = Vec::new();
        let mut sides = Vec::new();
        for segment in &row.segments {
            let Some(start) = segment.start else { continue };
            let mut add = |(ix, character): (usize, &str)| {
                let end = ix + character.len();
                let (a, b) = (segment.x_at(ix), segment.x_at(end));
                sides.push((a.min(b), a.max(b)));
                characters.push(Character {
                    range: start + ix..start + end,
                    level: segment.level,
                });
            };
            let in_text = segment.line.text.grapheme_indices(true);
            if segment.is_rtl {
                in_text.rev().for_each(&mut add);
            } else {
                in_text.for_each(&mut add);
            }
        }
        // The first character that ends behind the pointer, which can be in the room before it.
        let near = sides.iter().position(|(_, right)| x < *right);
        let near = near.unwrap_or(sides.len().saturating_sub(1));
        let side = sides.get(near);
        let is_over = side.is_some_and(|(left, right)| is_in_row && x >= *left && x < *right);
        let is_right_half = side.is_some_and(|(left, right)| x - *left > *right - x);
        let edge = near + usize::from(is_right_half);
        let place = TextPlace {
            edge: caret(&characters, edge, self.is_rtl).unwrap_or(row.range.start),
            under: is_over.then(|| characters[near].range.start),
        };
        Some(place)
    }

    /// The rows with something selected in them: the area behind it, and the row's words in
    /// `color`, each with its place.
    pub(super) fn selected(
        &self,
        source: &Source,
        range: &Range<usize>,
        color: Hsla,
        window: &Window,
    ) -> Vec<SelectedRow> {
        let mut found = Vec::new();
        for (ix, row) in self.rows.iter().enumerate() {
            let breaks_line = self.rows.get(ix + 1).is_some_and(|next| {
                next.range.start > row.range.end && range.contains(&row.range.end)
            });
            let part = overlap(range, &row.range);
            if part.is_none() && !breaks_line {
                continue;
            }
            let part = part.unwrap_or(row.range.end..row.range.end);
            let shown = || row.segments.iter().filter_map(|it| Some((it.start?, it)));
            let words_end = shown().map(|(start, it)| start + it.line.len()).max();
            let words_end = words_end.unwrap_or(row.range.start);
            let is_cut = row.segments.iter().any(|it| it.start.is_none());
            let extents = row.segments.iter().filter_map(|it| it.extent(&part));
            let mut extents: Vec<_> = extents.collect();
            if !is_cut && (breaks_line || part.end > words_end) {
                // The spaces and the break are after the words, which is on their left in a
                // paragraph from right to left.
                let blanks = |at: usize| source.width(words_end..at.max(words_end), window);
                let near = blanks(part.start);
                let mut far = blanks(part.end);
                if breaks_line {
                    far += source.line_break_width(row.range.end, window);
                }
                if source.order.is_rtl {
                    extents.insert(0, (-far, -near));
                } else {
                    extents.push((row.width + near, row.width + far));
                }
            }
            let mut areas: Vec<Bounds<Pixels>> = Vec::new();
            for (left, right) in extents {
                let left = row.indent + left;
                let right = row.indent + right;
                match areas.last_mut() {
                    Some(last) if (left - last.right()).abs() < px(0.01) => {
                        last.size.width = right - last.left();
                    }
                    _ => areas.push(Bounds::new(
                        point(left, row.y),
                        size(right - left, row.height),
                    )),
                }
            }
            let words = shown().map(|(start, segment)| {
                let line = source.recolored(segment, start, color, window);
                (row.baseline_of(segment), line)
            });
            found.push(SelectedRow {
                areas,
                words: words.collect(),
            });
        }
        found
    }

    /// What to paint behind the words of a text at `origin`.
    pub(super) fn marks(&self, origin: Point<Pixels>) -> impl Iterator<Item = PaintQuad> {
        self.rows.iter().flat_map(move |row| {
            row.marks.iter().cloned().map(move |mut mark| {
                mark.bounds.origin += origin + point(row.indent, row.y);
                mark
            })
        })
    }

    /// Every segment with the place where its baseline starts.
    pub(super) fn segments(&self) -> impl Iterator<Item = (Point<Pixels>, &ShapedLine)> {
        self.rows.iter().flat_map(|row| {
            let segments = row.segments.iter();
            segments.map(|it| (row.baseline_of(it), &it.line))
        })
    }
}

impl Row {
    fn baseline_of(&self, segment: &Segment) -> Point<Pixels> {
        let y = self.y + self.baseline - segment.raise;
        point(self.indent + segment.x, y)
    }
}

impl Source {
    /// Whether every row is a whole number of device pixels high, whichever words are in it.
    pub(super) fn has_whole_rows(&self, window: &Window) -> bool {
        let is_whole = |length: Pixels| {
            let length = length.as_f32() * window.scale_factor();
            (length - length.round()).abs() < 0.001
        };
        let mut level = self.runs.iter().filter(|run| run.raise == px(0.));
        is_whole(self.line_height) && level.all(|run| is_whole(run.line_height))
    }

    fn run_at(&self, offset: usize) -> &Run {
        self.runs
            .iter()
            .find(|run| run.range.contains(&offset))
            .unwrap_or(&self.runs[self.runs.len() - 1])
    }

    fn trim_end(&self, range: Range<usize>) -> Range<usize> {
        range.start..range.start + self.text[range.clone()].trim_end().len()
    }

    /// Shapes a range without line breaks, one segment for each change of font size
    /// or height.
    fn shape(&self, range: Range<usize>, window: &Window) -> Vec<Segment> {
        let mut segments = Vec::new();
        let mut x = px(0.);
        let mut push =
            |text: &str, start: usize, first: &Run, styles: &[TextRun], level, is_rtl| {
                let text = SharedString::from(text.to_owned());
                let mut segment = shape_segment(text, Some(start), first, styles, x, window);
                segment.level = level;
                segment.is_rtl = is_rtl;
                x += segment.line.width();
                segments.push(segment);
            };
        // GPUI finds the colours of a line from left to right, so from right to left each style is
        // a line.
        let starts: Vec<_> = self.runs.iter().map(|run| run.range.start).collect();
        for piece in self.order.pieces(&self.text, range, &starts) {
            let style = |run: &Run, len| TextRun {
                len,
                ..run.style.clone()
            };
            if piece.kind != PieceKind::LeftToRight {
                let run = self.run_at(piece.range.start);
                let styles = [style(run, piece.range.len())];
                let start = piece.range.start;
                match piece.kind {
                    PieceKind::Mark(mark) => {
                        let mark = mark.to_string();
                        push(&mark, start, run, &styles, piece.level, false);
                    }
                    _ => {
                        let text = &self.text[piece.range];
                        push(text, start, run, &styles, piece.level, true);
                    }
                }
                continue;
            }
            let runs = self.runs.iter();
            let runs = runs.filter_map(|run| Some((run, overlap(&run.range, &piece.range)?)));
            let mut runs = runs.peekable();
            while let Some((first, mut part)) = runs.next() {
                let mut styles = vec![style(first, part.len())];
                let is_alike =
                    |run: &Run| (run.font_size, run.raise) == (first.font_size, first.raise);
                while let Some((run, next)) = runs.next_if(|(run, _)| is_alike(run)) {
                    styles.push(style(run, next.len()));
                    part.end = next.end;
                }
                let text = &self.text[part.clone()];
                push(text, part.start, first, &styles, piece.level, false);
            }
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
            let mut ellipsis = shape_segment(ELLIPSIS.into(), None, run, &[style], x, window);
            let room = ellipsis.line.width();
            let fits = width.is_none_or(|width| x + room <= width + TOLERANCE);
            if fits || kept.is_empty() {
                if self.order.is_rtl {
                    ellipsis.x = px(0.);
                    segments.iter_mut().for_each(|it| it.x += room);
                    segments.insert(0, ellipsis);
                } else {
                    segments.push(ellipsis);
                }
                return segments;
            }
            let last = self.text[kept.clone()].graphemes(true).next_back();
            kept.end -= last.map_or(0, str::len);
            kept = self.trim_end(kept);
        }
    }

    /// The marks of a row of these segments. Like a browser, a mark is as high as its
    /// letters whatever the line height is, covers the spaces at which a row breaks,
    /// and has corners only where it starts and ends.
    fn marks_in(
        &self,
        row: Range<usize>,
        baseline: Pixels,
        segments: &[Segment],
        window: &Window,
    ) -> Vec<PaintQuad> {
        let shown = segments.iter().filter_map(|it| Some((it.start?, it)));
        let shown: Vec<_> = shown.collect();
        let words_end = shown.iter().map(|(start, it)| start + it.line.len()).max();
        let words_end = words_end.unwrap_or(row.start);
        let is_cut = shown.len() < segments.len();
        let mark_in = |(extent, mark): &(Range<usize>, Mark)| {
            let covered = overlap(extent, &row)?;
            let parts = shown.iter().filter_map(|(_, segment)| {
                let (left, right) = segment.extent(&covered)?;
                Some((left, right, segment))
            });
            let (mut left, mut right, largest) = parts.reduce(|a, b| {
                let is_larger = b.2.line.font_size > a.2.line.font_size;
                let largest = if is_larger { b.2 } else { a.2 };
                (a.0.min(b.0), a.1.max(b.1), largest)
            })?;
            if covered.end > words_end {
                let blanks = if is_cut {
                    px(0.)
                } else {
                    self.width(words_end..covered.end, window)
                };
                if self.order.is_rtl {
                    left = -blanks;
                } else {
                    right = width_of(segments) + blanks;
                }
            }
            let bounds = Bounds::new(
                point(left, baseline - largest.raise - largest.letters.ascent),
                size(right - left, largest.letters.height()),
            );
            let radius = |is_end| if is_end { mark.radius } else { px(0.) };
            let start = radius(covered.start == extent.start);
            let end = radius(covered.end == extent.end);
            let (on_left, on_right) = if self.order.is_rtl {
                (end, start)
            } else {
                (start, end)
            };
            let corners = Corners {
                top_left: on_left,
                bottom_left: on_left,
                top_right: on_right,
                bottom_right: on_right,
            };
            let corners = corners.clamp_radii_for_quad_size(bounds.size);
            Some(fill(bounds, mark.color).corner_radii(corners))
        };
        self.marks.iter().filter_map(mark_in).collect()
    }

    /// The words of `segment` in one colour. GPUI shapes text anew where its colour changes, so
    /// the letters take their places from the segment.
    fn recolored(
        &self,
        segment: &Segment,
        start: usize,
        color: Hsla,
        window: &Window,
    ) -> ShapedLine {
        let covered = start..start + segment.line.len();
        let styles = self.runs.iter().filter_map(|run| {
            let len = overlap(&run.range, &covered)?.len();
            let style = TextRun {
                len,
                color,
                ..run.style.clone()
            };
            Some(style)
        });
        let styles: Vec<_> = styles.collect();
        let text = segment.line.text.clone();
        let size = segment.line.font_size;
        let mut line = window.text_system().shape_line(text, size, &styles, None);
        let placed: &Arc<LineLayout> = &segment.line;
        *line = placed.clone();
        line
    }

    /// How wide a selected line break is shown, which is as wide as a space.
    fn line_break_width(&self, at: usize, window: &Window) -> Pixels {
        let run = self.run_at(at);
        let style = TextRun {
            len: 1,
            ..run.style.clone()
        };
        let space = shape_segment(" ".into(), None, run, &[style], px(0.), window);
        space.line.width()
    }

    fn width(&self, range: Range<usize>, window: &Window) -> Pixels {
        width_of(&self.shape(range, window))
    }

    /// How wide the widest part is that only a narrower room breaks.
    pub(super) fn longest_word(&self, window: &Window) -> Pixels {
        *self.longest_word.get_or_init(|| {
            let mut longest = px(0.);
            let mut start = 0;
            for line in self.text.split('\n') {
                let mut word = start;
                let ends = break_points(line).chain([line.len()]);
                for end in ends.map(|end| start + end) {
                    longest = longest.max(self.width(self.trim_end(word..end), window));
                    word = end;
                }
                start += line.len() + 1;
            }
            longest
        })
    }

    fn row(&self, range: Range<usize>, words: Range<usize>, window: &Window) -> BrokenRow {
        BrokenRow {
            width: self.width(words.clone(), window),
            range,
            words,
        }
    }

    /// The last row of a line. As in a browser, the blanks at its end count if they fit.
    fn last_row(&self, range: Range<usize>, limit: Option<Pixels>, window: &Window) -> BrokenRow {
        let whole = self.row(range.clone(), range.clone(), window);
        if limit.is_none_or(|limit| whole.width <= limit) {
            return whole;
        }
        self.row(range.clone(), self.trim_end(range), window)
    }

    fn break_line(
        &self,
        line: Range<usize>,
        width: Option<Pixels>,
        window: &Window,
        rows: &mut Vec<BrokenRow>,
    ) {
        let limit = width.map(|width| width + TOLERANCE);
        // The row is measured as a whole, as a letter can be closer to the space beside it.
        let is_too_wide = |range| {
            let words = self.trim_end(range);
            limit.is_some_and(|limit| self.width(words, window) > limit)
        };
        if !is_too_wide(line.clone()) {
            rows.push(self.last_row(line, limit, window));
            return;
        }
        let mut row = line.start;
        let mut chunk = line.start;
        for end in break_points(&self.text[line.clone()])
            .map(|end| line.start + end)
            .chain([line.end])
        {
            if chunk > row && is_too_wide(row..end) {
                rows.push(self.row(row..chunk, self.trim_end(row..chunk), window));
                row = chunk;
            }
            if row == chunk && is_too_wide(chunk..end) {
                // A word wider than the row breaks anywhere.
                for (ix, grapheme) in self.text[self.trim_end(chunk..end)].grapheme_indices(true) {
                    let at = chunk + ix;
                    if at > row && is_too_wide(row..at + grapheme.len()) {
                        rows.push(self.row(row..at, row..at, window));
                        row = at;
                    }
                }
            }
            chunk = end;
        }
        rows.push(self.last_row(row..line.end, limit, window));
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
    let mut line = window
        .text_system()
        .shape_line(text, run.font_size, styles, None);
    if run.letter_spacing != px(0.) {
        *line = Arc::new(spaced(&line, &line.text, run.letter_spacing));
    }
    let letters = Letters::of(&run.style.font, run.font_size, window);
    Segment {
        x,
        start,
        is_rtl: false,
        level: Level::ltr(),
        line_height: run.line_height,
        letters,
        baseline: letters.baseline(run.line_height, window),
        raise: run.raise,
        line,
    }
}

/// GPUI has no letter spacing, so the glyphs are moved after they are shaped. Those
/// of one character, such as a letter and its accent, stay together.
pub(crate) fn spaced(line: &LineLayout, text: &str, spacing: Pixels) -> LineLayout {
    let starts: Vec<usize> = text.grapheme_indices(true).map(|it| it.0).collect();
    let character = |glyph: &ShapedGlyph| starts.partition_point(|it| *it <= glyph.index);
    let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    let mut places: Vec<_> = glyphs.map(|it| (it.position.x, character(it))).collect();
    // From left to right, which is not the order of the text in every script.
    places.sort_by_key(|it| it.0);
    let mut moves = HashMap::new();
    for (_, character) in places {
        let before = moves.len();
        moves
            .entry(character)
            .or_insert_with(|| spacing * before as f32);
    }
    let runs = line.runs.iter().map(|run| ShapedRun {
        font_id: run.font_id,
        glyphs: run
            .glyphs
            .iter()
            .map(|glyph| {
                let mut glyph = glyph.clone();
                glyph.position.x += moves[&character(&glyph)];
                glyph
            })
            .collect(),
    });
    LineLayout {
        font_size: line.font_size,
        width: (line.width + spacing * moves.len() as f32).max(px(0.)),
        ascent: line.ascent,
        descent: line.descent,
        runs: runs.collect(),
        len: line.len,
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
pub(crate) fn break_points(line: &str) -> impl Iterator<Item = usize> {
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
