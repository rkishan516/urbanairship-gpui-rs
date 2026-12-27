//! An area that shows a part of its content, with the scroll bar of a browser.
//!
//! The bar takes its room from the content only once the content is too long, so
//! the content then gets narrower and its text wraps again.

mod bar;
mod caret;
mod in_field;
mod keys;
mod motion;
mod state;

use std::panic::Location;
use std::rc::Rc;

use gpui::{
    Along, AnyElement, App, AvailableSpace, Axis, Bounds, ContentMask, Corners, CursorStyle,
    Element, ElementId, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    InteractiveElement, IntoElement, KeyContext, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PathBuilder, Pixels, Point,
    Refineable, ScrollDelta, ScrollEvent, StatefulInteractiveElement, Style, StyleRefinement,
    Styled, Window, div, fill, point, prelude::FluentBuilder, px, size,
};

use crate::focus::{forget_focused_first, shows_focus_ring, wants_to_show};
use crate::focus_ring::FocusRing;
use crate::round_clip::round_clip;
use crate::scroll_style::{ScrollbarColors, ScrollbarWidth};
use crate::text_input::CONTEXT;
use bar::{Palette, Part, Rail, Sizes};
use keys::{Focused, Step, way_to_show};

pub(crate) use caret::{WantedCaret, show_caret};
pub(crate) use in_field::{FieldBar, LaidBar};
pub(crate) use keys::IDLE;
pub use state::ScrollState;
use state::{Inner, Press};

/// A line of the wheel. Chromium on Windows scrolls 100 pixels for a notch of three.
const WHEEL_LINE: Pixels = px(100. / 3.);

/// What the left button did on a scroll bar, and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarPress {
    Down(Point<Pixels>),
    /// The end of a press that began on the bar.
    Up(Point<Pixels>),
}

pub(crate) type BarHandler = Rc<dyn Fn(&BarPress, &mut Window, &mut App)>;

/// An area that scrolls along one axis.
pub struct ScrollArea {
    id: ElementId,
    state: ScrollState,
    axis: Axis,
    width: ScrollbarWidth,
    colors: Option<ScrollbarColors>,
    fills_height: bool,
    is_rtl: bool,
    ring: FocusRing,
    on_bar: Option<BarHandler>,
    goes_first: bool,
    is_too_long: Option<Rc<dyn Fn() -> Option<bool>>>,
    is_panel: bool,
    can_use: bool,
    child: Option<AnyElement>,
}

impl ScrollArea {
    /// Moves the content on, so ask `state` where it is after this.
    pub fn new(
        id: impl Into<ElementId>,
        axis: Axis,
        state: &ScrollState,
        window: &Window,
        cx: &App,
    ) -> Self {
        state.0.advance(axis, window, cx);
        Self {
            id: id.into(),
            state: state.clone(),
            axis,
            width: ScrollbarWidth::default(),
            colors: None,
            fills_height: false,
            is_rtl: false,
            ring: FocusRing::None,
            on_bar: None,
            goes_first: false,
            is_too_long: None,
            is_panel: false,
            can_use: true,
            child: None,
        }
    }

    /// Hears of presses on the bar, which keeps them from everything around the area.
    pub fn on_bar(mut self, handler: impl Fn(&BarPress, &mut Window, &mut App) + 'static) -> Self {
        self.on_bar = Some(Rc::new(handler));
        self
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

    /// Whether text runs from right to left. That puts a vertical bar on the left, and a row
    /// starts at its right end.
    pub fn rtl(mut self, is_rtl: bool) -> Self {
        self.is_rtl = is_rtl;
        self
    }

    /// What shows that the area has the keyboard focus, over the bar and below the content.
    pub fn focus_ring(mut self, ring: impl Into<FocusRing>) -> Self {
        self.ring = ring.into();
        self
    }

    /// Takes the wheel over a text field in the content before the field does, as the scroll
    /// views of the Web SDK do. In a plain web page the field goes first.
    pub fn wheel_before_fields(mut self, goes_first: bool) -> Self {
        self.goes_first = goes_first;
        self
    }

    /// Says whether the content is longer than the area, for a layout that knows it better than
    /// GPUI, which puts edges on whole pixels. It is asked when the area has its place.
    pub fn is_too_long(mut self, is_too_long: impl Fn() -> Option<bool> + 'static) -> Self {
        self.is_too_long = Some(Rc::new(is_too_long));
        self
    }

    /// The area is all of a box that has the focus of `state` itself, and that gets wider by the
    /// bar if its content says how wide it is.
    pub fn fills_panel(mut self, is_panel: bool) -> Self {
        self.is_panel = is_panel;
        self
    }

    /// Whether the user can scroll the area. Otherwise it has no bar and moves only to show what
    /// gets the focus, like `overflow: hidden` in CSS.
    pub fn can_use(mut self, can_use: bool) -> Self {
        self.can_use = can_use;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.child = Some(child.into_any_element());
        self
    }

    fn is_vertical(&self) -> bool {
        self.axis == Axis::Vertical
    }

    fn sizes(&self) -> Option<Sizes> {
        Sizes::of(self.width).filter(|_| self.can_use)
    }

    /// Whether the layout says that the content is longer than the area.
    fn told(&self) -> Option<bool> {
        self.is_too_long.as_ref().and_then(|it| it())
    }

    fn listen_to_keys(&self, window: &mut Window) {
        if self.state.0.focus.is_focused(window) {
            let mut context = KeyContext::default();
            context.add(IDLE);
            window.set_key_context(context);
        }
        let (state, axis) = (self.state.0.clone(), self.axis);
        window.on_key_event(move |event: &KeyDownEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let key = &event.keystroke;
            let step = Step::of_key(&key.key, key.modifiers, axis, focused(window));
            if step.is_some_and(|step| state.step(axis, step, window, cx)) {
                cx.stop_propagation();
            }
        });
    }

