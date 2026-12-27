//! Where a scene is on screen: over the window, at an edge of it, or in the
//! element that holds it.

mod banner;
mod embedded;
mod modal;
mod passable;
mod transition;

use std::rc::Rc;

use airship_layout::model::{
    AccessibilityActionKind, Border, ConstrainedSize, Dimension, LayoutColor, Margin, NodeId,
    Presentation, Shadow, Size,
};
use airship_layout::report::Resolution;
use airship_layout::scene::SceneEvent;
use airship_ui::{
    FocusRing, RoundClip, ScrollArea, focus_ring_layer, round_clip, shows_focus_ring,
};
use gpui::{
    Anchored, AnyElement, App, Axis, Bounds, Context, Corners, Div, FocusHandle, Hsla,
    KeyDownEvent, Length, Modifiers, MouseButton, MouseDownEvent, Pixels, Stateful, Window,
    anchored, canvas, div, point, prelude::*, px, relative,
};

pub(crate) use banner::BannerMotion;
pub(crate) use transition::ease;

use crate::draw::{Limits, PanelRoom, PanelScroll, SceneWidth, can_scroll};
use crate::scene_view::{Phase, PressOn, SceneView};
use crate::style::{self, Extent, Shrink, Sides, Slot};

/// Where the user pressed last beside the controls of a banner or an embedded scene. As on the
/// web, the tab key goes on from there.
pub(crate) struct PressedPlace {
    /// `None` is the panel itself.
    view: Option<NodeId>,
    /// No tab stop.
    focus: FocusHandle,
}

impl PressedPlace {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            view: None,
            focus: cx.focus_handle().tab_stop(false),
        }
    }
}

/// The box that a placement puts around the layout.
struct Panel {
    size: ConstrainedSize,
    border: Border,
    background: Option<LayoutColor>,
    shadow: Option<Shadow>,
    /// Whether a percentage of the height means something here.
    has_height: bool,
    /// The window that it measures itself against. An embedded scene has the
    /// room that the app gives it.
    room: Option<Room>,
    place: PanelRoom,
}

/// The window, and what a placement keeps clear of it.
#[derive(Clone, Copy)]
struct Room {
    window: gpui::Size<Pixels>,
    margin: Margin,
}

impl Room {
    fn across(self) -> Side {
        let margin = self.margin.start.max(0.) + self.margin.end.max(0.);
        Side::new(self.window.width, margin)
    }

    fn down(self) -> Side {
        let margin = self.margin.top.max(0.) + self.margin.bottom.max(0.);
        Side::new(self.window.height, margin)
    }
}

/// One direction of a [`Room`].
#[derive(Clone, Copy)]
struct Side {
    whole: Pixels,
    margin: Pixels,
}

impl Side {
    fn new(whole: Pixels, margin: f64) -> Self {
        Self {
            whole,
            margin: style::points(margin),
        }
    }

    /// What the margin leaves of the window.
    fn free(self) -> Pixels {
        (self.whole - self.margin).max(px(0.))
    }

    /// A part of the window covers the panel with its margin, as a part of a
    /// container covers an item with its margin.
    fn part(self, part: f32) -> Pixels {
        (self.whole * part - self.margin).clamp(px(0.), self.free())
    }

    fn extent(self, extent: Extent) -> Extent {
        match extent {
            Extent::Part(part) => Extent::Points(self.part(part).into()),
            other => other,
        }
    }

    /// The same as a part of the window, because GPUI rounds a length to whole pixels.
    fn exact(self, extent: Extent) -> Extent {
        self.share(extent).map_or(Extent::Hug, Extent::Part)
    }

    fn length(self, extent: Extent) -> Option<f32> {
        match self.extent(extent) {
            Extent::Points(length) => Some(length),
            Extent::Part(_) | Extent::Hug => None,
        }
    }

    fn part_of_window(self, length: f32) -> f32 {
        length / f32::from(self.whole).max(1.)
    }

    /// The part of the whole window that this is, if the content does not say it.
    fn share(self, extent: Extent) -> Option<f32> {
        Some(self.part_of_window(self.length(extent)?))
    }

