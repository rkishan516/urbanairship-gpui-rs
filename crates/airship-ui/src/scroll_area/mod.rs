//! An area that shows a part of its content, with the scroll bar of a browser.
//!
//! The bar takes its room from the content only once the content is too long, so
//! the content then gets narrower and its text wraps again.

mod bar;

use std::cell::Cell;
use std::panic::Location;
use std::rc::Rc;

use gpui::{
    Along, AnyElement, App, AvailableSpace, Axis, BorderStyle, Bounds, Element, ElementId,
    FocusHandle, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    InteractiveElement, IntoElement, KeyDownEvent, LayoutId, ParentElement, PathBuilder, Pixels,
    Point, Refineable, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Style,
    StyleRefinement, Styled, Window, div, fill, outline, point, prelude::FluentBuilder, px, size,
};

use crate::round_clip::round_clip;
use crate::scroll_style::{ScrollbarColors, ScrollbarWidth};
use bar::{Palette, Rail, Sizes};

/// Where a [`ScrollArea`] is. Keep it as long as the area shows.
#[derive(Clone)]
pub struct ScrollState(Rc<Inner>);

struct Inner {
    handle: ScrollHandle,
    focus: FocusHandle,
    has_bar: Cell<bool>,
}

impl ScrollState {
    pub fn new(cx: &mut App) -> Self {
        Self(Rc::new(Inner {
            handle: ScrollHandle::new(),
            focus: cx.focus_handle(),
            has_bar: Cell::new(false),
        }))
    }

    /// GPUI's handle, for the offset and how far it can go.
    pub fn handle(&self) -> &ScrollHandle {
        &self.0.handle
    }

    /// Whether the area had a bar when it was drawn the last time.
    pub fn has_bar(&self) -> bool {
        self.0.has_bar.get()
    }
}

/// An area that scrolls along one axis.
pub struct ScrollArea {
    id: ElementId,
    state: ScrollState,
    axis: Axis,
    width: ScrollbarWidth,
    colors: Option<ScrollbarColors>,
    fills_height: bool,
    is_rtl: bool,
    ring: Option<Hsla>,
    child: Option<AnyElement>,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>, axis: Axis, state: &ScrollState) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            axis,
            width: ScrollbarWidth::default(),
            colors: None,
            fills_height: false,
            is_rtl: false,
            ring: None,
            child: None,
        }
    }

    pub fn bar_width(mut self, width: ScrollbarWidth) -> Self {
        self.width = width;
        self
    }

    /// The colours of the bar. `None` for the greys of a browser.
    pub fn bar_colors(mut self, colors: Option<ScrollbarColors>) -> Self {
        self.colors = colors;
        self
    }

    /// Takes the whole height of the parent, also if the content is shorter.
    pub fn fill_height(mut self, fills_height: bool) -> Self {
        self.fills_height = fills_height;
        self
    }

    /// Whether text runs from right to left, which puts the bar on the left.
    pub fn rtl(mut self, is_rtl: bool) -> Self {
        self.is_rtl = is_rtl;
        self
    }

    /// The colour of the line inside the edge while the area has the focus from
    /// the keyboard.
    pub fn focus_ring(mut self, color: Hsla) -> Self {
        self.ring = Some(color);
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.child = Some(child.into_any_element());
        self
    }

    fn is_vertical(&self) -> bool {
        self.axis == Axis::Vertical
    }

    /// What the area does not use goes to what is around it.
    fn listen_to_wheel(&self, hitbox: &Hitbox, window: &mut Window) {
        let axis = self.axis;
        let hitbox = hitbox.clone();
        let handle = self.state.0.handle.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if !phase.bubble() || !hitbox.should_handle_scroll(window) {
                return;
            }
            let delta = event.delta.pixel_delta(window.line_height());
            if delta.along(axis).abs() < delta.along(axis.invert()).abs() {
                return;
            }
            let at = handle.offset().along(axis);
            let end = -handle.max_offset().along(axis);
            let target = (at + delta.along(axis)).clamp(end.min(px(0.)), px(0.));
            if target != at {
                handle.set_offset(handle.offset().apply_along(axis, |_| target));
                cx.stop_propagation();
                window.refresh();
            }
        });
    }

    /// The part of the area that shows content, and the bar beside or below it.
    fn split(&self, bounds: Bounds<Pixels>, bar: f32) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let bar = px(bar);
        let Bounds {
            origin,
            size: whole,
        } = bounds;
        if !self.is_vertical() {
            let height = (whole.height - bar).max(px(0.));
            let below = Bounds::new(origin + point(px(0.), height), size(whole.width, bar));
            return (Bounds::new(origin, size(whole.width, height)), below);
        }
        let shown = size((whole.width - bar).max(px(0.)), whole.height);
        let (at, beside) = if self.is_rtl {
            (bar, px(0.))
        } else {
            (px(0.), shown.width)
        };
        (
            Bounds::new(origin + point(at, px(0.)), shown),
            Bounds::new(origin + point(beside, px(0.)), size(bar, whole.height)),
        )
    }
}