    /// Lays out the content for painting, and brings a control in it into view that
    /// has just got the focus, and the caret of a field when it is used. The content moves
    /// with the next frame.
    fn place(
        &mut self,
        region: &mut AnyElement,
        shown: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // One of an element before this area.
        let earlier = window.take_autoscroll();
        let earlier_caret = caret::replace(None, cx);
        let gone = self.state.0.gone(self.axis);
        region.prepaint(window, cx);
        if self.is_rtl && !self.is_vertical() {
            self.state.0.hold_end(self.axis, gone);
        }
        // From here on and not from the region, as the content is in this element.
        window.set_focus_handle(&self.state.0.focus, cx);
        let offset = self.state.0.handle.offset();
        window.with_content_mask(self.mask(), |window| {
            window.with_element_offset(offset, |window| {
                if let Some(child) = &mut self.child {
                    child.prepaint(window, cx);
                }
            });
        });
        let state = &self.state.0;
        let is_new = state.has_new_focus(window, cx);
        let start = state.gone(self.axis);
        if let Some(mut control) = window.take_autoscroll() {
            let along = |at: Point<Pixels>| f32::from((at - shown.origin).along(self.axis));
            let (start, end) = (along(control.origin), along(control.bottom_right()));
            let way = way_to_show(start, end, shown.size.along(self.axis).into());
            let before = state.gone(self.axis);
            if is_new && way != 0. && state.jump(self.axis, way, window) {
                window.request_animation_frame();
                let moved = px(state.gone(self.axis) - before);
                control.origin = control.origin.apply_along(self.axis, |at| at - moved);
            }
            window.request_autoscroll(control);
        } else if !self.is_panel && wants_to_show(&state.focus, window, cx) {
            window.request_autoscroll(shown);
        } else if let Some(earlier) = earlier {
            window.request_autoscroll(earlier);
        }
        let mut caret = caret::replace(earlier_caret, cx);
        if let Some(wanted) = &mut caret {
            let mut moved = state.gone(self.axis) - start;
            *wanted = wanted.after(self.axis, moved);
            let way = wanted.way(self.axis, shown);
            if way != 0. && state.jump(self.axis, way, window) {
                window.request_animation_frame();
                moved = state.gone(self.axis) - start - moved;
                *wanted = wanted.after(self.axis, moved);
            }
            caret::show_caret(*wanted, cx);
        }
    }

