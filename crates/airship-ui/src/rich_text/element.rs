use std::{
    cell::{OnceCell, RefCell},
    ops::Range,
    rc::Rc,
};

use gpui::{
    AlignSelf, App, AvailableSpace, Bounds, ContentMask, CursorStyle, DispatchPhase, Display,
    Element, ElementId, Entity, FlexDirection, FontStyle, FontWeight, GlobalElementId, Hitbox,
    HitboxBehavior, Hsla, InspectorElementId, LayoutId, Length, MouseMoveEvent, Pixels, Point,
    Position, ShapedLine, SharedString, Size, StrikethroughStyle, Style, TextAlign, TextStyle,
    UnderlineStyle, Window, fill, point, px, relative, size,
};

use super::{
    LinkPress, SpanStyle, TextSpan,
    bidi::Order,
    layout::{Flow, Mark, Run, Source, TextPlace},
    placement,
};
use crate::{focus_ring::FocusRing, font_features};

/// Where the words of a [`RichText`](super::RichText) were last drawn. All positions are in
/// the window. Before the text is drawn it finds nothing.
#[derive(Clone, Default)]
pub struct DrawnText(Rc<RefCell<Option<Painted>>>);

struct Painted {
    flow: Flow,
    source: Rc<Source>,
    /// The top left of the text, which can be at a part of a device pixel.
    origin: Point<Pixels>,
    visible: Bounds<Pixels>,
}

/// Selected text and how it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSelection {
    /// In bytes of the text of all spans together.
    pub range: Range<usize>,
    pub background: Hsla,
    pub color: Hsla,
}

impl DrawnText {
    /// The place in the text that is nearest to `position`, wherever that is.
    pub fn place_at(&self, position: Point<Pixels>) -> Option<TextPlace> {
        let drawn = self.0.borrow();
        let drawn = drawn.as_ref()?;
        drawn.flow.place_at(position - drawn.origin)
    }

    /// The part of the text's box that nothing around it cuts off.
    pub fn visible_bounds(&self) -> Option<Bounds<Pixels>> {
        Some(self.0.borrow().as_ref()?.visible)
    }

    pub fn is_on_link(&self, position: Point<Pixels>) -> bool {
        self.link_at(position).is_some()
    }

    pub(super) fn link_at(&self, position: Point<Pixels>) -> Option<usize> {
        let drawn = self.0.borrow();
        let drawn = drawn.as_ref()?;
        drawn.flow.link_at(&drawn.source, position - drawn.origin)
    }

    /// The smallest rectangle around the words of a link, in the window.
    pub(super) fn link_bounds(&self, link: usize) -> Option<Bounds<Pixels>> {
        let drawn = self.0.borrow();
        let Painted {
            flow,
            source,
            origin,
            ..
        } = drawn.as_ref()?;
        let parts = flow.link_bounds(source).into_iter();
        let parts = parts.filter(|part| part.0 == link).map(|part| part.1);
        Some(parts.reduce(|a, b| a.union(&b))? + *origin)
    }
}

pub(super) struct RichTextElement {
    pub(super) drawn: DrawnText,
    /// The text of all spans together.
    pub(super) text: SharedString,
    /// Every span with the index of its link.
    pub(super) spans: Vec<(TextSpan, Option<usize>)>,
    pub(super) max_lines: Option<usize>,
    pub(super) fills_height: bool,
    pub(super) letter_spacing: Pixels,
    /// Whether the paragraph runs from right to left.
    pub(super) is_rtl: bool,
    /// The press on a link, if links can be clicked.
    pub(super) link_press: Option<Entity<Option<LinkPress>>>,
    pub(super) selection: Option<TextSelection>,
    /// How far the words are above their place in the layout.
    pub(super) raised: Pixels,
    /// The link with the keyboard focus, and its ring.
    pub(super) focused_link: Option<(usize, FocusRing)>,
}