pub struct Laid {
    region: AnyElement,
    content: Rc<Cell<Option<LayoutId>>>,
}

pub struct Placed {
    /// Around content and bar.
    whole: Hitbox,
    bar: Option<Bar>,
}

struct Bar {
    bounds: Bounds<Pixels>,
    sizes: Sizes,
    rail: Rail,
    track: AnyElement,
    hitbox: Hitbox,
}

impl Element for ScrollArea {
    type RequestLayoutState = Laid;
    type PrepaintState = Placed;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Laid) {
        let is_vertical = self.is_vertical();
        let content = Rc::new(Cell::new(None));
        let child = self.child.take().map(|child| Content {
            child,
            id: content.clone(),
        });
        let overflows = self.state.0.handle.max_offset().along(self.axis) > px(0.);
        let mut region = div()
            .id(self.id.clone())
            .flex()
            .map(|it| {
                if is_vertical {
                    it.flex_col()
                } else {
                    it.flex_row()
                }
            })
            .min_h_0()
            .w_full()
            .map(|it| {
                if self.fills_height {
                    it.h_full()
                } else {
                    it.max_h_full()
                }
            })
            .overflow_hidden()
            .track_scroll(&self.state.0.handle)
            .track_focus(&self.state.0.focus)
            .when(overflows, |region| region.tab_index(0))
            .on_key_down({
                let handle = self.state.0.handle.clone();
                move |event, window, cx| {
                    if scroll_by_key(event, &handle, is_vertical) {
                        cx.stop_propagation();
                        window.refresh();
                    }
                }
            })
            .children(child)
            .into_any_element();
        let region_id = region.request_layout(window, cx);
        // A bar below makes an area higher that is as high as its content.
        let below = Sizes::of(self.width)
            .filter(|_| !is_vertical && self.state.has_bar())
            .map_or(0., |sizes| sizes.bar);
        let around = StyleRefinement::default()
            .flex()
            .flex_col()
            .min_h_0()
            .w_full()
            .pb(px(below));
        let around = if self.fills_height {
            around.h_full()
        } else {
            around
        };
        let mut style = Style::default();
        style.refine(&around);
        let id = window.request_layout(style, [region_id], cx);
        (id, Laid { region, content })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) -> Placed {
        let whole = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        // GPUI keeps layouts from frame to frame, so the last one can be for the room beside a bar.
        let room = bounds.size.map(AvailableSpace::Definite);
        laid.region.layout_as_root(room, window, cx);
        let content = laid.content.get();
        let content = content
            .map(|id| window.layout_bounds(id).size)
            .unwrap_or_default();
        let is_too_long = content.along(self.axis) > bounds.size.along(self.axis);
        let sizes = Sizes::of(self.width).filter(|_| is_too_long);
        if self.state.0.has_bar.replace(sizes.is_some()) != sizes.is_some() && !self.is_vertical() {
            window.request_animation_frame();
        }
        let Some(sizes) = sizes else {
            laid.region.prepaint(window, cx);
            return Placed { whole, bar: None };
        };
        let (shown, bar) = self.split(bounds, sizes.bar);
        let room = shown.size.map(AvailableSpace::Definite);
        laid.region.layout_as_root(room, window, cx);
        window.with_element_offset(shown.origin - bounds.origin, |window| {
            laid.region.prepaint(window, cx);
        });
        let handle = &self.state.0.handle;
        let rail = Rail::new(
            sizes,
            bar.size.along(self.axis).into(),
            f32::from(-handle.offset().along(self.axis)),
            handle.max_offset().along(self.axis).into(),
        );
        let hitbox = window.insert_hitbox(bar, HitboxBehavior::BlockMouseExceptScroll);
        let mut track = round_clip(div().size_full().bg(Palette::of(self.colors).track))
            .debug_selector(|| "scrollbar".into())
            .into_any_element();
        let room = bar.size.map(AvailableSpace::Definite);
        track.prepaint_as_root(bar.origin, room, window, cx);
        Placed {
            whole,
            bar: Some(Bar {
                bounds: bar,
                sizes,
                rail,
                track,
                hitbox,
            }),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        placed: &mut Placed,
        window: &mut Window,
        cx: &mut App,
    ) {
        laid.region.paint(window, cx);
        if let Some(bar) = &mut placed.bar {
            bar.track.paint(window, cx);
            bar.paint(self.axis, Palette::of(self.colors), window);
        }
        let shows_ring = self.state.0.focus.is_focused(window) && window.last_input_was_keyboard();
        if let Some(color) = self.ring.filter(|_| shows_ring) {
            let ring = outline(bounds, color, BorderStyle::Solid).border_widths(px(2.));
            window.paint_quad(ring);
        }
        self.listen_to_wheel(&placed.whole, window);
    }
}

