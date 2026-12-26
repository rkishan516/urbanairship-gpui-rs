use std::{cell::OnceCell, collections::HashMap, ops::Range, sync::Arc};

use gpui::{
    Bounds, Corners, Font, Hsla, LineLayout, PaintQuad, Pixels, Point, ShapedGlyph, ShapedLine,
    ShapedRun, SharedString, Size, TextAlign, TextRun, Window, fill, point, px, size,
};
use unicode_bidi::Level;
use unicode_segmentation::UnicodeSegmentation;

use super::{
    bidi::{
        Character, Order, PieceKind, SOFT_HYPHEN, caret, continues, dragged, edge_of, show_hyphen,
    },
    joined::is_in,
    line_break::{break_points, without_hanging_blanks},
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
    /// The parts without letter spacing.
    pub(super) joined: Vec<Range<usize>>,
    pub(super) runs: Vec<Run>,
    /// The style of the paragraph itself, as an empty run.
    pub(super) block: Run,
    pub(super) marks: Vec<(Range<usize>, Mark)>,
    pub(super) longest_word: OnceCell<Pixels>,
}

/// Part of a row in one font size and at one height.
struct Segment {
    x: Pixels,
    /// What it shows of the source, or `None` for the ellipsis.
    range: Option<Range<usize>>,
    /// Whether its letters follow each other to the left.
    is_rtl: bool,
    /// Whether it is a tab or a `\r`.
    is_gap: bool,
    level: Level,
    line: ShapedLine,
    line_height: Pixels,
    letters: Letters,
    baseline: Pixels,
    raise: Pixels,
}

/// Characters from left to right with the left and the right end of each.
#[derive(Default)]
struct Strip {
    characters: Vec<Character>,
    sides: Vec<(Pixels, Pixels)>,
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
    /// The blanks at which it wraps, which a press beside the words finds.
    blanks: Strip,
    /// The same blanks as they are drawn. A link and its line go on over them.
    hanging: Vec<Segment>,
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
    /// Whether the edge is the end of a row that wraps, and not the start of the next row.
    pub ends_row: bool,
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
    /// Whether it is the last row up to a line break.
    ends_line: bool,
}

impl Strip {
    fn of(segments: &[Segment]) -> Self {
        let mut strip = Self::default();
        for segment in segments {
            let Some(Range { start, end }) = segment.range else {
                continue;
            };
            let text = &segment.line.text;
            let mut add = |(ix, character): (usize, &str)| {
                let next = ix + character.len();
                let (a, b) = (segment.x_at(ix), segment.x_at(next));
                strip.sides.push((a.min(b), a.max(b)));
                // The hyphen has fewer bytes than the soft hyphen that it stands for.
                let is_last = next == text.len();
                strip.characters.push(Character {
                    range: start + ix..if is_last { end } else { start + next },
                    level: segment.level,
                });
            };
            let in_text = text.grapheme_indices(true);
            if segment.is_rtl {
                in_text.rev().for_each(&mut add);
            } else {
                in_text.for_each(&mut add);
            }
        }
        strip
    }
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
        let own = self.range.as_ref()?;
        let start = own.start;
        let part = overlap(range, own)?;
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
        let mut broken = Vec::new();
        let truncated;
        // The Web SDK gives a text that has room for one row only `white-space: nowrap`.
        let is_one_row = source.is_one_row(height, max_lines);
        let max_lines = source.most_rows(height, max_lines);
        let joined = if is_one_row {
            source.with_blanks_joined()
        } else {
            None
        };
        let source = joined.as_ref().unwrap_or(source);
        if is_one_row {
            let row = source.whole_row(window);
            truncated = width.is_some_and(|width| row.width > width + TOLERANCE);
            broken.push(row);
        } else {
            let mut start = 0;
            for line in source.text.split_inclusive('\n') {
                if broken.len() > max_lines {
                    break;
                }
                // A browser has no place between `\r` and the end of its line.
                let end = start + line.trim_end_matches(['\r', '\n']).len();
                source.break_line(start..end, width, window, &mut broken);
                start += line.len();
            }
            truncated = broken.len() > max_lines;
            broken.truncate(max_lines);
        }

