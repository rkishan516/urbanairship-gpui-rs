use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId,
    Entity, FontFeatures, FontStyle, FontWeight, GlobalElementId, Hitbox, HitboxBehavior, Hsla,
    InspectorElementId, LayoutId, MouseMoveEvent, Pixels, Point, ShapedLine, SharedString, Size,
    StrikethroughStyle, Style, TextAlign, TextStyle, UnderlineStyle, Window, fill, outline, point,
    px, relative, size,
};

use super::{
    LinkPress, SpanStyle, TextSpan,
    layout::{Flow, Mark, Run, Source, TextPlace},
};
use crate::focus::ring_around;

/// Where the words of a [`RichText`](super::RichText) were last drawn. All positions are in
/// the window. Before the text is drawn it finds nothing.
#[derive(Clone, Default)]
pub struct DrawnText(Rc<RefCell<Option<Painted>>>);

struct Painted {
    flow: Flow,
    source: Rc<Source>,
    bounds: Bounds<Pixels>,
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
        drawn.flow.place_at(position - drawn.bounds.origin)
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
        drawn
            .flow
            .link_at(&drawn.source, position - drawn.bounds.origin)
    }

    /// The smallest rectangle around the words of a link, in the window.
    pub(super) fn link_bounds(&self, link: usize) -> Option<Bounds<Pixels>> {
        let drawn = self.0.borrow();
        let Painted {
            flow,
            source,
            bounds,
            ..
        } = drawn.as_ref()?;
        let parts = flow.link_bounds(source).into_iter();
        let parts = parts.filter(|part| part.0 == link).map(|part| part.1);
        Some(parts.reduce(|a, b| a.union(&b))? + bounds.origin)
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
    /// The press on a link, if links can be clicked.
    pub(super) link_press: Option<Entity<Option<LinkPress>>>,
    pub(super) selection: Option<TextSelection>,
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
        let hitboxes = if self.link_press.is_some() {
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
            visible: bounds.intersect(&window.content_mask().bounds),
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
        let words = flow.segments();
        let words = words.map(|(at, line, height)| (bounds.origin + at, line, height));
        match &self.selection {
            Some(selection) => {
                let words: Vec<_> = words.collect();
                paint_selected(flow, source, selection, bounds.origin, &words, window, cx);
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

type Words<'a> = (Point<Pixels>, &'a ShapedLine, Pixels);

fn paint_words((origin, line, height): Words<'_>, window: &mut Window, cx: &mut App) {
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
        let area = row.area + origin;
        for mask in [
            within(top, area.top(), all.left(), all.right()),
            within(area.top(), area.bottom(), all.left(), area.left()),
            within(area.top(), area.bottom(), area.right(), all.right()),
        ] {
            window.with_content_mask(Some(mask), |window| {
                words.iter().for_each(|it| paint_words(*it, window, cx));
            });
        }
        window.paint_quad(fill(area, selection.background));
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            for (at, line, height) in &row.words {
                paint_words((origin + *at, line, *height), window, cx);
            }
        });
        top = area.bottom();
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