impl RichTextElement {
    fn source(&self, window: &Window) -> Source {
        let mut base = window.text_style();
        let spacing = self.letter_spacing;
        base.font_features = font_features(&base.font_features, spacing);
        let mut end = 0;
        let mut runs: Vec<_> = self
            .spans
            .iter()
            .map(|(span, link)| {
                let start = end;
                end += span.text.len();
                run(&base, &span.style, spacing, start..end, *link, window)
            })
            .collect();
        let plain = run(&base, &SpanStyle::default(), spacing, 0..0, None, window);
        let line_height = plain.line_height;
        let baseline = plain.baseline(window);
        if runs.is_empty() {
            runs.push(plain);
        }
        Source {
            text: self.text.clone(),
            order: Order::of(&self.text, self.is_rtl),
            runs,
            marks: self.marks(base.background_color),
            line_height,
            baseline,
            longest_word: OnceCell::new(),
        }
    }

    /// The highlights, those of neighbouring spans joined.
    fn marks(&self, background: Option<Hsla>) -> Vec<(Range<usize>, Mark)> {
        let mut marks: Vec<(Range<usize>, Mark)> = Vec::new();
        let mut end = 0;
        for (span, _) in &self.spans {
            let start = end;
            end += span.text.len();
            let Some(color) = span.style.highlight.or(background) else {
                continue;
            };
            let radius = span.style.highlight_radius;
            let mark = Mark { color, radius };
            match marks.last_mut() {
                Some((range, last)) if range.end == start && *last == mark => range.end = end,
                _ => marks.push((start..end, mark)),
            }
        }
        marks
    }
}

fn run(
    base: &TextStyle,
    span: &SpanStyle,
    letter_spacing: Pixels,
    range: Range<usize>,
    link: Option<usize>,
    window: &Window,
) -> Run {
    let mut style = base.clone();
    if span.bold {
        style.font_weight = FontWeight::BOLD;
    }
    if span.italic {
        style.font_style = FontStyle::Italic;
    }
    if let Some(color) = span.color {
        style.color = color;
    }
    if let Some(family) = &span.font_family {
        style.font_family = family.clone();
    }
    if let Some(size) = span.size {
        style.font_size = size.into();
    }
    // Painted as a mark.
    style.background_color = None;
    if span.underline {
        style.underline = Some(UnderlineStyle {
            thickness: px(1.),
            ..Default::default()
        });
    }
    if span.strikethrough {
        style.strikethrough = Some(StrikethroughStyle {
            thickness: px(1.),
            ..Default::default()
        });
    }
    let rem = window.rem_size();
    let scale = window.scale_factor();
    let line_height = style.line_height.to_pixels(style.font_size, rem);
    Run {
        style: style.to_run(range.len()),
        range,
        font_size: style.font_size.to_pixels(rem),
        line_height: px(placement::sixty_fourths(line_height.as_f32() * scale) / scale),
        raise: span.raise,
        letter_spacing,
        link,
    }
}

/// How large a text is at each width that the layout engine asks for. It asks for the same few
/// widths again and again, and each answer takes breaking and shaping the whole text.
struct Extents {
    source: Rc<Source>,
    max_lines: Option<usize>,
    found: RefCell<Vec<(Option<Pixels>, Size<Pixels>)>>,
    /// Every width the text was given, the last one at the end.
    given: RefCell<Vec<Pixels>>,
}

impl Extents {
    /// The width that the text may take, if there is a limit.
    fn room(
        &self,
        known: Option<Pixels>,
        available: AvailableSpace,
        window: &Window,
    ) -> Option<Pixels> {
        known.or(match available {
            AvailableSpace::Definite(width) => Some(width),
            AvailableSpace::MinContent => Some(self.source.longest_word(window)),
            AvailableSpace::MaxContent => None,
        })
    }

    /// The part of a device pixel that is left of the width of the text without a limit.
    fn rest_of_width(&self, window: &Window) -> f32 {
        let width = self.at(None, window).width.as_f32() * window.scale_factor();
        ((width * 64. - 0.01).ceil() / 64.).max(0.).fract()
    }