        let mut flow = Self {
            rows: Vec::with_capacity(broken.len()),
            size: Size::default(),
            is_rtl: source.order.is_rtl,
        };
        let last = broken.len().saturating_sub(1);
        for (ix, row) in broken.into_iter().enumerate() {
            if truncated && ix == last {
                let segments = source.shape(row.range.clone(), false, window);
                let words = row.width;
                flow.push(source, row, segments, Default::default(), window);
                flow.truncate(source, words, width, window);
            } else {
                let segments = source.shape(row.words.clone(), !row.ends_line, window);
                let blanks = source.blanks_after(&row, width_of(&segments), window);
                flow.push(source, row, segments, blanks, window);
            }
        }
        if let Some(height) = height {
            let above = ((height - flow.size.height) / 2.).max(px(0.));
            flow.rows.iter_mut().for_each(|row| row.y += above);
        }
        flow
    }

    fn push(
        &mut self,
        source: &Source,
        row: BrokenRow,
        segments: Vec<Segment>,
        (blanks, hanging): (Strip, Vec<Segment>),
        window: &Window,
    ) {
        let is_level = |it: &&Segment| it.raise == px(0.);
        let rooms = segments.iter().filter(is_level);
        let rooms = rooms.map(|it| (it.baseline, it.line_height - it.baseline));
        let first = source.run_at(row.range.start);
        let (baseline, below) = rooms
            .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
            .unwrap_or_else(|| {
                let run = if first.raise == px(0.) {
                    first
                } else {
                    &source.block
                };
                let baseline = run.baseline(window);
                (baseline, run.line_height - baseline)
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
            blanks,
            hanging,
        });
        self.size.height += height;
        self.size.width = self.size.width.max(shaped).max(row.width);
    }

    /// Ends the last row, whose words are `words` wide, with an ellipsis. Like in a browser, its
    /// height, its marks and its place across stay those of the whole words, so the ellipsis can
    /// stand beside the text.
    fn truncate(&mut self, source: &Source, words: Pixels, width: Option<Pixels>, window: &Window) {
        let Some(row) = self.rows.last_mut() else {
            return;
        };
        row.segments = source.truncated(std::mem::take(&mut row.segments), width, window);
        if self.is_rtl {
            // A row from right to left starts at the right end of its words.
            let moved = words - row.width;
            row.marks
                .iter_mut()
                .for_each(|it| it.bounds.origin.x += moved);
            let moved = words - width_of(&row.segments);
            row.segments.iter_mut().for_each(|it| it.x += moved);
        }
        row.width = words;
        if let Some(width) = width {
            self.size.width = width;
        }
    }

    pub(super) fn align(&mut self, align: TextAlign, width: Pixels) {
        for row in &mut self.rows {
            let spare = width - row.width;
            row.indent = match align {
                // A row that is too wide starts where its paragraph starts.
                _ if spare < px(0.) && self.is_rtl => spare,
                _ if spare < px(0.) => px(0.),
                TextAlign::Left => px(0.),
                TextAlign::Center => spare / 2.,
                TextAlign::Right => spare,
            };
        }
    }

    pub(super) fn size(&self) -> Size<Pixels> {
        self.size
    }

    /// The box around the rows, which is narrower than the text if no row fills its `width`. The
    /// blanks at which a row wraps are in it as far as the text has room for them.
    pub(super) fn rows_box(&self, width: Pixels) -> Bounds<Pixels> {
        let rows = self.rows.iter().map(|it| {
            let (words_end, blanks) = (it.indent + it.width, width_of(&it.hanging));
            let (left, right) = if self.is_rtl {
                (it.indent.min((it.indent - blanks).max(px(0.))), words_end)
            } else {
                (it.indent, words_end.max((words_end + blanks).min(width)))
            };
            Bounds::new(point(left, it.y), size(right - left, it.height))
        });
        rows.reduce(|a, b| a.union(&b)).unwrap_or_default()
    }

    /// The link under a position relative to the top left of the text.
    pub(super) fn link_at(&self, source: &Source, position: Point<Pixels>) -> Option<usize> {
        let row = self
            .rows
            .iter()
            .find(|row| position.y >= row.y && position.y < row.y + row.height)?;
        let x = position.x - row.indent;
        let is_under = |it: &&Segment| it.x <= x && x < it.x + it.line.width();
        let segment = row.drawn().find(is_under)?;
        let offset = segment.range.as_ref()?.start + segment.line.index_for_x(x - segment.x)?;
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
            for segment in row.drawn() {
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
            // On the border of two rows a press is in the lower one.
            if distance(other) <= distance(row) {
                row = other;
            }
        }
        let x = position.x - row.indent;
        let is_in_row = position.y >= row.y && position.y < row.y + row.height;
        let words = Strip::of(&row.segments);
        let (blanks_before, parts) = if self.is_rtl {
            (row.blanks.sides.len(), [&row.blanks, &words])
        } else {
            (0, [&words, &row.blanks])
        };
        let sides: Vec<_> = parts.iter().flat_map(|it| &it.sides).collect();
        let characters: Vec<_> = parts.iter().flat_map(|it| &it.characters).collect();
        // The first character that ends behind the pointer, which can be in the room before it.
        let near = sides.iter().position(|it| x < it.1);
        let near = near.unwrap_or(sides.len().saturating_sub(1));
        let side = sides.get(near);
        let is_over = side.is_some_and(|(left, right)| is_in_row && x >= *left && x < *right);
        let is_right_half = side.is_some_and(|(left, right)| x - *left > *right - x);
        let edge = characters.get(near).and_then(|character| {
            let words = &words.characters;
            let ix = near.checked_sub(blanks_before);
            let Some(ix) = ix.filter(|ix| *ix < words.len()) else {
                return Some(edge_of(character, is_right_half));
            };
            let beside = if is_right_half {
                words.get(ix + 1)
            } else {
                ix.checked_sub(1).map(|ix| &words[ix])
            };
            let ends_words = beside.is_none_or(|it| it.level < character.level);
            let blank = row.blanks.characters.first();
            if ends_words && blank.is_some_and(|blank| continues(words, character, blank)) {
                return Some(edge_of(character, is_right_half));
            }
            caret(words, ix + usize::from(is_right_half), self.is_rtl)
        });
        let edge = edge.unwrap_or(row.range.start);
        let wraps = self.rows.iter().any(|it| it.range.start == row.range.end);
        let place = TextPlace {
            edge,
            under: is_over.then(|| characters[near].range.start),
            ends_row: wraps && edge == row.range.end && !row.range.is_empty(),
        };
        Some(place)
    }

    /// The ends of what a drag between two places selects, as [`DrawnText::dragged`] says.
    ///
    /// [`DrawnText::dragged`]: super::DrawnText::dragged
    pub(super) fn dragged(&self, anchor: usize, head: usize) -> (usize, usize) {
        let has = |row: &Row, at| row.range.start <= at && at <= row.range.end;
        let row = self.rows.iter().find(|it| has(it, anchor) && has(it, head));
        row.map_or((anchor, head), |row| {
            let words = Strip::of(&row.segments).characters;
            let blank = row.blanks.characters.first();
            dragged(&words, blank, (anchor, head), self.is_rtl)
        })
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
            let shown = || {
                row.segments
                    .iter()
                    .filter_map(|it| Some((it.range.clone()?, it)))
            };
            let words_end = shown().map(|(range, _)| range.end).max();
            let words_end = words_end.unwrap_or(row.range.start);
            let is_cut = row.segments.iter().any(|it| it.range.is_none());
            let extents = row.segments.iter().filter_map(|it| it.extent(&part));
            let mut extents: Vec<_> = extents.collect();
            if !is_cut && (breaks_line || part.end > words_end) {
                // The spaces and the break are after the words, which is on their left in a
                // paragraph from right to left.
                let blanks = |at: usize| {
                    let blanks = words_end..at.max(words_end);
                    width_of(&source.shape_behind(row.width, blanks, false, window))
                };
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
            let words = row.painted().filter_map(|it| Some((it.range.clone()?, it)));
            let words = words.map(|(range, segment)| {
                let (text, layout) = (segment.line.text.clone(), Arc::clone(&segment.line));
                let line = source.styled(text, range.start, layout, Some(color), window);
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
            let segments = row.painted();
            segments.map(|it| (row.baseline_of(it), &it.line))
        })
    }
}