    /// The place of the region as it is painted.
    fn mask(&self) -> Option<ContentMask<Pixels>> {
        let bounds = self.state.0.handle.bounds();
        Some(ContentMask { bounds })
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
    /// What scrolls, holds the focus and measures. The content is not in it, but drawn from the
    /// area, as each `div` around it takes a debug build far down the stack.
    region: AnyElement,
    content: Option<LayoutId>,
}

pub struct Placed {
    /// Around content and bar.
    whole: Hitbox,
    /// With the plate below it.
    bar: Option<(AnyElement, Bar)>,
}

#[derive(Clone)]
struct Bar {
    bounds: Bounds<Pixels>,
    sizes: Sizes,
    rail: Rail,
    hitbox: Hitbox,
}

impl Element for ScrollArea {
    type RequestLayoutState = Laid;
    type PrepaintState = Placed;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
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
        let child = self.child.as_mut();
        let content = child.map(|child| child.request_layout(window, cx));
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
            .when(!self.is_panel, |it| {
                it.track_focus(&self.state.0.focus.clone().tab_stop(true))
            })
            .children(content.map(Room))
            .into_any_element();
        let region_id = region.request_layout(window, cx);
        // A bar below makes an area higher that is as high as its content.
        let bar = |has_bar| self.sizes().filter(|_| has_bar).map_or(0., |it| it.bar);
        let below = bar(!is_vertical && self.state.has_bar());
        let beside = bar(is_vertical && self.is_panel && self.told() == Some(true));
        let around = StyleRefinement::default()
            .flex()
            .flex_col()
            .min_h_0()
            .w_full()
            .pb(px(below))
            .pr(px(beside));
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
        let content = laid
            .content
            .map(|id| window.layout_bounds(id).size)
            .unwrap_or_default();
        // A browser has nothing to scroll to in content without an area.
        let is_too_long = self
            .told()
            .unwrap_or_else(|| content.along(self.axis) > bounds.size.along(self.axis))
            && content.along(self.axis.invert()) > px(0.);
        let sizes = self.sizes().filter(|_| is_too_long);
        if self.state.has_bar() != sizes.is_some() && !self.is_vertical() {
            window.request_animation_frame();
        }
        let Some(sizes) = sizes else {
            self.state.0.forget_bar();
            self.place(&mut laid.region, bounds, window, cx);
            return Placed { whole, bar: None };
        };
        let (shown, bar) = self.split(bounds, sizes.bar);
        let room = shown.size.map(AvailableSpace::Definite);
        laid.region.layout_as_root(room, window, cx);
        window.with_element_offset(shown.origin - bounds.origin, |window| {
            self.place(&mut laid.region, shown, window, cx);
        });
        let palette = Palette::of(self.colors);
        let bar = Bar::lay(self.axis, &self.state.0, bar, sizes, palette, window, cx);
        Placed {
            whole,
            bar: Some(bar),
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
        forget_focused_first(window, cx);
        // Before the content, so that an area inside this one hears of an event first.
        if self.can_use {
            listen_to_wheel(self.axis, &self.state.0, &placed.whole, Vec::new(), window);
            self.listen_to_keys(window);
        }
        let bar = placed.bar.as_mut().map(|(track, bar)| {
            track.paint(window, cx);
            let active = bar.active(self.axis, &self.state.0, window);
            bar.paint(self.axis, Palette::of(self.colors), active, window);
            (bar, active)
        });
        if shows_focus_ring(&self.id, &self.state.0.focus, window, cx) {
            self.ring
                .paint(bounds, Corners::default(), false, 1., window);
        }
        laid.region.paint(window, cx);
        window.with_content_mask(self.mask(), |window| match &mut self.child {
            Some(child) if self.goes_first => {
                in_field::paint_first(self.axis, &self.state.0, child, window, cx);
            }
            Some(child) => child.paint(window, cx),
            None => {}
        });
        if let Some((bar, active)) = bar {
            let on_bar = self.on_bar.clone();
            bar.listen_to_pointer(self.axis, &self.state.0, active, on_bar, window);
        }
    }
}

/// What the area does not use goes to what is around it. What one of `first` can
/// use does so at once.
fn listen_to_wheel(
    axis: Axis,
    state: &Rc<Inner>,
    hitbox: &Hitbox,
    first: Vec<(Axis, Rc<Inner>)>,
    window: &mut Window,
) {
    let hitbox = hitbox.clone();
    let state = state.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if !phase.bubble() || !hitbox.should_handle_scroll(window) {
            return;
        }
        let delta = event.delta.pixel_delta(WHEEL_LINE);
        let way = |axis: Axis| {
            let is_across = delta.along(axis).abs() < delta.along(axis.invert()).abs();
            (!is_across).then(|| f32::from(-delta.along(axis)))
        };
        let goes_first = |(axis, area): &(Axis, Rc<Inner>)| {
            way(*axis).is_some_and(|way| area.can_glide(*axis, way))
        };
        let Some(way) = way(axis).filter(|_| !first.iter().any(goes_first)) else {
            return;
        };
        let is_used = match event.delta {
            ScrollDelta::Lines(_) => state.glide(axis, way, window, cx),
            ScrollDelta::Pixels(_) => state.jump(axis, way, window),
        };
        if is_used {
            cx.stop_propagation();
        }
    });
}