    /// The width that the box was rounded from.
    fn exact(&self, rounded: Pixels, window: &Window) -> Pixels {
        let pixel = 1.001 / window.scale_factor();
        let given = self.given.borrow();
        let near = |width: &&Pixels| (**width - rounded).abs().as_f32() < pixel;
        given.iter().rev().find(near).copied().unwrap_or(rounded)
    }

    fn at(&self, width: Option<Pixels>, window: &Window) -> Size<Pixels> {
        let mut found = self.found.borrow_mut();
        let known = found.iter().find(|(limit, extent)| {
            // The rows stay the same down to the width of the widest one, but how a text is
            // cut after its last line depends on the width.
            let is_below = width.is_some_and(|it| limit.is_none_or(|limit| it < limit));
            let fits = width.is_some_and(|it| it >= extent.width);
            *limit == width || self.max_lines.is_none() && is_below && fits
        });
        if let Some((_, extent)) = known {
            return *extent;
        }
        let extent = Flow::new(&self.source, size(width, None), self.max_lines, window).size();
        found.push((width, extent));
        extent
    }

    /// The height in whole device pixels, and the sixty-fourths of one that are left.
    fn height(&self, width: Option<Pixels>, window: &Window) -> (u32, u32) {
        let height = self.at(width, window).height.as_f32() * window.scale_factor();
        let parts = (height * 64.).round() as u32;
        (parts / 64, parts % 64)
    }
}

/// The words of a text, in a row with a box as wide as the part of a device pixel that is left of
/// their width. GPUI rounds as [`request_rest`] says.
fn request_words(
    extents: Rc<Extents>,
    fills_height: bool,
    window: &mut Window,
    cx: &mut App,
) -> LayoutId {
    let full = if fills_height {
        relative(1.).into()
    } else {
        Length::Auto
    };
    let mut words = Style {
        flex_grow: 1.,
        ..Default::default()
    };
    words.min_size.width = px(0.).into();
    words.size.height = full;
    let mut row = Style {
        display: Display::Flex,
        ..Default::default()
    };
    row.size.height = full;

    let rest = extents.rest_of_width(window);
    let measure = move |known: Size<Option<Pixels>>,
                        available: Size<AvailableSpace>,
                        window: &mut Window,
                        _: &mut App| {
        let scale = window.scale_factor();
        let with_rest = |it: Pixels| it + px(rest / scale);
        let across = match available.width {
            AvailableSpace::Definite(it) => AvailableSpace::Definite(with_rest(it)),
            it => it,
        };
        let room = extents.room(known.width.map(with_rest), across, window);
        let (content, height) = if fills_height {
            let area = size(room, known.height);
            let content = Flow::new(&extents.source, area, extents.max_lines, window).size();
            // GPUI rounds up, and a sum of many fractions of a pixel is a little too large.
            (content.width, (content.height - px(0.01)).max(px(0.)))
        } else {
            let (whole, _) = extents.height(room, window);
            (extents.at(room, window).width, device_pixels(whole, window))
        };
        extents.given.borrow_mut().push(room.unwrap_or(content));
        let whole = (content.as_f32() * scale - rest - 0.01).ceil().max(0.) as u32;
        size(
            known.width.unwrap_or(device_pixels(whole, window)),
            known.height.unwrap_or(height),
        )
    };
    let mut parts = vec![window.request_measured_layout(words, measure)];
    if rest > 0. {
        let pixel = px(1. / window.scale_factor());
        let mut style = Style {
            aspect_ratio: Some(rest),
            align_self: Some(AlignSelf::Start),
            flex_shrink: 0.,
            ..Default::default()
        };
        style.size.height = pixel.into();
        style.margin.bottom = (-pixel).into();
        parts.push(window.request_layout(style, [], cx));
    }
    window.request_layout(row, parts, cx)
}

/// A length that GPUI makes `count` device pixels of. It rounds up, and three times a pixel at a
/// scale of 1.75 is a little more than three.
fn device_pixels(count: u32, window: &Window) -> Pixels {
    px((count as f32 - 0.5).max(0.) / window.scale_factor())
}