impl Row {
    /// Its words and the blanks at which it wraps.
    fn drawn(&self) -> impl Iterator<Item = &Segment> {
        self.segments.iter().chain(&self.hanging)
    }

    /// The same without the tabs at which it wraps, under which a browser draws no line.
    fn painted(&self) -> impl Iterator<Item = &Segment> {
        let blanks = self.hanging.iter().filter(|it| !it.is_gap);
        self.segments.iter().chain(blanks)
    }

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
        is_whole(self.block.line_height) && level.all(|run| is_whole(run.line_height))
    }

    fn run_at(&self, offset: usize) -> &Run {
        self.runs
            .iter()
            .find(|run| run.range.contains(&offset))
            .unwrap_or(&self.runs[self.runs.len() - 1])
    }

    /// How many rows are shown in this height.
    fn most_rows(&self, height: Option<Pixels>, max_lines: Option<usize>) -> usize {
        let fitting =
            height.map(|it| ((it + HEIGHT_TOLERANCE) / self.block.line_height).max(1.) as usize);
        let most = fitting.into_iter().chain(max_lines).min();
        most.unwrap_or(usize::MAX)
    }

    /// Whether the text has room for one row only and no line break, so that it does not wrap.
    pub(super) fn is_one_row(&self, height: Option<Pixels>, max_lines: Option<usize>) -> bool {
        self.most_rows(height, max_lines) == 1 && !self.text.is_empty() && !self.text.contains('\n')
    }

    /// The same with one space for all the spaces, tabs and `\r` that follow each other, and with
    /// none in front of the first word, or `None` if that is no different. Each byte keeps its
    /// place: those left out become a `\r`, which takes no room.
    fn with_blanks_joined(&self) -> Option<Self> {
        let mut is_after_blank = true;
        let words = self.trim_end(0..self.text.len());
        let joined = self.text[words.clone()].chars().map(|it| {
            let is_blank = matches!(it, ' ' | '\t' | '\r');
            let is_left_out = is_blank && is_after_blank;
            is_after_blank = is_blank;
            match (is_blank, is_left_out) {
                (_, true) => '\r',
                (true, false) => ' ',
                (false, false) => it,
            }
        });
        let mut text: String = joined.collect();
        if text == self.text[words.clone()] {
            return None;
        }
        text.push_str(&self.text[words.end..]);
        Some(Self {
            // The blanks left out are no ends of a paragraph.
            order: Order::of(&self.text.replace(['\t', '\r'], " "), self.order.is_rtl),
            text: text.into(),
            joined: self.joined.clone(),
            runs: self.runs.clone(),
            block: self.block.clone(),
            marks: self.marks.clone(),
            longest_word: OnceCell::new(),
        })
    }

    fn trim_end(&self, range: Range<usize>) -> Range<usize> {
        let words = without_hanging_blanks(&self.text[range.clone()]);
        range.start..range.start + words.len()
    }

    /// Shapes a range without line breaks, one segment for each change of font size
    /// or height. If a row ends behind it, it shows the soft hyphen there.
    fn shape(&self, range: Range<usize>, ends_row: bool, window: &Window) -> Vec<Segment> {
        self.shape_behind(px(0.), range, ends_row, window)
    }

    /// The same for a range that is `offset` behind the start of its row, which counts for tabs.
    fn shape_behind(
        &self,
        offset: Pixels,
        range: Range<usize>,
        ends_row: bool,
        window: &Window,
    ) -> Vec<Segment> {
        let mut segments = Vec::new();
        let mut has_gaps = false;
        let mut push = |text: &str, range, first: &Run, styles: &[TextRun], level, kind| {
            let text = SharedString::from(text.to_owned());
            let mut segment = shape_segment(
                text,
                Some(range),
                first,
                styles,
                px(0.),
                &self.joined,
                window,
            );
            segment.level = level;
            segment.is_rtl = kind == PieceKind::RightToLeft;
            segment.is_gap = kind == PieceKind::Gap;
            segments.push(segment);
        };
        // GPUI finds the colours of a line from left to right, so from right to left each style is
        // a line.
        let starts: Vec<_> = self.runs.iter().map(|run| run.range.start).collect();
        let mut pieces = self.order.pieces(&self.text, range.clone(), &starts);
        if ends_row && self.text[range.clone()].ends_with(SOFT_HYPHEN) {
            show_hyphen(&mut pieces, range.end);
        }
        for piece in pieces {
            let style = |run: &Run, len| TextRun {
                len,
                ..run.style.clone()
            };
            if piece.kind != PieceKind::LeftToRight {
                let run = self.run_at(piece.range.start);
                let text = match piece.kind {
                    PieceKind::Mark(mark) => mark.to_string(),
                    PieceKind::Gap => {
                        has_gaps = true;
                        " ".to_owned()
                    }
                    _ => self.text[piece.range.clone()].to_owned(),
                };
                let styles = [style(run, text.len())];
                push(&text, piece.range, run, &styles, piece.level, piece.kind);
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
                push(text, part, first, &styles, piece.level, piece.kind);
            }
        }
        if has_gaps {
            self.set_gaps(offset, &mut segments, window);
        }
        let mut x = px(0.);
        for segment in &mut segments {
            segment.x = x;
            x += segment.line.width();
        }
        segments
    }

    /// Makes each tab and each `\r` as wide as in a browser. A `\r` takes no room. For the tabs
    /// there is a stop every eight spaces of the paragraph with their letter spacing, counted from
    /// the start of the row. One closer than half a space is left out.
    fn set_gaps(&self, offset: Pixels, segments: &mut [Segment], window: &Window) {
        let mut in_text: Vec<_> = segments.iter_mut().collect();
        in_text.sort_by_key(|it| it.range.as_ref().map(|range| range.start));
        let space = self.space_width(&self.block, window);
        let step = (space + self.block.letter_spacing) * 8.;
        let mut before = offset;
        for segment in in_text {
            let source = segment.range.clone().map(|it| &self.text[it]);
            if matches!(source, Some("\t" | "\r")) {
                let mut width = px(0.);
                if source == Some("\t") && step > px(0.) {
                    width = step - before % step;
                    if width < space / 2. {
                        width += step;
                    }
                }
                let glyphs: &Arc<LineLayout> = &segment.line;
                let layout = LineLayout {
                    width,
                    font_size: glyphs.font_size,
                    ascent: glyphs.ascent,
                    descent: glyphs.descent,
                    runs: glyphs.runs.clone(),
                    len: glyphs.len,
                };
                *segment.line = Arc::new(layout);
            }
            before += segment.line.width();
        }
    }

    /// The blanks at which a row wraps, beside words that are `width` wide.
    fn blanks_after(
        &self,
        row: &BrokenRow,
        width: Pixels,
        window: &Window,
    ) -> (Strip, Vec<Segment>) {
        let range = row.words.end..row.range.end;
        if range.is_empty() {
            return Default::default();
        }
        let level = self.order.level_at(range.start);
        let mut segments = self.shape_behind(width, range, false, window);
        let room = width_of(&segments);
        let mut strip = Strip::of(&segments);
        if level.is_rtl() != self.order.is_rtl {
            strip.characters.reverse();
            strip.sides.reverse();
            for (left, right) in &mut strip.sides {
                (*left, *right) = (room - *right, room - *left);
            }
            for segment in &mut segments {
                segment.x = room - segment.x - segment.line.width();
            }
        }
        let start = if self.order.is_rtl { -room } else { width };
        for (left, right) in &mut strip.sides {
            *left += start;
            *right += start;
        }
        segments.iter_mut().for_each(|it| it.x += start);
        strip.characters.iter_mut().for_each(|it| it.level = level);
        (strip, segments)
    }

    /// As much of a row as leaves room for an ellipsis, and the ellipsis. Like a browser, it cuts
    /// the row as it is on the screen, and never the first letter.
    fn truncated(
        &self,
        mut row: Vec<Segment>,
        width: Option<Pixels>,
        window: &Window,
    ) -> Vec<Segment> {
        let run = &Run {
            letter_spacing: px(0.),
            ..self.block.clone()
        };
        let style = TextRun {
            len: ELLIPSIS.len(),
            ..run.style.clone()
        };
        let ellipsis = shape_segment(ELLIPSIS.into(), None, run, &[style], px(0.), &[], window);
        let limit = width.map(|width| width - ellipsis.line.width() + TOLERANCE);
        let is_rtl = self.order.is_rtl;
        if is_rtl {
            row.reverse();
        }
        let mut used = px(0.);
        let mut kept = Vec::new();
        for segment in row {
            let room = limit.map(|limit| limit - used);
            let whole = segment.line.width();
            if room.is_none_or(|room| whole <= room) {
                used += whole;
                kept.push(segment);
                continue;
            }
            let room = room.unwrap_or_default();
            kept.extend(self.cut(segment, room, kept.is_empty(), window));
            break;
        }
        kept.push(ellipsis);
        if is_rtl {
            kept.reverse();
        }
        let mut x = px(0.);
        for segment in &mut kept {
            segment.x = x;
            x += segment.line.width();
        }
        kept
    }

    /// The characters of a segment that fit into `room`, from where the paragraph starts. They
    /// keep their shapes, which can join them to the next one.
    fn cut(
        &self,
        segment: Segment,
        room: Pixels,
        keeps_one: bool,
        window: &Window,
    ) -> Option<Segment> {
        let is_rtl = self.order.is_rtl;
        let whole = segment.line.width();
        let strip = Strip::of(std::slice::from_ref(&segment));
        let sides = strip.sides.iter().map(|side| {
            if is_rtl {
                segment.x + whole - side.0
            } else {
                side.1 - segment.x
            }
        });
        let mut characters: Vec<_> = strip.characters.iter().zip(sides).collect();
        if is_rtl {
            characters.reverse();
        }
        let fitting = characters.iter().take_while(|it| it.1 <= room).count();
        characters.truncate(fitting.max(usize::from(keeps_one)));
        let width = characters.last()?.1;
        let start = characters.iter().map(|it| it.0.range.start).min()?;
        let end = characters.iter().map(|it| it.0.range.end).max()?;
        if characters.len() == strip.characters.len() {
            return Some(segment);
        }

        let from = start - segment.range.as_ref()?.start;
        let part = from..from + (end - start);
        let moved = if is_rtl { whole - width } else { px(0.) };
        let placed: &Arc<LineLayout> = &segment.line;
        let runs = placed.runs.iter().map(|run| {
            let glyphs = run.glyphs.iter().filter(|it| part.contains(&it.index));
            let glyphs = glyphs.cloned().map(|mut glyph| {
                glyph.index -= from;
                glyph.position.x -= moved;
                glyph
            });
            ShapedRun {
                font_id: run.font_id,
                glyphs: glyphs.collect(),
            }
        });
        let layout = LineLayout {
            font_size: placed.font_size,
            width,
            ascent: placed.ascent,
            descent: placed.descent,
            runs: runs.collect(),
            len: part.len(),
        };
        let text = SharedString::from(segment.line.text[part].to_owned());
        let line = self.styled(text, start, Arc::new(layout), None, window);
        Some(Segment {
            range: Some(start..end),
            line,
            ..segment
        })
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
        let shown = segments
            .iter()
            .filter_map(|it| Some((it.range.clone()?, it)));
        let shown: Vec<_> = shown.collect();
        let words_end = shown.iter().map(|(range, _)| range.end).max();
        let words_end = words_end.unwrap_or(row.start);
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
                let blanks = words_end..covered.end;
                let blanks = self.shape_behind(width_of(segments), blanks, false, window);
                let blanks = width_of(&blanks);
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

    /// Text of the source from `start` on with its letters at the places of `layout`. GPUI shapes
    /// text anew where its colour changes, which would move them.
    fn styled(
        &self,
        text: SharedString,
        start: usize,
        layout: Arc<LineLayout>,
        color: Option<Hsla>,
        window: &Window,
    ) -> ShapedLine {
        let covered = start..start + text.len();
        let styles = self.runs.iter().filter_map(|run| {
            let len = overlap(&run.range, &covered)?.len();
            let style = TextRun {
                len,
                color: color.unwrap_or(run.style.color),
                ..run.style.clone()
            };
            Some(style)
        });
        let styles: Vec<_> = styles.collect();
        let size = layout.font_size;
        let mut line = window.text_system().shape_line(text, size, &styles, None);
        *line = layout;
        line
    }

    /// How wide a selected line break is shown, which is as wide as a space.
    fn line_break_width(&self, at: usize, window: &Window) -> Pixels {
        let run = self.run_at(at);
        (self.space_width(run, window) + run.letter_spacing).max(px(0.))
    }

    /// How wide a space is without letter spacing.
    fn space_width(&self, run: &Run, window: &Window) -> Pixels {
        let style = TextRun {
            len: 1,
            ..run.style.clone()
        };
        let fonts = window.text_system();
        let line = fonts.shape_line(" ".into(), run.font_size, &[style], None);
        line.width()
    }

    fn width(&self, range: Range<usize>, window: &Window) -> Pixels {
        width_of(&self.shape(range, false, window))
    }

    /// How wide the words are in a row of their own.
    fn row_width(&self, words: Range<usize>, window: &Window) -> Pixels {
        width_of(&self.shape(words, true, window))
    }

    /// How wide the widest part is that only a narrower room breaks.
    pub(super) fn longest_word(&self, window: &Window) -> Pixels {
        *self.longest_word.get_or_init(|| {
            let mut longest = px(0.);
            let mut start = 0;
            for line in self.text.split('\n') {
                let mut word = start;
                let ends = break_points(line).into_iter().chain([line.len()]);
                for end in ends.map(|end| start + end) {
                    longest = longest.max(self.row_width(self.trim_end(word..end), window));
                    word = end;
                }
                start += line.len() + 1;
            }
            longest
        })
    }

    /// The whole text in one row.
    fn whole_row(&self, window: &Window) -> BrokenRow {
        let words = self.trim_end(0..self.text.len());
        BrokenRow {
            width: self.width(words.clone(), window),
            range: words.clone(),
            words,
            ends_line: true,
        }
    }

    /// The last row of a line. As in a browser, the blanks at its end count if they fit.
    fn last_row(&self, range: Range<usize>, limit: Option<Pixels>, window: &Window) -> BrokenRow {
        let row = |words: Range<usize>| BrokenRow {
            width: self.width(words.clone(), window),
            range: range.clone(),
            words,
            ends_line: true,
        };
        let whole = row(range.clone());
        if limit.is_none_or(|limit| whole.width <= limit) {
            return whole;
        }
        row(self.trim_end(range.clone()))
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
        let fits = |range, ends_row| {
            let words = self.trim_end(range);
            limit.is_none_or(|limit| width_of(&self.shape(words, ends_row, window)) <= limit)
        };
        let mut row = line.start;
        let ends = if fits(line.clone(), false) {
            Vec::new()
        } else {
            break_points(&self.text[line.clone()])
        };
        let ends = ends.into_iter().map(|end| line.start + end);
        let ends: Vec<_> = ends.chain([line.end]).collect();
        let mut push = |range: Range<usize>, words: Range<usize>| {
            rows.push(BrokenRow {
                width: self.row_width(words.clone(), window),
                range,
                words,
                ends_line: false,
            });
        };
        let mut next = 0;
        let mut guess = 1;
        loop {
            // With its hyphen a part of a word can be too wide where the whole word is not.
            let fitting = |row: usize, guess: usize| {
                let near = &ends[next..];
                let count = count_while(near, guess, |end| fits(row..*end, false));
                let mut near = near[..count].iter();
                near.rposition(|end| *end == line.end || fits(row..*end, true))
            };
            let mut last = fitting(row, guess);
            if last.is_none() {
                // A word wider than the row breaks anywhere.
                let word = self.trim_end(row..ends[next]);
                let is_hyphenated = self.text[word.clone()].ends_with(SOFT_HYPHEN);
                let letters = self.text[word.clone()].grapheme_indices(true);
                let letters = letters.map(|(ix, letter)| word.start + ix + letter.len());
                let letters: Vec<_> = letters.collect();
                let mut letters = &letters[..];
                let mut in_row = 1;
                loop {
                    let has_room = |end: &usize| {
                        let is_at_hyphen =
                            is_hyphenated && end + SOFT_HYPHEN.len_utf8() == word.end;
                        fits(row..if is_at_hyphen { word.end } else { *end }, true)
                    };
                    in_row = count_while(letters, in_row, has_room).max(1);
                    if in_row >= letters.len() {
                        break;
                    }
                    let end = letters[in_row - 1];
                    push(row..end, row..end);
                    row = end;
                    letters = &letters[in_row..];
                }
                last = fitting(row, 1);
            }
            let ix = last.unwrap_or(0);
            let end = ends[next + ix];
            if end == line.end {
                break;
            }
            push(row..end, self.trim_end(row..end));
            row = end;
            next += ix + 1;
            guess = ix + 1;
        }
        rows.push(self.last_row(row..line.end, limit, window));
    }
}

