use std::{
    cell::{OnceCell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use gpui::{
    AlignSelf, App, AvailableSpace, Bounds, ContentMask, CursorStyle, DispatchPhase, Display,
    Element, ElementId, Entity, FlexDirection, FontStyle, GlobalElementId, Hitbox, HitboxBehavior,
    Hsla, InspectorElementId, LayoutId, Length, MouseButton, MouseDownEvent, MouseMoveEvent,
    Pixels, Point, Position, ShapedLine, SharedString, Size, StrikethroughStyle, Style, TextAlign,
    TextStyle, UnderlineStyle, Window, fill, point, px, relative, size,
};

use super::{
    LinkPress, SpanStyle, TextSpan,
    bidi::Order,
    joined::joined,
    layout::{Flow, Mark, Run, Source, TextPlace},
    placement, set_pressed,
};
use crate::{focus_ring::FocusRing, font_features};

/// Where the words of a [`RichText`](super::RichText) were last drawn. All positions are in
/// the window. Before the text is drawn it finds nothing.
#[derive(Clone, Default)]
pub struct DrawnText(Rc<RefCell<Option<Painted>>>);

struct Painted {
    flow: Rc<Flow>,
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

    /// The ends of what a browser selects when the mouse is dragged between two places of
    /// [`place_at`](Self::place_at). They are other ones where a drag begins or ends between words
    /// of two directions, which is one edge on the screen but two places in the text.
    pub fn dragged(&self, anchor: usize, head: usize) -> (usize, usize) {
        let drawn = self.0.borrow();
        let drawn = drawn.as_ref();
        drawn.map_or((anchor, head), |it| it.flow.dragged(anchor, head))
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
    /// Whether the middle of the element is where its place is exact.
    pub(super) is_in_middle: bool,
    /// The press on a link, if links can be clicked.
    pub(super) link_press: Option<Entity<Option<LinkPress>>>,
    pub(super) selection: Option<TextSelection>,
    /// How far the words are above their place in the layout.
    pub(super) raised: Pixels,
    /// The link with the keyboard focus, and its ring.
    pub(super) focused_link: Option<(usize, FocusRing)>,
    /// Whether the rows cut the ring.
    pub(super) cuts_ring: bool,
    pub(super) last_layout: LastLayout,
}

impl RichTextElement {
    /// The layout of the last frame if nothing that it depends on is different.
    fn layout(&self, window: &Window) -> Rc<Layout> {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let runs = [style.to_run(1)];
        let fonts = window.text_system();
        let setting = Setting {
            text: self.text.clone(),
            spans: self.spans.clone(),
            max_lines: self.max_lines,
            letter_spacing: self.letter_spacing,
            is_rtl: self.is_rtl,
            style,
            rem: window.rem_size(),
            scale: window.scale_factor(),
            fonts: fonts.shape_line("x".into(), font_size, &runs, None),
        };
        let mut last = self.last_layout.0.borrow_mut();
        if let Some(last) = last.as_ref().filter(|it| it.setting.is_same(&setting)) {
            return last.clone();
        }
        let layout = Rc::new(Layout {
            source: Rc::new(self.source(window)),
            setting,
            found: RefCell::default(),
            given: RefCell::default(),
            drawn: RefCell::default(),
        });
        *last = Some(layout.clone());
        layout
    }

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
        let block = run(&base, &SpanStyle::default(), spacing, 0..0, None, window);
        if runs.is_empty() {
            runs.push(block.clone());
        }
        Source {
            text: self.text.clone(),
            order: Order::of(&self.text, self.is_rtl),
            joined: if spacing == px(0.) {
                Vec::new()
            } else {
                joined(&self.text)
            },
            runs,
            block,
            marks: self.marks(base.background_color),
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
    if let Some(weight) = span.weight {
        style.font_weight = weight;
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

/// The layout of a text for its next frame.
#[derive(Clone, Default)]
pub(super) struct LastLayout(Rc<RefCell<Option<Rc<Layout>>>>);

/// All that the rows of a text depend on besides the room for them.
struct Setting {
    text: SharedString,
    spans: Vec<(TextSpan, Option<usize>)>,
    max_lines: Option<usize>,
    letter_spacing: Pixels,
    is_rtl: bool,
    style: TextStyle,
    rem: Pixels,
    scale: f32,
    /// GPUI shapes a line anew when a font was added, which any text can depend on.
    fonts: ShapedLine,
}

impl Setting {
    fn is_same(&self, other: &Self) -> bool {
        let parts = |it: &Self| (it.max_lines, it.letter_spacing, it.is_rtl, it.rem, it.scale);
        parts(self) == parts(other)
            && Arc::ptr_eq(&self.fonts, &other.fonts)
            && self.style == other.style
            && self.text == other.text
            && self.spans == other.spans
    }
}

/// The width and the height that a text may take, where they are known.
type Area = Size<Option<Pixels>>;

/// How a text is broken and shaped, which takes long for a long one.
struct Layout {
    setting: Setting,
    source: Rc<Source>,
    /// How large the text is at each width that the layout engine asked for. It asks for the same
    /// few widths again and again.
    found: RefCell<Vec<(Area, Size<Pixels>)>>,
    /// The widths the text was given, the last one at the end. They outlive a frame, since GPUI
    /// does not ask for a size that it still knows.
    given: RefCell<Vec<Pixels>>,
    drawn: RefCell<Option<(Area, Rc<Flow>)>>,
}

impl Layout {
    /// More sizes than the layout engine asks for in a frame.
    const MOST_FOUND: usize = 32;

    fn size_in(&self, area: Area, window: &Window) -> Size<Pixels> {
        let mut found = self.found.borrow_mut();
        let is_cut = self.setting.max_lines.is_some() || area.height.is_some();
        let known = found.iter().find(|(limit, extent)| {
            // The rows stay the same down to the width of the widest one, but how a text is
            // cut after its last line depends on the width.
            let is_below = area
                .width
                .is_some_and(|it| limit.width.is_none_or(|limit| it < limit));
            let fits = area.width.is_some_and(|it| it >= extent.width);
            *limit == area || !is_cut && limit.height.is_none() && is_below && fits
        });
        if let Some((_, extent)) = known {
            return *extent;
        }
        let extent = Flow::new(&self.source, area, self.setting.max_lines, window).size();
        if found.len() == Self::MOST_FOUND {
            found.clear();
        }
        found.push((area, extent));
        extent
    }

    /// The rows as they are drawn in a box of this size.
    fn flow(&self, width: Pixels, height: Option<Pixels>, window: &Window) -> Rc<Flow> {
        let area = size(Some(width), height);
        let mut drawn = self.drawn.borrow_mut();
        if let Some((_, flow)) = drawn.as_ref().filter(|it| it.0 == area) {
            return flow.clone();
        }
        let mut flow = Flow::new(&self.source, area, self.setting.max_lines, window);
        flow.align(self.setting.style.text_align, width);
        let flow = Rc::new(flow);
        *drawn = Some((area, flow.clone()));
        flow
    }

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
        let near = |width: &&Pixels| (**width - rounded).abs().as_f32() < pixel;
        let width = self.given.borrow().iter().rev().find(near).copied();
        width.inspect(|it| self.give(*it)).unwrap_or(rounded)
    }

    fn give(&self, width: Pixels) {
        let mut given = self.given.borrow_mut();
        given.retain(|it| *it != width);
        if given.len() == Self::MOST_FOUND {
            given.remove(0);
        }
        given.push(width);
    }

    fn at(&self, width: Option<Pixels>, window: &Window) -> Size<Pixels> {
        self.size_in(size(width, None), window)
    }

    /// The height in whole device pixels, and the sixty-fourths of one that are left.
    fn height(&self, width: Option<Pixels>, window: &Window) -> (u32, u32) {
        let height = self.at(width, window).height.as_f32() * window.scale_factor();
        let parts = (height * 64.).round() as u32;
        (parts / 64, parts % 64)
    }
}

/// While these are the same, a text is as large as before in the same room.
struct Measured {
    layout: Rc<Layout>,
    fills_height: bool,
}

impl PartialEq for Measured {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.layout, &other.layout) && self.fills_height == other.fills_height
    }
}

/// The words of a text, in a row with a box as wide as the part of a device pixel that is left of
/// their width. GPUI rounds as [`request_rest`] says.
fn request_words(
    layout: Rc<Layout>,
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

    let rest = layout.rest_of_width(window);
    let key = Measured {
        layout: layout.clone(),
        fills_height,
    };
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
        let room = layout.room(known.width.map(with_rest), across, window);
        let (content, height) = if fills_height {
            let area = size(room, known.height);
            let content = layout.size_in(area, window);
            // Rows for which there is no height count in a width that nothing limits, but not the
            // blanks that a text of one row leaves out.
            let is_one_row = layout
                .source
                .is_one_row(known.height, layout.setting.max_lines);
            let is_free = known.width.is_none()
                && !matches!(across, AvailableSpace::Definite(_))
                && !is_one_row;
            let width = match is_free {
                true => content.width.max(layout.at(room, window).width),
                false => content.width,
            };
            // GPUI rounds up, and a sum of many fractions of a pixel is a little too large.
            (width, (content.height - px(0.01)).max(px(0.)))
        } else {
            let (whole, _) = layout.height(room, window);
            (layout.at(room, window).width, device_pixels(whole, window))
        };
        layout.give(room.unwrap_or(content));
        let whole = (content.as_f32() * scale - rest - 0.01).ceil().max(0.) as u32;
        size(
            known.width.unwrap_or(device_pixels(whole, window)),
            known.height.unwrap_or(height),
        )
    };
    let mut parts = vec![window.request_keyed_measured_layout(words, key, measure)];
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
fn request_rest(layout: Rc<Layout>, window: &mut Window, cx: &mut App) -> LayoutId {
    let widest = px(64. / window.scale_factor());
    let style = Style {
        aspect_ratio: Some(64.),
        ..Default::default()
    };
    let key = Measured {
        layout: layout.clone(),
        fills_height: false,
    };
    let measure = move |known: Size<Option<Pixels>>,
                        available: Size<AvailableSpace>,
                        window: &mut Window,
                        _: &mut App| {
        // The margin of the parent gives this box more room than the text has.
        let without_margin = |it: Pixels| (it - widest).max(px(0.));
        let available = match available.width {
            AvailableSpace::Definite(it) => AvailableSpace::Definite(without_margin(it)),
            it => it,
        };
        let width = layout.room(known.width.map(without_margin), available, window);
        let (_, rest) = layout.height(width, window);
        size(device_pixels(rest, window), px(0.))
    };
    let rest = window.request_keyed_measured_layout(style, key, measure);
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
    words: Rc<Layout>,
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
        let words = self.layout(window);
        let mut style = Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            ..Default::default()
        };
        if self.fills_height {
            style.size.height = relative(1.).into();
        }
        let mut parts = vec![request_words(words.clone(), self.fills_height, window, cx)];
        if !self.fills_height && !words.source.has_whole_rows(window) {
            parts.push(request_rest(words.clone(), window, cx));
        }
        let across = match window.text_style().text_align {
            _ if self.is_in_middle => 0.5,
            TextAlign::Left => 0.,
            TextAlign::Center => 0.5,
            TextAlign::Right => 1.,
        };
        // Rows that do not fill the height are in the middle of it.
        let down = if self.fills_height { 0.5 } else { 0. };
        let anchor = Anchor::request(point(across, down), window, cx);
        parts.push(anchor.pixel);
        let layout = window.request_layout(style, parts, cx);
        (layout, Requested { words, anchor })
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
        let layout = &requested.words;
        let source = &layout.source;
        let Size { width, height } = bounds.size;
        let width = layout.exact(width, window);
        let exact = Bounds::new(bounds.origin, size(width, height));
        let mut origin = requested.anchor.origin(exact, window);
        origin.y -= self.raised;
        let flow = layout.flow(width, self.fills_height.then_some(height), window);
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
        bounds: Bounds<Pixels>,
        requested: &mut Requested,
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
            // The release of the last press can be lost, as when the window loses the mouse.
            let last = press.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    last.update(cx, |last, cx| set_pressed(last, None, cx));
                }
            });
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
            let areas = areas.filter(|(link, _)| *link == focused);
            let areas = areas.map(|(_, area)| at_whole_pixels(area + origin).dilate(gap));
            let areas: Vec<_> = areas.collect();
            // GPUI makes a mask larger instead, and the ring shows behind the last letter.
            let width = requested.words.exact(bounds.size.width, window);
            let rows = self.cuts_ring.then(|| ContentMask {
                bounds: at_whole_pixels(flow.rows_box(width) + origin),
            });
            window.with_content_mask(rows, |window| ring.paint_around(&areas, window));
        }
    }
}