/// A box as high as the part of a device pixel that is left of the height of a text.
///
/// GPUI rounds each length that it measures or is given up or to the nearest device pixel, but
/// not a height that follows from `aspect_ratio`. So this box is a device pixel wide for each
/// sixty-fourth. The layout engine applies the ratio to the children of a block only, hence the
/// parent.
fn request_rest(extents: Rc<Extents>, window: &mut Window, cx: &mut App) -> LayoutId {
    let widest = px(64. / window.scale_factor());
    let style = Style {
        aspect_ratio: Some(64.),
        ..Default::default()
    };
    let rest = window.request_measured_layout(style, move |known, available, window, _| {
        // The margin of the parent gives this box more room than the text has.
        let without_margin = |it: Pixels| (it - widest).max(px(0.));
        let available = match available.width {
            AvailableSpace::Definite(it) => AvailableSpace::Definite(without_margin(it)),
            it => it,
        };
        let width = extents.room(known.width.map(without_margin), available, window);
        let (_, rest) = extents.height(width, window);
        size(device_pixels(rest, window), px(0.))
    });
    let mut parent = Style {
        align_self: Some(AlignSelf::Start),
        flex_shrink: 0.,
        ..Default::default()
    };
    // A text without words stays without a width.
    parent.margin.right = (-widest).into();
    window.request_layout(parent, [rest], cx)
}

/// A place in the box of a text, where the words are the same however wide or high they are.
///
/// GPUI tells where a box is in whole device pixels. The words of a browser start at the part of
/// a pixel where the layout puts them. This box is a device pixel wide and high, and the probes in
/// it are moved by parts of that, so their rounding tells where the place is.
pub(crate) struct Anchor {
    /// In parts of the box of the text.
    at: Point<f32>,
    pub pixel: LayoutId,
    probes: [LayoutId; 5],
}

impl Anchor {
    pub fn request(at: Point<f32>, window: &mut Window, cx: &mut App) -> Self {
        let inside = |at: Point<f32>, size| {
            let mut style = Style {
                position: Position::Absolute,
                size,
                ..Default::default()
            };
            style.inset.left = relative(at.x).into();
            style.inset.top = relative(at.y).into();
            style
        };
        // Both edges of a box are rounded, so each box does for two probes.
        let probes = [0, 1, 2, 3, 4].map(|ix| {
            let [near, far] = [ix, ix + 5].map(|ix| placement::PROBES[ix]);
            let side = relative(far - near).into();
            window.request_layout(inside(point(near, near), size(side, side)), [], cx)
        });
        let pixel = px(1. / window.scale_factor()).into();
        let pixel = window.request_layout(inside(at, size(pixel, pixel)), probes, cx);
        Self { at, pixel, probes }
    }