fn shape_segment(
    text: SharedString,
    range: Option<Range<usize>>,
    run: &Run,
    styles: &[TextRun],
    x: Pixels,
    joined: &[Range<usize>],
    window: &Window,
) -> Segment {
    let mut line = window
        .text_system()
        .shape_line(text, run.font_size, styles, None);
    if run.letter_spacing != px(0.) {
        let start = range.as_ref().map_or(0, |it| it.start);
        let is_joined = |at| is_in(joined, start + at);
        let spaced = spaced(&line, &line.text, run.letter_spacing, is_joined);
        *line = Arc::new(spaced);
    }
    let letters = Letters::of(&run.style.font, run.font_size, window);
    Segment {
        x,
        range,
        is_rtl: false,
        is_gap: false,
        level: Level::ltr(),
        line_height: run.line_height,
        letters,
        baseline: letters.baseline(run.line_height, window),
        raise: run.raise,
        line,
    }
}

/// GPUI has no letter spacing, so the glyphs are moved after they are shaped. Those
/// of one character, such as a letter and its accent, stay together. `is_joined` tells which bytes
/// of the text get no room after them.
pub(crate) fn spaced(
    line: &LineLayout,
    text: &str,
    spacing: Pixels,
    is_joined: impl Fn(usize) -> bool,
) -> LineLayout {
    let starts: Vec<usize> = text.grapheme_indices(true).map(|it| it.0).collect();
    let character = |glyph: &ShapedGlyph| starts.partition_point(|it| *it <= glyph.index);
    let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
    let mut places: Vec<_> = glyphs.map(|it| (it.position.x, character(it))).collect();
    // From left to right, which is not the order of the text in every script.
    places.sort_by_key(|it| it.0);
    let mut moves = HashMap::new();
    let mut count = 0;
    for (_, character) in places {
        moves.entry(character).or_insert_with(|| {
            let moved = spacing * count as f32;
            let start = character.checked_sub(1).map(|ix| starts[ix]);
            count += usize::from(!start.is_some_and(&is_joined));
            moved
        });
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
        width: (line.width + spacing * count as f32).max(px(0.)),
        ascent: line.ascent,
        descent: line.descent,
        runs: runs.collect(),
        len: line.len,
    }
}

