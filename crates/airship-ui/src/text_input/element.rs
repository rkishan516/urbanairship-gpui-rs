use std::rc::Rc;

use gpui::{
    App, AvailableSpace, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Style, TextRun, UnderlineStyle, Window, fill, point, px, relative,
    size,
};

use super::{
    Reveal, TextInput,
    layout::{Fonts, TextLayout, TextShape},
};

use crate::{
    font_features,
    rich_text::text_baseline,
    scroll_area::{LaidBar, WantedCaret, show_caret},
};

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
    placeholder: Option<Rc<TextLayout>>,
    /// The place of the text beside the bar.
    view: Bounds<Pixels>,
    scroll: Point<Pixels>,
    /// What the wheel scrolls, in a field for many lines.
    frame: Option<Hitbox>,
    bar: Option<LaidBar>,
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
        let system = window.text_system();
        let blank = system.advance(system.resolve_font(&run.font), font_size, ' ');
        let blank = blank.map_or(px(0.), |it| it.width) + input.letter_spacing;
        let baseline = text_baseline(&run.font, font_size, line_height, window);
        let shape = TextShape {
            text: text.to_owned().into(),
            runs,
            fonts: Fonts::now(&run.font, font_size, window),
            font_size,
            line_height,
            baseline,
            letter_spacing: input.letter_spacing,
            blank: blank.max(px(0.)),
            align: style.text_align,
            is_rtl: input.bar.is_rtl,
        };
        let placeholder = text.is_empty().then(|| TextShape {
            text: input.placeholder.clone(),
            runs: vec![TextRun {
                len: input.placeholder.len(),
                color: input.colors.placeholder,
                ..run
            }],
            ..shape.clone()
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
        let input = self.0.clone();
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
            });
            let wanted = (shape.clone(), width, true);
            let layout = input.update(cx, |input, _| input.layouts.get(wanted, window));
            let content = layout.size();
            // Text wraps anywhere, so a field never asks for room because of it.
            let least = (available.width == AvailableSpace::MinContent).then_some(px(0.));
            size(width.or(least).unwrap_or(content.width), content.height)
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
        let (text, placeholder) = self.shapes(window, cx);
        let input = self.0.read(cx);
        let is_multi_line = input.buffer.is_multi_line();
        let is_focused = input.focus.is_focused(window);
        let (look, frame) = (input.bar, input.frame);
        let mut lay_out = |width: Pixels| {
            self.0.update(cx, |input, _| {
                let mut get = |shape: &TextShape| {
                    let wanted = (shape.clone(), Some(width), is_multi_line);
                    input.layouts.get(wanted, window)
                };
                (get(&text), placeholder.as_ref().map(get))
            })
        };
        let mut view = bounds;
        let (mut layout, mut hint) = lay_out(view.size.width);
        // As in a browser, a hint that is too long gives the field a bar too.
        let height = |layout: &Rc<TextLayout>, hint: &Option<Rc<TextLayout>>| {
            hint.as_ref().unwrap_or(layout).size().height
        };
        if is_multi_line && height(&layout, &hint) > view.size.height {
            view.size.width = (view.size.width - look.room()).max(px(0.));
            if look.is_rtl {
                view.origin.x += look.room();
            }
            (layout, hint) = lay_out(view.size.width);
        }
        let range = height(&layout, &hint) - view.size.height;
        let line_height = row_height(window);
        let (scroll, rows, caret, reveal) = self.0.update(cx, |input, _| {
            let caret = layout.position(input.caret());
            let reveal = input.reveal.take();
            if is_multi_line {
                input.rows.measured(frame.size.height, range);
                if let Some(reveal) = reveal {
                    let top = view.top() - frame.top() + caret.y;
                    let height = match reveal {
                        Reveal::InField | Reveal::Nearest => line_height,
                        Reveal::AtTop => frame.size.height,
                    };
                    input.rows.reveal(top, top + height);
                }
            } else {
                let overflow = layout.size().width + CARET_WIDTH - view.size.width;
                let start = if look.is_rtl { overflow } else { px(0.) };
                let mut x = if is_focused { input.scroll_x } else { start };
                if is_focused && reveal.is_some() {
                    x = x.min(caret.x).max(caret.x + CARET_WIDTH - view.size.width);
                }
                input.scroll_x = x.min(overflow).max(px(0.));
            }
            input.layout = Some(layout.clone());
            input.text_bounds = view;
            (input.scroll(), input.rows.clone(), caret, reveal)
        });
        if let Some(reveal @ (Reveal::Nearest | Reveal::AtTop)) = reveal.filter(|_| is_focused) {
            let (above, height) = caret_in_row(text.baseline, window);
            let at = view.origin - scroll + caret + point(px(0.), above);
            let bounds = Bounds::new(at, size(CARET_WIDTH, height));
            let at_top = matches!(reveal, Reveal::AtTop);
            show_caret(WantedCaret { bounds, at_top }, cx);
        }
        let hitbox = is_multi_line.then(|| window.insert_hitbox(frame, HitboxBehavior::Normal));
        let bar = is_multi_line.then(|| rows.lay_bar(frame, look, window, cx));
        Prepaint {
            layout,
            placeholder: hint,
            view,
            scroll,
            frame: hitbox,
            bar: bar.flatten(),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let input = self.0.read(cx);
        let bounds = prepaint.view;
        let rows = input.rows.clone();
        let focus = input.focus.clone();
        let focused = !input.disabled && focus.is_focused(window);
        let selection = input.buffer.selection();
        let caret = input.caret();
        let colors = input.colors;
        let selected_text = input.selected_text;
        let blink_on = input.caret_visible && window.is_window_active();

        if !input.disabled {
            window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
            self.follow_mouse(window);
        }

        let origin = bounds.origin - prepaint.scroll;
        let line_height = row_height(window);
        let shown = match &prepaint.frame {
            Some(frame) if prepaint.bar.is_some() => frame.bounds,
            _ => {
                let overhang = line_height * OVERHANG;
                Bounds::new(
                    bounds.origin - point(px(0.), overhang),
                    bounds.size + size(px(0.), overhang * 2.),
                )
            }
        };
        window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
            let text = prepaint.placeholder.as_ref().unwrap_or(&prepaint.layout);
            let mut areas = Vec::new();
            if focused && !selection.is_empty() {
                let rows = prepaint.layout.rows_in(shown - origin);
                areas = prepaint.layout.bounds_for_range(&selection, rows);
            }
            for area in &mut areas {
                *area = *area + origin;
                window.paint_quad(fill(*area, colors.selection));
            }
            match selected_text {
                Some(color) if !areas.is_empty() => {
                    paint_around(&areas, window, |window| {
                        text.paint(origin, None, window, cx);
                    });
                    for area in areas {
                        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                            text.paint(origin, Some(color), window, cx);
                        });
                    }
                }
                _ => text.paint(origin, None, window, cx),
            }
            if focused && blink_on && selection.is_empty() {
                let color = colors.caret.unwrap_or(window.text_style().color);
                let mut at = origin + prepaint.layout.position(caret);
                at.x = at.x.min(bounds.right() - CARET_WIDTH).max(bounds.left());
                window.paint_quad(fill(Bounds::new(at, size(CARET_WIDTH, line_height)), color));
            }
        });
        if let Some(frame) = &prepaint.frame {
            rows.listen_to_wheel(frame, window, cx);
        }
        if let Some(bar) = &mut prepaint.bar {
            let on_bar = self.0.read(cx).on_bar.clone();
            rows.paint_bar(bar, on_bar, window, cx);
        }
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

