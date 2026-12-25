use std::rc::Rc;

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, InspectorElementId, LayoutId, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Style, TextRun, UnderlineStyle, Window, fill, point, px, relative, size,
};

use super::{
    TextInput,
    layout::{TextLayout, TextShape},
};

use crate::{font_features, rich_text::text_baseline};

const CARET_WIDTH: Pixels = px(2.);
/// How far letters may reach out of the first and the last row, in parts of
/// its height. Many fonts are taller than a tight row.
const OVERHANG: f32 = 0.2;

/// Draws the text of a [`TextInput`], its selection and caret.
///
/// Based on `TextElement` in GPUI's `examples/input.rs` (Apache-2.0).
pub(super) struct TextElement(pub(super) Entity<TextInput>);

pub(super) struct Prepaint {
    layout: Rc<TextLayout>,
    placeholder: Option<TextLayout>,
    scroll: Point<Pixels>,
}

/// GPUI's own `Window::line_height` is rounded, which adds up over the rows.
fn row_height(window: &Window) -> Pixels {
    let style = window.text_style();
    let rem = window.rem_size();
    style.line_height.to_pixels(style.font_size, rem)
}

impl TextElement {
    fn shapes(&self, window: &Window, cx: &App) -> (TextShape, Option<TextShape>) {
        let input = self.0.read(cx);
        let mut style = window.text_style();
        style.font_features = font_features(&style.font_features, input.letter_spacing);
        let run = TextRun {
            len: 0,
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: style.underline,
            strikethrough: None,
        };
        let text = input.buffer.text();
        let marked = input.buffer.marked().unwrap_or(0..0);
        let mut composing = run.clone();
        composing.underline = Some(UnderlineStyle {
            color: Some(style.color),
            thickness: px(1.),
            wavy: false,
        });
        let runs = [
            (marked.start, run.clone()),
            (marked.len(), composing),
            (text.len() - marked.end, run.clone()),
        ]
        .into_iter()
        .filter(|(len, _)| *len > 0)
        .map(|(len, run)| TextRun { len, ..run })
        .collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = row_height(window);
        let baseline = text_baseline(&run.font, font_size, line_height, window);
        let shape = TextShape {
            text: text.to_owned().into(),
            runs,
            font_size,
            line_height,
            baseline,
            letter_spacing: input.letter_spacing,
        };
        let placeholder = text.is_empty().then(|| TextShape {
            text: input.placeholder.clone(),
            runs: vec![TextRun {
                len: input.placeholder.len(),
                color: input.colors.placeholder,
                ..run
            }],
            font_size,
            line_height,
            baseline,
            letter_spacing: input.letter_spacing,
        });
        (shape, placeholder)
    }
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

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
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if !self.0.read(cx).buffer.is_multi_line() {
            style.flex_shrink = 0.;
            style.size.height = row_height(window).into();
            return (window.request_layout(style, [], cx), ());
        }
        style.flex_grow = 1.;
        style.min_size.height = px(0.).into();
        let (text, placeholder) = self.shapes(window, cx);
        let shape = placeholder.unwrap_or(text);
        let layout = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
            });
            let content = TextLayout::new(&shape, width, window).size();
            size(width.unwrap_or(content.width), content.height)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepaint {
        let align = window.text_style().text_align;
        let (text, placeholder) = self.shapes(window, cx);
        let wrap = self
            .0
            .read(cx)
            .buffer
            .is_multi_line()
            .then_some(bounds.size.width);
        let aligned = |shape: &TextShape| {
            let mut layout = TextLayout::new(shape, wrap, window);
            layout.align(align, bounds.size.width);
            layout
        };
        let layout = Rc::new(aligned(&text));
        let placeholder = placeholder.as_ref().map(aligned);
        let line_height = row_height(window);
        let scroll = self.0.update(cx, |input, _| {
            let caret = layout.position(input.buffer.cursor());
            let content = layout.size();
            let mut scroll = input.scroll;
            if std::mem::take(&mut input.reveal_caret) {
                let view = bounds.size;
                scroll.x = scroll
                    .x
                    .min(caret.x)
                    .max(caret.x + CARET_WIDTH - view.width);
                scroll.y = scroll
                    .y
                    .min(caret.y)
                    .max(caret.y + line_height - view.height);
            }
            let overflow = if wrap.is_some() {
                px(0.)
            } else {
                content.width + CARET_WIDTH - bounds.size.width
            };
            scroll.x = scroll.x.min(overflow).max(px(0.));
            scroll.y = scroll
                .y
                .min(content.height - bounds.size.height)
                .max(px(0.));
            input.scroll = scroll;
            input.layout = Some(layout.clone());
            input.text_bounds = bounds;
            scroll
        });
        Prepaint {
            layout,
            placeholder,
            scroll,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let input = self.0.read(cx);
        let focus = input.focus.clone();
        let focused = !input.disabled && focus.is_focused(window);
        let selection = input.buffer.selection();
        let cursor = input.buffer.cursor();
        let colors = input.colors;
        let blink_on = input.caret_visible && window.is_window_active();

        if !input.disabled {
            window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
            self.follow_mouse(window);
        }

        let origin = bounds.origin - prepaint.scroll;
        let line_height = row_height(window);
        let mut shown = bounds;
        shown.origin.y -= line_height * OVERHANG;
        shown.size.height += line_height * (2. * OVERHANG);
        window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
            if !selection.is_empty() {
                for row in prepaint.layout.bounds_for_range(&selection) {
                    window.paint_quad(fill(row + origin, colors.selection));
                }
            }
            prepaint
                .placeholder
                .as_ref()
                .unwrap_or(&prepaint.layout)
                .paint(origin, bounds.size.width, window, cx);
            if focused && blink_on && selection.is_empty() {
                let color = colors.caret.unwrap_or(window.text_style().color);
                let mut at = origin + prepaint.layout.position(cursor);
                at.x = at.x.min(bounds.right() - CARET_WIDTH).max(bounds.left());
                window.paint_quad(fill(Bounds::new(at, size(CARET_WIDTH, line_height)), color));
            }
        });
    }
}

impl TextElement {
    /// Extends the selection while the button is down, also outside the input.
    /// Listens all the time, because the button can go down and up in one frame.
    fn follow_mouse(&self, window: &mut Window) {
        let input = self.0.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.capture() {
                input.update(cx, |input, cx| input.drag_to(event, window, cx));
            }
        });
        let input = self.0.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase.capture() {
                input.update(cx, |input, _| input.selecting = None);
            }
        });
    }
}

pub(super) fn to_text(position: Point<Pixels>, input: &TextInput) -> Point<Pixels> {
    let local = position - input.text_bounds.origin;
    point(local.x + input.scroll.x, local.y + input.scroll.y)
}