impl Bar {
    /// The bar in `bounds`, and the plate to paint below it.
    fn lay(
        axis: Axis,
        state: &Inner,
        bounds: Bounds<Pixels>,
        sizes: Sizes,
        palette: Palette,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, Self) {
        let length = bounds.size.along(axis).into();
        let rail = Rail::new(sizes, length, state.gone(axis), state.range(axis));
        state.rail.set(Some(rail));
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll);
        let mut plate = round_clip(div().size_full().bg(palette.track))
            .debug_selector(|| "scrollbar".into())
            .into_any_element();
        let room = bounds.size.map(AvailableSpace::Definite);
        plate.prepaint_as_root(bounds.origin, room, window, cx);
        let bar = Self {
            bounds,
            sizes,
            rail,
            hitbox,
        };
        (plate, bar)
    }

    /// What is under the pointer or pressed, and whether it is pressed.
    fn active(&self, axis: Axis, state: &Inner, window: &Window) -> Option<(Part, bool)> {
        let pointer = f32::from((window.mouse_position() - self.bounds.origin).along(axis));
        let hovered = self.rail.part_at(pointer);
        let hovered = hovered.filter(|_| self.hitbox.is_hovered(window));
        match state.press.get() {
            Some(Press::Drag { .. }) => Some((Part::Thumb, true)),
            Some(Press::Held { part, .. }) => hovered.map(|it| (it, it == part)),
            Some(Press::Idle) | None => hovered.map(|it| (it, false)),
        }
    }

    fn paint(
        &self,
        axis: Axis,
        palette: Palette,
        active: Option<(Part, bool)>,
        window: &mut Window,
    ) {
        let Rail {
            length,
            button,
            thumb,
            ..
        } = self.rail;
        let color = |part| match active {
            Some((it, _)) if it == part => palette.active,
            _ => palette.thumb,
        };
        if let Some((start, thumb)) = thumb {
            let across = self.sizes.thumb;
            let start = place(axis, (self.sizes.bar - across) / 2., start);
            let along = place(axis, across, thumb);
            let bounds = Bounds::new(self.bounds.origin + start, size(along.x, along.y));
            window.paint_quad(fill(bounds, color(Part::Thumb)).corner_radii(px(across / 2.)));
        }
        let middle = self.sizes.bar / 2.;
        for part in [Part::Back, Part::Forward] {
            let at = |across: f32, along: f32| {
                // A button that has less room keeps the outer part of its arrow.
                let along = if part == Part::Back {
                    button - along
                } else {
                    length - button + along
                };
                self.bounds.origin + place(axis, middle + across, along)
            };
            let arrow = Arrow::of(self.sizes, active == Some((part, true)));
            arrow.paint(at, color(part), window);
        }
    }

    fn listen_to_pointer(
        &self,
        axis: Axis,
        state: &Rc<Inner>,
        active: Option<(Part, bool)>,
        on_bar: Option<BarHandler>,
        window: &mut Window,
    ) {
        window.set_cursor_style(CursorStyle::Arrow, &self.hitbox);
        let bounds = self.bounds;
        let along = move |at: Point<Pixels>| f32::from((at - bounds.origin).along(axis));
        window.on_mouse_event({
            let (state, hitbox) = (state.clone(), self.hitbox.clone());
            let on_bar = on_bar.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || !hitbox.is_hovered(window) {
                    return;
                }
                cx.stop_propagation();
                window.focus(&state.focus, cx);
                if event.button == MouseButton::Left {
                    state.press(axis, along(event.position), window, cx);
                    if let Some(on_bar) = &on_bar {
                        on_bar(&BarPress::Down(event.position), window, cx);
                    }
                }
            }
        });
        // Before all others, as the pointer belongs to the bar until the button is up.
        window.on_mouse_event({
            let (state, bar) = (state.clone(), self.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                if state.press.get().is_some() {
                    cx.stop_propagation();
                    if event.pressed_button == Some(MouseButton::Left) {
                        let across = axis.invert();
                        let at = event.position.along(across);
                        let start = bounds.origin.along(across);
                        let width = bounds.size.along(across);
                        let beside = (start - at).max(at - start - width);
                        state.follow(
                            axis,
                            along(event.position),
                            beside.into(),
                            width.into(),
                            window,
                        );
                        return;
                    }
                    state.press.take();
                }
                if bar.active(axis, &state, window) != active {
                    window.refresh();
                }
            }
        });
        window.on_mouse_event({
            let state = state.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                let is_left = event.button == MouseButton::Left;
                if phase.capture() && is_left && state.press.take().is_some() {
                    cx.stop_propagation();
                    window.refresh();
                    if let Some(on_bar) = &on_bar {
                        on_bar(&BarPress::Up(event.position), window, cx);
                    }
                }
            }
        });
    }
}

/// What has the focus, for a key that the area hears.
fn focused(window: &Window) -> Focused {
    match window.context_stack().last() {
        Some(context) if context.contains(IDLE) => Focused::Idle,
        Some(context) if context.contains(CONTEXT) => Focused::TextInput,
        _ => Focused::Control,
    }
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

/// Takes the room of something that is laid out already and drawn elsewhere.
struct Room(LayoutId);

impl Element for Room {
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
        _: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        (self.0, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}
