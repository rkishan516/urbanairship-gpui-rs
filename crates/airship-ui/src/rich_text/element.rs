use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    App, AvailableSpace, Bounds, CursorStyle, Element, ElementId, FontFeatures, FontStyle,
    FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    Pixels, Point, SharedString, Size, StrikethroughStyle, Style, TextAlign, TextStyle,
    UnderlineStyle, Window, outline, px, relative, size,
};

use super::{
    SpanStyle, TextSpan,
    layout::{Flow, Mark, Run, Source},
};
use crate::focus::ring_around;

/// The text as last drawn, which clicks are looked up in.
#[derive(Clone, Default)]
pub(super) struct Drawn(Rc<RefCell<Option<Painted>>>);

struct Painted {
    flow: Flow,
    source: Rc<Source>,
    bounds: Bounds<Pixels>,
}

impl Drawn {
    pub(super) fn link_at(&self, position: Point<Pixels>) -> Option<usize> {
        let drawn = self.0.borrow();
        let drawn = drawn.as_ref()?;
        drawn
            .flow
            .link_at(&drawn.source, position - drawn.bounds.origin)
    }
}

pub(super) struct RichTextElement {
    pub(super) drawn: Drawn,
    /// The text of all spans together.
    pub(super) text: SharedString,
    /// Every span with the index of its link.
    pub(super) spans: Vec<(TextSpan, Option<usize>)>,
    pub(super) max_lines: Option<usize>,
    pub(super) fills_height: bool,
    pub(super) letter_spacing: Pixels,
    pub(super) clickable: bool,
    /// A link to outline and the colour to do it in.
    pub(super) focused_link: Option<(usize, Hsla)>,
}

impl RichTextElement {
    fn source(&self, window: &Window) -> Source {
        let mut base = window.text_style();
        let spacing = self.letter_spacing;
        if spacing != px(0.) {
            // Letters that are apart cannot be drawn as one.
            let off = ["liga", "clig"].map(|it| (it.to_owned(), 0));
            base.font_features = FontFeatures(Arc::new(off.into()));
        }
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
            runs,
            marks: self.marks(base.background_color),
            line_height,
            baseline,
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
    Run {
        style: style.to_run(range.len()),
        range,
        font_size: style.font_size.to_pixels(rem),
        line_height: style.line_height.to_pixels(style.font_size, rem),
        raise: span.raise,
        letter_spacing,
        link,
    }
}

impl Element for RichTextElement {
    type RequestLayoutState = Rc<Source>;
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
        _: &mut App,
    ) -> (LayoutId, Rc<Source>) {
        let source = Rc::new(self.source(window));
        let measured = source.clone();
        let (max_lines, fills_height) = (self.max_lines, self.fills_height);
        let mut style = Style::default();
        if fills_height {
            style.size.height = relative(1.).into();
        }
        let layout = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                AvailableSpace::MinContent => Some(px(0.)),
                AvailableSpace::MaxContent => None,
            });
            let area = size(width, known.height.filter(|_| fills_height));
            let content = Flow::new(&measured, area, max_lines, window).size();
            size(
                known.width.unwrap_or(content.width),
                known.height.unwrap_or(content.height),
            )
        });
        (layout, source)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        source: &mut Rc<Source>,
        window: &mut Window,
        _: &mut App,
    ) -> Vec<Hitbox> {
        let Size { width, height } = bounds.size;
        let area = size(Some(width), self.fills_height.then_some(height));
        let mut flow = Flow::new(source, area, self.max_lines, window);
        flow.align(window.text_style().text_align, width);
        let hitboxes = if self.clickable {
            flow.link_bounds(source)
                .into_iter()
                .map(|(_, link)| window.insert_hitbox(link + bounds.origin, HitboxBehavior::Normal))
                .collect()
        } else {
            Vec::new()
        };
        *self.drawn.0.borrow_mut() = Some(Painted {
            flow,
            source: source.clone(),
            bounds,
        });
        hitboxes
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Rc<Source>,
        links: &mut Vec<Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for link in links {
            window.set_cursor_style(CursorStyle::PointingHand, link);
        }
        let drawn = self.drawn.0.borrow();
        let Some(Painted { flow, source, .. }) = drawn.as_ref() else {
            return;
        };
        for mark in flow.marks(bounds.origin) {
            window.paint_quad(mark);
        }
        // A glyph that cannot be painted is skipped. The rest of the text still is.
        for (origin, line, height) in flow.segments() {
            line.paint(
                bounds.origin + origin,
                height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
        }
        if let Some((focused, color)) = self.focused_link {
            for (link, area) in flow.link_bounds(source) {
                if link == focused {
                    let visible = window.content_mask().bounds;
                    let ring = ring_around(area + bounds.origin, px(1.), visible);
                    window.paint_quad(outline(ring, color, Default::default()));
                }
            }
        }
    }
}