    fn limits(self, least: Option<Dimension>, most: Option<Dimension>) -> Limits {
        let limit = |it: Option<Dimension>| self.length(Extent::new(it?, true));
        let none = Limits::default();
        Limits {
            least: limit(least).map_or(none.least, |it| it.min(self.free().into())),
            most: limit(most).unwrap_or(none.most),
        }
    }
}

impl SceneView {
    pub(crate) fn present(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.state.layout().clone();
        let environment = self.state.environment();
        match &layout.presentation {
            Presentation::Modal(modal) => {
                let placement = modal.placements.resolve(environment);
                self.present_modal(modal, placement, window, cx)
            }
            Presentation::Banner(banner) => {
                let placement = banner.placements.resolve(environment);
                self.present_banner(placement, window, cx)
            }
            Presentation::Embedded(embedded) => {
                let placement = embedded.placements.resolve(environment);
                self.present_embedded(placement, window, cx)
            }
        }
    }

    pub(crate) fn is_banner(&self) -> bool {
        matches!(self.state.layout().presentation, Presentation::Banner(_))
    }

    /// Whether the scene keeps the user from the app until it is closed.
    pub(crate) fn takes_window(&self) -> bool {
        let Presentation::Modal(modal) = &self.state.layout().presentation else {
            return false;
        };
        let placement = modal.placements.resolve(self.state.environment());
        !placement.web.ignore_shade
    }