    /// The exact top left of the text whose rounded box is `bounds`.
    pub fn origin(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Point<Pixels> {
        let scale = window.scale_factor();
        let pixel = window.layout_bounds(self.pixel).origin;
        let probes = self.probes.map(|probe| window.layout_bounds(probe));
        let along = |axis: fn(Point<Pixels>) -> Pixels| {
            let at = |place| axis(place).as_f32() * scale;
            let [a, b, c, d, e] = probes.map(|probe| at(probe.origin));
            let [f, g, h, i, j] = probes.map(|probe| at(probe.bottom_right()));
            let off = placement::off_by(at(pixel), [a, b, c, d, e, f, g, h, i, j]);
            axis(pixel) + px(off / scale)
        };
        let Size { width, height } = bounds.size;
        let before = point(width * self.at.x, height * self.at.y);
        point(along(|it| it.x), along(|it| it.y)) - before
    }
}

pub(super) struct Requested {
    extents: Rc<Extents>,
    anchor: Anchor,
}

impl Element for RichTextElement {
    type RequestLayoutState = Requested;
    type PrepaintState = Vec<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Requested) {
        let source = Rc::new(self.source(window));
        let extents = Rc::new(Extents {
            source: source.clone(),
            max_lines: self.max_lines,
            found: RefCell::default(),
            given: RefCell::default(),
        });
        let mut style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            ..Default::default()
        };
        if self.fills_height {
            style.size.height = relative(1.).into();
        }
        let words = request_words(extents.clone(), self.fills_height, window, cx);
        let mut parts = vec![words];
        if !self.fills_height && !source.has_whole_rows(window) {
            parts.push(request_rest(extents.clone(), window, cx));
        }
        let across = match window.text_style().text_align {
            TextAlign::Left => 0.,
            TextAlign::Center => 0.5,
            TextAlign::Right => 1.,
        };
        // Rows that do not fill the height are in the middle of it.
        let down = if self.fills_height { 0.5 } else { 0. };
        let anchor = Anchor::request(point(across, down), window, cx);
        parts.push(anchor.pixel);
        let layout = window.request_layout(style, parts, cx);
        (layout, Requested { extents, anchor })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        requested: &mut Requested,
        window: &mut Window,
        _: &mut App,
    ) -> Vec<Hitbox> {
        let source = &requested.extents.source;
        let Size { width, height } = bounds.size;
        let width = requested.extents.exact(width, window);
        let exact = Bounds::new(bounds.origin, size(width, height));
        let mut origin = requested.anchor.origin(exact, window);
        origin.y -= self.raised;
        let area = size(Some(width), self.fills_height.then_some(height));
        let mut flow = Flow::new(source, area, self.max_lines, window);
        flow.align(window.text_style().text_align, width);
        let hitboxes = if self.link_press.is_some() {
            flow.link_bounds(source)
                .into_iter()
                .map(|(_, link)| window.insert_hitbox(link + origin, HitboxBehavior::Normal))
                .collect()
        } else {
            Vec::new()
        };
        if let Some((focused, _)) = self.focused_link {
            let areas = flow.link_bounds(source).into_iter();
            let areas = areas.filter(|(link, _)| *link == focused);
            if let Some(link) = areas
                .map(|(_, area)| area)
                .reduce(|all, area| all.union(&area))
            {
                window.request_autoscroll(link + origin);
            }
        }
        *self.drawn.0.borrow_mut() = Some(Painted {
            flow,
            source: source.clone(),
            origin,
            visible: bounds.intersect(&window.content_mask().bounds),
        });
        hitboxes
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Requested,
        links: &mut Vec<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for link in links {
            window.set_cursor_style(CursorStyle::PointingHand, link);
        }
        let drawn = self.drawn.0.borrow();
        let Some(painted) = drawn.as_ref() else {
            return;
        };
        let (flow, source, origin) = (&painted.flow, &painted.source, painted.origin);
        for mark in flow.marks(origin) {
            window.paint_quad(mark);
        }
        let words = flow.segments();
        let words = words.map(|(at, line)| (origin + at, line));
        match &self.selection {
            Some(selection) => {
                let words: Vec<_> = words.collect();
                paint_selected(flow, source, selection, origin, &words, window, cx);
            }
            None => words.for_each(|it| paint_words(it, window, cx)),
        }
        if let Some(press) = self.link_press.clone() {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    press.update(cx, |press, _| {
                        if let Some(press) = press {
                            press.follow(event.position);
                        }
                    });
                }
            });
        }
        if let Some((focused, ring)) = self.focused_link {
            // The style sheets of browsers set the ring of a link off by a pixel.
            let gap = px(if ring == FocusRing::Auto { 1. } else { 0. });
            let areas = flow.letter_bounds(source).into_iter();
            let areas = areas.filter(|(link, _)| *link == focused).map(|(_, area)| {
                let area = area + origin;
                let near = area.origin.map(|it| it.round());
                let far = area.bottom_right().map(|it| it.round());
                Bounds::from_corners(near, far).dilate(gap)
            });
            ring.paint_around(&areas.collect::<Vec<_>>(), window);
        }
    }
}