/// How far below the top of its row the caret of a browser starts, and how high it is. That is
/// as high as the letters of the font, where ours fills the row.
fn caret_in_row(baseline: Pixels, window: &Window) -> (Pixels, Pixels) {
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let system = window.text_system();
    let font = system.resolve_font(&style.font());
    let ascent = system.ascent(font, font_size).round();
    let descent = system.descent(font, font_size).abs().round();
    (baseline - ascent, ascent + descent)
}

/// Paints everywhere but in `areas`, which stand in rows, each from left to right.
fn paint_around(areas: &[Bounds<Pixels>], window: &mut Window, mut paint: impl FnMut(&mut Window)) {
    let all = window.content_mask().bounds;
    let mut paint_in = |left: Pixels, top: Pixels, right: Pixels, bottom: Pixels| {
        if left < right && top < bottom {
            let bounds = Bounds::from_corners(point(left, top), point(right, bottom));
            window.with_content_mask(Some(ContentMask { bounds }), &mut paint);
        }
    };
    let mut top = all.top();
    for row in areas.chunk_by(|a, b| a.top() == b.top()) {
        let (row_top, bottom) = (row[0].top(), row[0].bottom());
        paint_in(all.left(), top, all.right(), row_top);
        let mut left = all.left();
        for area in row {
            paint_in(left, row_top, area.left(), bottom);
            left = area.right();
        }
        paint_in(left, row_top, all.right(), bottom);
        top = bottom;
    }
    paint_in(all.left(), top, all.right(), all.bottom());
}