/// How many items come before the first that fails, if all after that one fail too. It is quick
/// if the answer is near `guess`.
fn count_while<T>(items: &[T], guess: usize, passes: impl Fn(&T) -> bool) -> usize {
    let (mut least, mut most) = (0, items.len());
    let mut count = guess;
    let mut step = 1;
    while least < most {
        count = count.clamp(least + 1, most);
        if passes(&items[count - 1]) {
            least = count;
        } else {
            most = count - 1;
        }
        count = if most == items.len() {
            least + step
        } else if least == 0 {
            most.saturating_sub(step)
        } else {
            (least + most).div_ceil(2)
        };
        step *= 2;
    }
    least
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn the_end_of_a_row_is_found_in_a_few_steps() {
        let items: Vec<_> = (1..=1000).collect();
        for count in [0, 1, 9, 10, 11, 500, 999, 1000] {
            for guess in [0, 1, 10, 1000, 5000] {
                let asked = Cell::new(0);
                let found = count_while(&items, guess, |it| {
                    asked.set(asked.get() + 1);
                    *it <= count
                });
                assert_eq!(found, count, "from {guess}");
                let far = guess.clamp(1, 1000).abs_diff(count).max(1).ilog2();
                assert!(asked.get() <= 2 * far + 4, "{} for {count}", asked.get());
            }
        }
        assert_eq!(count_while(&[], 1, |_: &usize| true), 0);
    }
}