impl Bar {
    fn paint(&self, axis: Axis, palette: Palette, window: &mut Window) {
        let Rail {
            length,
            button,
            thumb,
        } = self.rail;
        if let Some((start, thumb)) = thumb {
            let across = self.sizes.thumb;
            let start = place(axis, (self.sizes.bar - across) / 2., start);
            let along = place(axis, across, thumb);
            let bounds = Bounds::new(self.bounds.origin + start, size(along.x, along.y));
            window.paint_quad(fill(bounds, palette.thumb).corner_radii(px(across / 2.)));
        }
        let arrow = Arrow::of(self.sizes, false);
        let middle = self.sizes.bar / 2.;
        for is_back in [true, false] {
            let at = |across: f32, along: f32| {
                // A button that has less room keeps the outer part of its arrow.
                let along = if is_back {
                    button - along
                } else {
                    length - button + along
                };
                self.bounds.origin + place(axis, middle + across, along)
            };
            arrow.paint(at, palette.thumb, window);
        }
    }
}

/// How far an arrow key scrolls.
const LINE: f32 = 40.;

/// Whether the key moved the content.
fn scroll_by_key(event: &KeyDownEvent, handle: &ScrollHandle, is_vertical: bool) -> bool {
    if event.keystroke.modifiers.modified() {
        return false;
    }
    let (page, end) = if is_vertical {
        (handle.bounds().size.height, handle.max_offset().y)
    } else {
        (handle.bounds().size.width, handle.max_offset().x)
    };
    let offset = handle.offset();
    let at = -if is_vertical { offset.y } else { offset.x };
    let target = match (event.keystroke.key.as_str(), is_vertical) {
        ("down", true) | ("right", false) => at + px(LINE),
        ("up", true) | ("left", false) => at - px(LINE),
        ("pagedown", true) => at + page * 0.9,
        ("pageup", true) => at - page * 0.9,
        ("home", true) => px(0.),
        ("end", true) => end,
        _ => return false,
    };
    let target = target.clamp(px(0.), end.max(px(0.)));
    if target == at {
        return false;
    }
    handle.set_offset(if is_vertical {
        point(offset.x, -target)
    } else {
        point(-target, offset.y)
    });
    true
}

/// `across` the bar and `along` it, as a point.
fn place(axis: Axis, across: f32, along: f32) -> Point<Pixels> {
    match axis {
        Axis::Vertical => point(px(across), px(along)),
        Axis::Horizontal => point(px(along), px(across)),
    }
}

/// The triangle on a button. It points away from the track.
struct Arrow {
    /// Half of the wide side.
    half: f32,
    /// Where the wide side and the tip are, from the end at the track.
    from: f32,
    to: f32,
}

impl Arrow {
    fn of(sizes: Sizes, is_pressed: bool) -> Self {
        let is_auto = sizes.button > 12.;
        let (half, from, to) = match (is_auto, is_pressed) {
            (true, false) => (4., 6., 12.),
            (true, true) => (3.5, 6.2, 11.7),
            (false, false) => (2.6, 4.1, 8.),
            (false, true) => (2.6, 3.9, 8.),
        };
        Self { half, from, to }
    }

    fn paint(&self, at: impl Fn(f32, f32) -> Point<Pixels>, color: Hsla, window: &mut Window) {
        let Self { half, from, to } = *self;
        let height = to - from;
        let mut path = PathBuilder::fill();
        path.move_to(at(-half * 0.85, from));
        path.line_to(at(half * 0.85, from));
        path.curve_to(at(half * 0.95, from + height * 0.2), at(half * 1.12, from));
        path.line_to(at(half * 0.25, to - height * 0.08));
        path.curve_to(
            at(-half * 0.25, to - height * 0.08),
            at(0., to + height * 0.08),
        );
        path.line_to(at(-half * 0.95, from + height * 0.2));
        path.curve_to(at(-half * 0.85, from), at(-half * 1.12, from));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

/// The content of an area, whose size the area reads after the layout.
struct Content {
    child: AnyElement,
    id: Rc<Cell<Option<LayoutId>>>,
}

impl Element for Content {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.child.request_layout(window, cx);
        self.id.set(Some(id));
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