    /// The layout in its box, with the keys that work everywhere in it.
    fn draw_panel(
        &mut self,
        mut panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RoundClip<Stateful<Div>> {
        let size = &panel.size;
        let outer = Size {
            width: size.width,
            height: size.height,
            aspect_ratio: size.aspect_ratio,
        };
        let mut parent = Slot::FILL;
        if !panel.has_height {
            parent.height = Extent::Hug;
        }
        let mut slot = Slot::new(outer, parent);
        let mut drawn = slot;
        if let Some(room) = panel.room {
            let (across, down) = (room.across(), room.down());
            panel.place.share = gpui::size(across.share(slot.width), down.share(slot.height));
            panel.place.limits = gpui::size(
                across.limits(size.min_width, size.max_width),
                down.limits(size.min_height, size.max_height),
            );
            drawn.width = across.exact(slot.width);
            drawn.height = down.exact(slot.height);
            slot.width = across.extent(slot.width);
            slot.height = down.extent(slot.height);
        }
        let scene = match (slot.width, panel.room) {
            (width, Some(room)) => {
                let across = room.across();
                let free = f32::from(across.free());
                let width = match width {
                    Extent::Points(width) => width.min(free),
                    Extent::Part(_) | Extent::Hug => free,
                };
                let width = panel.place.limits.width.hold(width);
                let border = 2. * panel.border.stroke_width.unwrap_or(0.).max(0.) as f32;
                SceneWidth::Known((width - border).max(0.))
            }
            (_, None) => SceneWidth::OfHost(window.viewport_size().width.into()),
        };
        let view = self.state.layout().view.clone();
        let hugs = !slot.within_wrapper().height.is_known();
        // In the Web SDK, a layout can make its box higher than the window. What scrolls in the
        // layout takes the room that the rest of it leaves.
        let outgrows_window = hugs && panel.room.is_some();
        if outgrows_window && size.max_height.is_some() {
            panel.place.scroll = Some(self.panel_scroll());
        }
        let scroll = panel.place.scroll.clone();
        self.cuts_panel = scroll.is_some();
        let corners = panel.border.corners();
        let border_width = panel.border.stroke_width.unwrap_or(0.).max(0.);
        let limits_down = panel.place.limits.height;
        (self.grid_widths).begin(scene, panel.place, style::points(border_width));
        let mut inside = slot
            .within_wrapper()
            .with_corners(style::inside_border(corners, border_width));
        if let (Extent::Points(height), Some(_)) = (slot.height, panel.room) {
            inside.points_high = Some(limits_down.hold(height));
            inside = inside.less_high(2. * border_width);
        }
        let background = panel.background.as_ref();
        let background = background.map(|it| style::hsla(self.state.color(it)));
        inside.behind = background.filter(Hsla::is_opaque);
        if hugs && !outgrows_window && can_scroll(&view) {
            inside.shrink = Shrink::ToRoom;
        }
        if scroll.is_some() && self.is_banner() && self.panel_scroll.has_bar() {
            inside.corners = Sides {
                top: true,
                bottom: true,
                left: !self.is_rtl(),
                right: self.is_rtl(),
            }
            .corners(inside.corners);
        }
        let content = self.draw(&view, inside, window, cx);
        let content = match scroll {
            Some(scroll) => content.map(|it| self.draw_panel_scroll(scroll, it, window, cx)),
            None => content,
        };

        let mut element = div()
            .id("panel")
            .debug_selector(|| "panel".into())
            .relative()
            .flex()
            .flex_col();
        element = style::round(drawn.apply(element), corners);
        let limits = element.style();
        let within_width = |it| limit(it, panel.room.map(Room::across));
        let within_height = |it| limit(it, panel.room.map(Room::down));
        let whole = Dimension::Percent(100.);
        limits.min_size.width = size.min_width.and_then(within_width);
        limits.min_size.height = size.min_height.and_then(within_height);
        limits.max_size.width = (size.max_width.and_then(within_width)).or(within_width(whole));
        let most = size.max_height.and_then(within_height);
        limits.max_size.height = match (size.max_height, panel.room) {
            (Some(Dimension::Points(value)), Some(room)) if outgrows_window => {
                Some(relative(room.down().part_of_window(value as f32)).into())
            }
            _ if outgrows_window => most,
            _ => most.or(within_height(whole)),
        };
        let border = style::points(border_width);
        if let Some(color) = background {
            element = element.bg(color);
        }
        element = style::outline(element, &panel.border, &self.state);
        let shadow = panel.shadow.as_ref();
        if let Some(shadow) = shadow.and_then(|it| style::shadow(it, &self.state)) {
            element = element.shadow(vec![shadow]);
        }
        let ring = self.panel_ring(window, cx);
        let radii = Corners {
            top_left: style::points(corners.top_left),
            top_right: style::points(corners.top_right),
            bottom_right: style::points(corners.bottom_right),
            bottom_left: style::points(corners.bottom_left),
        };
        // The content covers what is inside the edge, as in a browser.
        let element = element
            .overflow_hidden()
            .children(ring.map(|ring| focus_ring_layer(ring, radii, border)))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                this.is_press_taken = false;
                this.texts.press = PressOn::Nothing;
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press_text))
            .child(self.measure_frame(cx))
            .child(self.follow_selection(cx))
            .children(self.pressed_place(None))
            .children(content)
            .child(self.follow_presses(cx));
        round_clip(element).focus_ring_outside(ring)
    }

    /// How the panel scrolls if its layout is higher than the panel can be. As on the web, only a
    /// banner has a bar then.
    fn panel_scroll(&self) -> PanelScroll {
        PanelScroll {
            state: self.panel_scroll.clone(),
            bar: if self.is_banner() {
                self.bar_width()
            } else {
                0.
            },
            is_rtl: self.is_rtl(),
            is_too_long: Rc::default(),
        }
    }

    fn draw_panel_scroll(
        &mut self,
        scroll: PanelScroll,
        content: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_banner = self.is_banner();
        if is_banner {
            self.add_scroll_area(Axis::Vertical, &scroll.state);
        }
        let is_too_long = scroll.is_too_long;
        ScrollArea::new("panel-scroll", Axis::Vertical, &scroll.state, window, cx)
            .fills_panel(true)
            .can_use(is_banner)
            .rtl(scroll.is_rtl)
            .bar_width(self.host_style.scrollbar_width)
            .bar_colors(self.host_style.scrollbar_colors)
            .is_too_long(move || Some(is_too_long.get()))
            .child(content)
            .into_any_element()
    }

    /// Whether the keyboard gets to a banner to scroll it, as nothing in it takes the focus.
    fn is_banner_stop(&self) -> bool {
        let can_scroll = self.cuts_panel && self.panel_scroll.handle().max_offset().y > px(0.);
        self.state.is_message_tappable() || (can_scroll && !self.draws_stop.get())
    }

    /// The ring of the scene as a whole, while it has the keyboard itself.
    fn panel_ring(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<FocusRing> {
        let is_stop = match self.state.layout().presentation {
            Presentation::Modal(_) => !self.draws_stop.get(),
            Presentation::Banner(_) => self.is_banner_stop(),
            Presentation::Embedded(_) => false,
        };
        let is_marked = is_stop && shows_focus_ring(&"panel".into(), &self.focus, window, cx);
        is_marked.then_some(FocusRing::Auto)
    }

    /// Tells the scene how large it is, for the selectors that ask.
    fn measure_frame(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scene = cx.weak_entity();
        let known = self.state.environment().frame;
        // A scene that leaves takes no news, and would ask again in each frame.
        let is_shown = matches!(self.phase, Phase::Shown { .. });
        canvas(
            move |bounds: Bounds<Pixels>, window, cx| {
                let frame = crate::scene_view::extent(bounds.size);
                let is_same = known.is_some_and(|known| {
                    (known.width - frame.width).abs() < 0.5
                        && (known.height - frame.height).abs() < 0.5
                });
                if is_same || !is_shown {
                    return;
                }
                window.defer(cx, move |window, cx| {
                    scene
                        .update(cx, |scene, cx| {
                            let mut environment = scene.state.environment().clone();
                            environment.frame = Some(frame);
                            scene.set_environment(environment, window, cx);
                        })
                        .ok();
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// Moves the focus to the pressed place, unless something there has taken it.
    fn press_beside_controls(
        &mut self,
        _: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() {
            return;
        }
        window.prevent_default();
        self.pressed_place.view = self.front.map(|(node, _)| node);
        window.focus(&self.pressed_place.focus, cx);
        cx.notify();
    }

    /// What has the focus after a press on `view`, or on the panel, if that was the last one.
    pub(crate) fn pressed_place(&self, view: Option<NodeId>) -> Option<Div> {
        let place = &self.pressed_place;
        (place.view == view).then(|| div().absolute().size_0().track_focus(&place.focus))
    }

    fn press_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "a"
            && event.keystroke.modifiers == Modifiers::secondary_key(cx)
            && self.host_style.selectable_text
        {
            self.select_all(window, cx);
            cx.stop_propagation();
            return;
        }
        if event.keystroke.modifiers.modified() {
            return;
        }
        if self.pressed_place.focus.is_focused(window) {
            // On the web the page has the focus then, and not the scene.
            return;
        }
        let pager = self.first_pager();
        let is_used = match event.keystroke.key.as_str() {
            "escape" => {
                let is_handled = pager.is_some_and(|pager| {
                    self.run_page_action(pager, AccessibilityActionKind::Escape, window, cx)
                });
                if !is_handled && self.is_embedded() {
                    return;
                }
                if !is_handled {
                    self.apply(
                        SceneEvent::DismissRequested(Resolution::UserDismissed),
                        window,
                        cx,
                    );
                }
                true
            }
            _ => false,
        };
        if is_used {
            cx.stop_propagation();
        }
    }

    /// An element that covers the window from wherever it is rendered. As on the web, a scene on
    /// its way out leaves the pointer to the app.
    fn over_window(&self, layer: impl IntoElement) -> Anchored {
        let is_leaving = matches!(self.phase, Phase::Leaving { .. });
        let layer = passable::passable(is_leaving, layer);
        anchored().position(point(px(0.), px(0.))).child(layer)
    }

    fn is_embedded(&self) -> bool {
        matches!(self.state.layout().presentation, Presentation::Embedded(_))
    }
}

/// `dimension`, but no longer than what `side` has free.
fn limit(dimension: Dimension, side: Option<Side>) -> Option<Length> {
    match (dimension, side) {
        (dimension, Some(side)) => {
            let length = side.length(Extent::new(dimension, true))?;
            let length = length.min(side.free().into());
            Some(relative(side.part_of_window(length)).into())
        }
        (Dimension::Points(value), None) => Some(style::points(value).into()),
        (Dimension::Percent(value), None) => Some(relative((value as f32 / 100.).min(1.)).into()),
        (Dimension::Auto, _) => None,
    }
}