fn at_whole_pixels(area: Bounds<Pixels>) -> Bounds<Pixels> {
    let far = area.bottom_right().map(|it| it.round());
    Bounds::from_corners(area.origin.map(|it| it.round()), far)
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
    use gpui::{
        Context, Empty, FontWeight, IntoElement, ParentElement, Render, Styled, TestAppContext, div,
    };

    use super::*;
    use crate::RichText;

    struct Words {
        drawn: DrawnText,
        text: &'static str,
        bold: bool,
        size: f32,
        width: f32,
        align: TextAlign,
        max_lines: usize,
        is_rtl: bool,
        spacing: f32,
    }

    type Change = fn(&mut Words);

    impl Render for Words {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let style = SpanStyle {
                weight: self.bold.then_some(FontWeight::BOLD),
                ..Default::default()
            };
            let text = RichText::new("text", [TextSpan::new(self.text, style)])
                .max_lines(self.max_lines)
                .letter_spacing(px(self.spacing))
                .right_to_left(self.is_rtl)
                .track_text(&self.drawn);
            let area = div().w(px(self.width)).text_size(px(self.size));
            div().child(area.text_align(self.align).child(text))
        }
    }

    #[gpui::test]
    fn a_text_is_laid_out_again_only_if_something_is_different(cx: &mut TestAppContext) {
        let drawn = DrawnText::default();
        let words = Words {
            drawn: drawn.clone(),
            text: "one two three four",
            bold: false,
            size: 20.,
            width: 100.,
            align: TextAlign::Left,
            max_lines: 3,
            is_rtl: false,
            spacing: 0.,
        };
        let (words, cx) = cx.add_window_view(|_, _| words);
        let flow = || drawn.0.borrow().as_ref().map(|it| it.flow.clone());
        let mut last = flow().expect("the text is drawn");
        let changes: [(&str, Change); 9] = [
            ("nothing", |_| {}),
            ("text", |it| it.text = "one two three five"),
            ("bold", |it| it.bold = true),
            ("size", |it| it.size = 21.),
            ("width", |it| it.width = 130.),
            ("align", |it| it.align = TextAlign::Right),
            ("lines", |it| it.max_lines = 1),
            ("direction", |it| it.is_rtl = true),
            ("spacing", |it| it.spacing = 1.),
        ];
        for (what, change) in changes {
            words.update(cx, |words, cx| {
                change(words);
                cx.notify();
            });
            cx.run_until_parked();
            let next = flow().expect("the text is drawn");
            assert_eq!(Rc::ptr_eq(&last, &next), what == "nothing", "{what}");
            last = next;
        }
        for (what, change) in [
            (
                "font",
                (|window| {
                    window
                        .text_system()
                        .add_fonts(Vec::new())
                        .expect("no font is a wrong one");
                }) as fn(&mut Window),
            ),
            ("rem", |window| window.set_rem_size(px(20.))),
        ] {
            cx.update(|window, _| {
                change(window);
                window.refresh();
            });
            cx.run_until_parked();
            let next = flow().expect("the text is drawn");
            assert!(!Rc::ptr_eq(&last, &next), "{what}");
            last = next;
        }
    }

    struct Boxed {
        width: f32,
        fills_height: bool,
        last_layout: LastLayout,
    }

    impl Render for Boxed {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let words = "one two three four";
            let text = RichTextElement {
                drawn: DrawnText::default(),
                text: words.into(),
                spans: vec![(TextSpan::new(words, SpanStyle::default()), None)],
                max_lines: None,
                fills_height: self.fills_height,
                letter_spacing: px(0.),
                is_rtl: false,
                is_in_middle: false,
                raised: px(0.),
                link_press: None,
                selection: None,
                focused_link: None,
                cuts_ring: false,
                last_layout: self.last_layout.clone(),
            };
            let row = div().flex().child(div().flex().child(text));
            div().w(px(self.width)).h(px(200.)).child(row)
        }
    }

    #[gpui::test]
    fn a_text_is_measured_again_only_if_its_room_is_different(cx: &mut TestAppContext) {
        for fills_height in [false, true] {
            let last_layout = LastLayout::default();
            let boxed = Boxed {
                width: 100.,
                fills_height,
                last_layout: last_layout.clone(),
            };
            let (boxed, cx) = cx.add_window_view(|_, _| boxed);
            // Forgets the sizes, so that those of the next frame are the only ones.
            let mut sizes_at = |width: f32| {
                let layout = last_layout.0.borrow().clone().expect("the text is drawn");
                layout.found.borrow_mut().clear();
                boxed.update(cx, |boxed, cx| {
                    boxed.width = width;
                    cx.notify();
                });
                cx.run_until_parked();
                layout.found.borrow().len()
            };
            // The width of the words without a limit is looked up in each frame.
            let same = sizes_at(100.);
            assert!(same <= 1, "{same} sizes in the same room, {fills_height}");
            let narrower = sizes_at(70.);
            assert!(narrower > 1, "{narrower} sizes at 70, {fills_height}");
        }
    }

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
            is_in_middle: false,
            raised: px(0.),
            link_press: None,
            selection: None,
            focused_link: None,
            cuts_ring: false,
            last_layout: LastLayout::default(),
        };
        // A character is 12 px wide, so the row breaks before "one". The blank there is in the link.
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
        assert_eq!(drawn.link_bounds(1), area(5., 7., 204., 40.));
        assert_eq!(drawn.link_bounds(2), None);
    }

    /// The box of a text is up to a pixel wider than its words.
    #[gpui::test]
    fn a_text_in_the_middle_is_where_centered_words_are(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        let mut left = |align, is_in_middle| {
            let drawn = DrawnText::default();
            let element = RichTextElement {
                drawn: drawn.clone(),
                text: "some words".into(),
                spans: [(TextSpan::new("some words", SpanStyle::default()), Some(0))].into(),
                max_lines: None,
                fills_height: false,
                letter_spacing: px(0.),
                is_rtl: false,
                is_in_middle,
                raised: px(0.),
                link_press: None,
                selection: None,
                focused_link: None,
                cuts_ring: false,
                last_layout: LastLayout::default(),
            };
            let row = div().w(px(200.)).flex().justify_center();
            let row = row.text_size(px(13.3)).text_align(align).child(element);
            cx.draw(point(px(0.), px(0.)), size(px(500.), px(500.)), |_, _| row);
            drawn.link_bounds(0).expect("the link is drawn").left()
        };
        let centered = left(TextAlign::Center, false);
        let mut off = |is_in_middle| (left(TextAlign::Left, is_in_middle) - centered).abs();
        assert_eq!(
            [false, true].map(|it| off(it) < px(1. / 64.)),
            [false, true]
        );
    }
}