pub(super) fn to_text(position: Point<Pixels>, input: &TextInput) -> Point<Pixels> {
    let local = position - input.text_bounds.origin;
    local + input.scroll()
}

#[cfg(test)]
mod tests {
    use gpui::{Context, Styled as _, TestAppContext, TextAlign};

    use super::*;

    type Change = fn(&mut TextInput, &mut Window, &mut Context<TextInput>);

    #[gpui::test]
    fn a_text_is_laid_out_anew_only_when_that_changes_it(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (input, cx) = cx.add_window_view(TextInput::multi_line);
        let hebrew = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ".repeat(20);
        input.update(cx, |input, cx| input.set_text(&hebrew, cx));
        cx.run_until_parked();
        let layout = |cx: &mut gpui::VisualTestContext| {
            let layout = input.read_with(cx, |input, _| input.layout.clone());
            layout.expect("the text is drawn")
        };
        let mut last = layout(cx);
        let changes: [(&str, bool, Change); 11] = [
            ("nothing", true, |_, _, cx| cx.notify()),
            ("selection", true, |input, _, cx| input.select_all(cx)),
            ("text", false, |input, _, cx| {
                input.set_text("\u{5e9} b", cx)
            }),
            ("spacing", false, |input, _, cx| {
                input.set_letter_spacing(px(1.), cx);
            }),
            ("direction", false, |input, _, cx| input.set_rtl(true, cx)),
            ("width", false, |input, _, cx| {
                input.set_style(|style| style.w(px(90.)), cx);
            }),
            ("size", false, |input, _, cx| {
                input.set_style(|style| style.w(px(90.)).text_size(px(20.)), cx);
            }),
            ("side", false, |input, _, cx| {
                let style = |style: gpui::StyleRefinement| style.w(px(90.)).text_size(px(20.));
                input.set_style(|it| style(it).text_align(TextAlign::Center), cx);
            }),
            ("colour", false, |input, _, cx| {
                input.set_style(|style| style.w(px(90.)).text_color(gpui::red()), cx);
            }),
            ("fonts", false, |_, window, cx| {
                let added = window.text_system().add_fonts(Vec::new());
                added.expect("no font is a wrong one");
                cx.notify();
            }),
            ("nothing again", true, |_, _, cx| cx.notify()),
        ];
        for (what, stays, change) in changes {
            input.update_in(cx, change);
            cx.run_until_parked();
            let next = layout(cx);
            assert_eq!(Rc::ptr_eq(&last, &next), stays, "{what}");
            last = next;
        }
    }
}