/// Where the baseline of a line starts, and the line.
type Words<'a> = (Point<Pixels>, &'a ShapedLine);

fn paint_words((start, line): Words<'_>, window: &mut Window, cx: &mut App) {
    let scale = window.scale_factor();
    let baseline = px(placement::painted(start.y.as_f32() * scale) / scale);
    // In a row as high as this, GPUI puts the baseline at the ascent of the line.
    let height = line.ascent + line.descent;
    let origin = point(start.x, baseline - line.ascent);
    // A glyph that cannot be painted is skipped. The rest of the text still is.
    line.paint(origin, height, TextAlign::Left, None, window, cx)
        .ok();
}

/// Paints the words of a text at `origin`. The selected ones are cut out of the others, since
/// the colour behind them lets through what is under it.
fn paint_selected(
    flow: &Flow,
    source: &Source,
    selection: &TextSelection,
    origin: Point<Pixels>,
    words: &[Words<'_>],
    window: &mut Window,
    cx: &mut App,
) {
    let rows = flow.selected(source, &selection.range, selection.color, window);
    let all = window.content_mask().bounds;
    let within = |top: Pixels, bottom: Pixels, left: Pixels, right: Pixels| ContentMask {
        bounds: Bounds::from_corners(point(left, top), point(right.max(left), bottom.max(top))),
    };
    let mut top = all.top();
    for row in &rows {
        let areas: Vec<_> = row.areas.iter().map(|area| *area + origin).collect();
        let Some(area) = areas.first() else {
            continue;
        };
        let (row_top, row_bottom) = (area.top(), area.bottom());
        let mut others = vec![within(top, row_top, all.left(), all.right())];
        let mut left = all.left();
        for area in &areas {
            others.push(within(row_top, row_bottom, left, area.left()));
            left = area.right();
        }
        others.push(within(row_top, row_bottom, left, all.right()));
        for mask in others {
            window.with_content_mask(Some(mask), |window| {
                words.iter().for_each(|it| paint_words(*it, window, cx));
            });
        }
        for area in areas {
            window.paint_quad(fill(area, selection.background));
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                for (at, line) in &row.words {
                    paint_words((origin + *at, line), window, cx);
                }
            });
        }
        top = row_bottom;
    }
    let rest = within(top, all.bottom(), all.left(), all.right());
    window.with_content_mask(Some(rest), |window| {
        words.iter().for_each(|it| paint_words(*it, window, cx));
    });
}

#[cfg(test)]
mod tests {
    use gpui::{Empty, ParentElement, Styled, TestAppContext, div};

    use super::*;

    #[gpui::test]
    fn the_bounds_of_a_link_are_those_of_its_words(cx: &mut TestAppContext) {
        let spans = [
            ("see ", None),
            ("this", Some(0)),
            (" or ", None),
            ("that one", Some(1)),
        ];
        let drawn = DrawnText::default();
        let element = RichTextElement {
            drawn: drawn.clone(),
            text: spans.iter().map(|it| it.0).collect::<String>().into(),
            spans: spans
                .map(|(text, link)| (TextSpan::new(text, SpanStyle::default()), link))
                .into(),
            max_lines: None,
            fills_height: false,
            letter_spacing: px(0.),
            is_rtl: false,
            raised: px(0.),
            link_press: None,
            selection: None,
            focused_link: None,
        };
        // A character is 12 px wide, so the row breaks before "one".
        let text = div().w(px(200.)).text_size(px(20.)).line_height(px(20.));
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        cx.draw(point(px(5.), px(7.)), size(px(500.), px(500.)), |_, _| {
            text.child(element)
        });
        let area = |x, y, width, height| {
            Some(Bounds::new(
                point(px(x), px(y)),
                size(px(width), px(height)),
            ))
        };
        assert_eq!(drawn.link_bounds(0), area(53., 7., 48., 20.));
        assert_eq!(drawn.link_bounds(1), area(5., 7., 192., 40.));
        assert_eq!(drawn.link_bounds(2), None);
    }
}
