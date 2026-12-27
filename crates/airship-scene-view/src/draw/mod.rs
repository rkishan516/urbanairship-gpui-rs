//! Turns the views of a scene into elements.

mod backdrop;
mod blend;
mod button;
mod choice;
mod composite;
mod container;
mod css;
mod gradient;
mod graphic;
mod grid;
mod host;
mod icon;
mod image;
mod indicator;
mod input;
mod label;
mod list;
mod pager;
mod pager_controller;
mod panel_room;
mod placed;
mod rows;
mod squares;
mod web_tree;

pub(crate) use container::can_scroll;

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use airship_layout::model::{
    Background, Border, ButtonContent, CornerRadius, MediaType, NodeId, ToggleLayoutKind, View,
    ViewKind,
};
use airship_ui::{Button, DrawnText, FocusRing, Reach, RingLayer, not_focused_first, round_clip};
use gpui::{
    AnyElement, Context, Corners, ElementId, FocusHandle, Hsla, IntoElement, Pixels, Refineable,
    Role, SharedString, StyleRefinement, Toggled, Window, div, prelude::*,
};

pub(crate) use composite::Composite;
pub(crate) use host::Hosted;
pub(crate) use image::RetainedImage;
pub(crate) use input::Controls;
pub(crate) use label::LabelRuns;
pub(crate) use pager::PagerMotion;
pub(crate) use panel_room::{Limits, PanelRoom, PanelScroll};
pub(crate) use placed::{GridWidths, SceneWidth};

use self::list::as_list;
use crate::paint_order::{Mark, mark_of, shows_itself};
use crate::scene_view::{SceneView, Under, note_front, note_front_button, note_link};
use crate::style::{self, Extent, SQUARE, Slot};

/// The parts of one view that keep state need ids of their own.
fn part_id(node: NodeId, part: &'static str) -> ElementId {
    (part, node.as_u64()).into()
}

/// What sets the outer element of a view apart from others.
struct Frame {
    layout: StyleRefinement,
    role: Role,
    name: Name,
    /// How deep a heading is.
    level: Option<usize>,
    /// How many children a set has. Assistive technology looks for it here, not on the children.
    count: Option<usize>,
    /// For what is on or off.
    toggled: Option<bool>,
    /// Makes the border paler than the layout has it.
    border_opacity: f32,
    ring: Option<FocusRing>,
    /// The ring of a frame that cuts its content, and with that the layer of this ring in it.
    ring_outside: Option<FocusRing>,
    /// For a button whose content covers its ring.
    ring_layer: Option<RingLayer>,
    /// Whether a part of the content has the look of the view and takes the pointer in its place.
    is_bare: bool,
    /// The words with the links that a press can end on.
    words: Option<DrawnText>,
    /// Learns where the button of the frame can be pressed.
    reach: Option<Rc<OnceCell<Reach>>>,
    children: Vec<AnyElement>,
}

/// What assistive technology reads for a frame.
enum Name {
    /// The description of the view, if it has one.
    Description,
    /// This, unless the view has a description.
    Else(SharedString),
    /// Nothing. Something inside has the name, or the view is only to be seen.
    Inside,
}

impl Frame {
    /// Children below each other, as wide as the frame.
    fn column(children: Vec<AnyElement>) -> Self {
        Self {
            layout: StyleRefinement::default().flex().flex_col(),
            role: Role::Group,
            name: Name::Description,
            level: None,
            count: None,
            toggled: None,
            border_opacity: 1.,
            ring: None,
            ring_outside: None,
            ring_layer: None,
            is_bare: false,
            words: None,
            reach: None,
            children,
        }
    }

    fn with_role(mut self, role: Role) -> Self {
        self.role = role;
        self
    }
}

impl SceneView {
    /// Draws `view` and all that is in it, or nothing while it is hidden.
    pub(crate) fn draw(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.state.is_visible(view.id) {
            return None;
        }
        if is_stop(view) {
            self.draws_stop.set(true);
        }
        self.number_items(view);
        let takes_clicks = is_control(view) || self.state.is_tappable(view.id);
        let was_in_control = self.texts.is_in_control;
        self.texts.is_in_control |= takes_clicks;
        let element = self.draw_placed(view, slot, window, cx);
        self.texts.is_in_control = was_in_control;
        element
    }

    fn draw_kind(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let element = match &view.kind {
            ViewKind::Container(it) => self.draw_container(view, it, slot, window, cx),
            ViewKind::LinearLayout(it) => self.draw_linear(view, it, slot, window, cx),
            ViewKind::Grid(it) => self.draw_grid(view, it, slot, window, cx),
            ViewKind::ScrollLayout(it) => self.draw_scroll(view, it, slot, window, cx),
            ViewKind::Media(it) => self.draw_media(view, it, slot, window, cx),
            ViewKind::Label(it) => self.draw_label(view, it, slot, cx),
            ViewKind::Button(it) => self.draw_button(view, it, slot, window, cx),
            ViewKind::StackImageView(_) => self.draw_stack_image(view, slot, cx),
            ViewKind::IconView(_) => self.draw_icon(view, slot, cx),
            ViewKind::WebView(it) => self.draw_web_view(view, it, slot, window, cx),
            ViewKind::CustomView(it) => self.draw_custom_view(view, it, slot, window, cx),
            ViewKind::Empty => self.frame_around(view, slot, None, cx),
            ViewKind::Pager(it) => self.draw_pager(view, it, slot, window, cx),
            ViewKind::PagerIndicator(it) => self.draw_pager_indicator(view, it, slot, window, cx),
            ViewKind::StoryIndicator(it) => self.draw_story_indicator(view, it, slot, cx),
            ViewKind::PagerController(it) => {
                let content = self.draw_wrapped(view, &it.view, slot, window, cx)?;
                self.over_focus_box(view, content, window, cx)
            }
            ViewKind::FormController(it) => self.draw_wrapped(view, &it.view, slot, window, cx)?,
            ViewKind::StateController(it) => self.draw_wrapped(view, &it.view, slot, window, cx)?,
            ViewKind::VideoController(it) => self.draw_wrapped(view, &it.view, slot, window, cx)?,
            ViewKind::CheckboxController(it) => {
                self.draw_wrapped(view, &it.view, slot, window, cx)?
            }
            ViewKind::RadioController(it) | ViewKind::ScoreController(it) => {
                self.draw_wrapped(view, &it.view, slot, window, cx)?
            }
            ViewKind::AsyncViewController(it) => {
                let content = self.state.async_content(view.id).cloned();
                let shown = content.unwrap_or_else(|| it.placeholder.clone());
                self.draw_wrapped(view, &shown, slot, window, cx)?
            }
            ViewKind::Checkbox(it) => self.draw_toggle(view, &it.style, slot, window, cx),
            ViewKind::RadioInput(it) => self.draw_toggle(view, &it.style, slot, window, cx),
            ViewKind::Toggle(it) => self.draw_toggle(view, &it.style, slot, window, cx),
            ViewKind::ToggleLayout(it) => self.draw_toggle_layout(view, it, slot, window, cx),
            ViewKind::Score(it) => self.draw_score(view, it, slot, cx),
            ViewKind::TextInput(it) => self.draw_text_input(view, it, slot, window, cx),
            ViewKind::Dropdown(it) => self.draw_dropdown(view, it, slot, window, cx),
            ViewKind::Unsupported(_) => empty(slot),
        };
        Some(self.as_list_item(view, element))
    }

    /// Draws the only child of a controller. A controller has no look of its
    /// own unless the layout gives it one.
    fn draw_wrapped(
        &mut self,
        view: &View,
        child: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.state;
        let is_bare = state.border(view.id).is_none()
            && state.background_color(view.id).is_none()
            && state.shadow(view.id).is_none()
            && state.descriptions(view.id).is_empty()
            && !state.is_tappable(view.id);
        if is_bare {
            return self.draw(child, slot, window, cx);
        }
        let inside = self.inside(view, slot);
        let child = self.draw(child, inside, window, cx);
        Some(self.frame_around(view, slot, child, cx))
    }

    /// Its caller draws `child`, and a [`Frame`] there would be on the stack below each view.
    fn frame_around(
        &mut self,
        view: &View,
        slot: Slot,
        child: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.frame(view, slot, Frame::column(child.into_iter().collect()), cx)
    }

    /// The slot of a child that fills the frame of `view`.
    fn inside(&self, view: &View, slot: Slot) -> Slot {
        Slot {
            behind: self.behind_content(view, slot),
            ..slot
                .within_wrapper()
                .less_high(self.borders(view))
                .with_corners(self.inner_corners(view, slot))
        }
    }

    /// The colour that the content of `view` lies on, if it is a plain one.
    fn behind_content(&self, view: &View, slot: Slot) -> Option<Hsla> {
        if !backgrounds(view).is_empty() {
            return None;
        }
        match self.fill(view) {
            Some(own) if own.is_opaque() => Some(own),
            Some(own) => slot.behind.map(|below| below.blend(own)),
            None => slot.behind,
        }
    }

    /// The height of what `view` has as a border above and below.
    fn borders(&self, view: &View) -> f64 {
        let border = self.line(view).and_then(|border| border.stroke_width);
        2. * border.unwrap_or(0.).max(0.)
    }

    /// Whether round corners of `view` cut what it holds. The Web SDK leaves the content of the
    /// others square, over the round border.
    fn cuts_content(&self, view: &View) -> bool {
        match &view.kind {
            ViewKind::Button(it) => matches!(it.content, ButtonContent::Label { .. }),
            ViewKind::Toggle(_) | ViewKind::StackImageView(_) => false,
            ViewKind::Checkbox(_) | ViewKind::RadioInput(_) => {
                let border = self.state.border(view.id);
                border.is_some_and(|it| it.corners() != SQUARE)
            }
            _ => true,
        }
    }

    /// The corners that the content of `view` has to keep clear of.
    fn inner_corners(&self, view: &View, slot: Slot) -> CornerRadius {
        let border = self.line(view);
        let width = border.and_then(|it| it.stroke_width).unwrap_or(0.);
        match self.cuts_content(view) {
            true => {
                let own = self.own_corners(view);
                let around = style::inside_corners(slot.corners, width);
                style::rounder(style::inside_border(own, width), around)
            }
            false if width > 0. => SQUARE,
            false => slot.corners,
        }
    }

    /// The corners of what `view` holds, if its own do not cut that.
    fn uncut_corners(&self, view: &View, slot: Slot) -> Option<Corners<Pixels>> {
        if self.cuts_content(view) {
            return None;
        }
        let inside = self.inside(view, slot);
        let corners = match button_content(view) {
            Some(ButtonContent::Layout { view, .. }) => self.corners(view, inside),
            _ => inside.corners,
        };
        Some(graphic::in_pixels(corners))
    }

    /// The border to draw around `view`. As in the Web SDK, a picture takes only
    /// its corners from it, and a toggle layout nothing.
    pub(super) fn line(&self, view: &View) -> Option<&Border> {
        use ButtonContent::{Image, Stack};
        let is_picture = matches!(view.kind, ViewKind::Media(_))
            || matches!(button_content(view), Some(Image { .. } | Stack { .. }));
        let border = self.state.border(view.id);
        border.filter(|_| !is_picture && !is_toggle_layout(view))
    }

    /// The colour to fill `view` with. The Web SDK leaves that of a stack in a
    /// button and that of a toggle layout out.
    fn fill(&self, view: &View) -> Option<Hsla> {
        let is_stack = matches!(button_content(view), Some(ButtonContent::Stack { .. }));
        let color = self.state.background_color(view.id);
        let color = color.filter(|_| !is_stack && !is_toggle_layout(view));
        color.map(style::hsla)
    }

    fn corners(&self, view: &View, slot: Slot) -> CornerRadius {
        style::rounder(self.own_corners(view), slot.corners)
    }

    fn own_corners(&self, view: &View) -> CornerRadius {
        let own = self.state.border(view.id);
        let own = own.filter(|_| !is_toggle_layout(view));
        own.map_or(SQUARE, |border| border.corners())
    }

    /// Whether `view` has a border, background or shadow.
    fn has_look(&self, view: &View) -> bool {
        self.fill(view).is_some()
            || self.line(view).is_some()
            || self.state.shadow(view.id).is_some()
    }

    /// Gives `element` the size, border, background and shadow of `view`.
    fn dress<E: Styled>(&self, element: E, view: &View, slot: Slot) -> E {
        // Those around it cut it, so that its border keeps its own inside.
        self.with_look(slot.apply(element), view, self.own_corners(view))
    }

    /// Gives `element` the border, background and shadow of `view`.
    fn with_look<E: Styled>(&self, element: E, view: &View, corners: CornerRadius) -> E {
        let mut element = style::round(element, corners);
        if let Some(color) = self.fill(view) {
            element = element.bg(color);
        }
        if let Some(border) = self.line(view) {
            element = style::outline(element, border, &self.state);
        }
        if let Some(shadow) = self.state.shadow(view.id)
            && let Some(shadow) = style::shadow(shadow, &self.state)
        {
            element = element.shadow(vec![shadow]);
        }
        element
    }

    fn dress_frame<E: Styled>(&self, element: E, view: &View, slot: Slot, is_bare: bool) -> E {
        if is_bare {
            slot.apply(element)
        } else {
            self.dress(element, view, slot)
        }
    }

    /// The outer element of a view: its look, its name for assistive
    /// technology, and its click if it has one.
    fn frame(
        &mut self,
        view: &View,
        slot: Slot,
        frame: Frame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selector = selector(view);
        let is_bare = frame.is_bare;
        let cover = self.cover(view, slot).filter(|_| !is_bare);
        let uncut = self.uncut_corners(view, slot);
        let name = match frame.name {
            Name::Inside => None,
            Name::Description => self.description(view.id),
            Name::Else(name) => Some(self.description(view.id).unwrap_or(name)),
        };
        if self.state.is_tappable(view.id) || is_control(view) {
            let button = self.tappable(view, frame.role, cx);
            if let Some(reach) = &frame.reach {
                reach.set(button.reach()).ok();
            }
            return button
                .when_some(frame.ring_layer, Button::ring_layer)
                .when(is_required(view), require)
                .debug_selector(|| selector)
                .when_some(name, |button, name| button.aria_label(name))
                .when_some(self.list_length(view), as_list)
                .when_some(frame.toggled, |button, is_on| {
                    button.aria_toggled(Toggled::from(is_on))
                })
                .map(|mut button| {
                    button.style().refine(&frame.layout);
                    self.dress_frame(button.relative(), view, slot, is_bare)
                })
                .children(cover)
                .children(frame.children)
                .map(|button| self.fade_if_off(button, view, slot))
                .uncut_content(uncut)
                .into_any_element();
        }
        let mut element = div()
            .id(part_id(view.id, "view"))
            .debug_selector(|| selector)
            .when(matches!(view.kind, ViewKind::Grid(_)), not_focused_first)
            .relative();
        element.style().refine(&frame.layout);
        let mut element = self.dress_frame(element, view, slot, is_bare);
        if let Some(color) = &mut element.style().border_color {
            *color = color.opacity(frame.border_opacity);
        }
        let element = element
            .when(!is_bare, |element| {
                note_front(element, view.id, Under::of(view), cx)
            })
            .when_some(frame.words, |element, words| {
                note_link(element, view.id, words, cx)
            })
            .when_some(name, |element, name| {
                element.role(frame.role).aria_label(name)
            })
            .when_some(self.list_length(view), as_list)
            .when_some(frame.count, |element, count| {
                element.role(frame.role).aria_size_of_set(count)
            })
            .when(is_required(view), require)
            .when_some(frame.level, |element, level| element.aria_level(level))
            .children(self.pressed_place(Some(view.id)))
            .children(cover)
            .children(frame.children);
        let element = round_clip(element);
        let element = match frame.ring_outside {
            Some(ring) => element.focus_ring_outside(Some(ring)),
            None => element.focus_ring(frame.ring),
        };
        element
            .uncut_content(uncut)
            .holds_boxes(holds_views(view))
            .into_any_element()
    }

    /// What notes that `view` hides or shades the views of the host under it, if it does.
    /// Content comes after it, so that a host view inside is not under it.
    fn cover(&self, view: &View, slot: Slot) -> Option<AnyElement> {
        let background = self.state.background_color(view.id);
        let background = background.filter(|_| !is_toggle_layout(view));
        let mark = if shows_itself(view) {
            Mark::Cover
        } else {
            background.map_or(Mark::CLEAR, mark_of)
        };
        let border = self.line(view);
        let border = border.and_then(|it| it.stroke_width).unwrap_or(0.);
        self.cover_marker(mark, self.corners(view, slot), border)
    }

    /// Nothing while the scene has no view of the host that it could cover.
    fn cover_marker(&self, mark: Mark, corners: CornerRadius, border: f64) -> Option<AnyElement> {
        let has_hosts = self.hosted.values().any(Hosted::is_drawn);
        has_hosts.then(|| {
            let marker = self.paint_order.marker(mark, corners, border);
            marker.into_any_element()
        })
    }

    /// The focus of a view that is a tab stop only here, as it can be tapped. On the web only a
    /// pointer gets to it.
    fn later_stop(&mut self, node: NodeId, cx: &mut Context<Self>) -> FocusHandle {
        let focus = self.later_stops.entry(node);
        focus.or_insert_with(|| cx.focus_handle()).clone()
    }

    /// A button that taps `view`. A press on it does not drag the banner behind it.
    fn tappable(&mut self, view: &View, role: Role, cx: &mut Context<Self>) -> Button {
        let node = view.id;
        let later = (!is_stop(view)).then(|| self.later_stop(node, cx));
        let is_control = is_control(view);
        let hears_repeats =
            !is_control && !matches!(view.kind, ViewKind::Container(_) | ViewKind::Score(_));
        let keeps = is_control || ends_clicks(view) || matches!(view.kind, ViewKind::Score(_));
        let button = Button::new(part_id(node, "view"));
        note_front_button(button, node, Under::of(view), cx)
            .role(if role == Role::Group {
                Role::Button
            } else {
                role
            })
            .disabled(!self.state.is_enabled(node))
            .when_some(later, |button, focus| button.focus_handle(&focus))
            .when(
                matches!(view.kind, ViewKind::Button(_)),
                Button::stop_when_disabled,
            )
            .when(is_native_button(view), Button::click_on_repeat)
            .focus_ring(self.ring_of(view))
            .when(
                matches!(view.kind, ViewKind::Checkbox(_) | ViewKind::RadioInput(_)),
                |button| button.ring_after_press().pressed_in_its_shape(),
            )
            .when_some(self.figure_of(view), Button::figure)
            .on_press(cx.listener(if is_control {
                Self::take_press
            } else {
                Self::take_tap
            }))
            .on_click(cx.listener(move |this, event, window, cx| {
                this.tap(node, event, keeps, window, cx);
            }))
            .when(hears_repeats, |button| {
                button.on_key_down(cx.listener(move |this, event, window, cx| {
                    this.tap_by_repeat(node, event, window, cx);
                }))
            })
    }

    /// As pale as the Web SDK shows a control that takes no input.
    fn dim_when_off<E: Styled>(&self, control: E, node: NodeId) -> E {
        if self.state.is_enabled(node) {
            control
        } else {
            control.opacity(button::OFF)
        }
    }

    /// Whether the Web SDK positions what it makes of `view`, so that this lies over the ring of the
    /// button around it.
    fn is_positioned(&self, view: &View) -> bool {
        match &view.kind {
            ViewKind::Container(_)
            | ViewKind::LinearLayout(_)
            | ViewKind::Grid(_)
            | ViewKind::ScrollLayout(_)
            | ViewKind::StackImageView(_)
            | ViewKind::Pager(_) => true,
            ViewKind::AsyncViewController(it) => {
                let content = self.state.async_content(view.id);
                self.is_positioned(content.unwrap_or(&it.placeholder))
            }
            ViewKind::PagerController(_)
            | ViewKind::FormController(_)
            | ViewKind::StateController(_)
            | ViewKind::VideoController(_)
            | ViewKind::CheckboxController(_)
            | ViewKind::RadioController(_)
            | ViewKind::ScoreController(_) => view
                .children()
                .iter()
                .any(|child| self.is_positioned(child)),
            _ => false,
        }
    }

    /// The layers behind what a button holds, and its ring if `content` lies over that. A content
    /// in front of layers always does.
    fn draw_below_content(
        &mut self,
        node: NodeId,
        backgrounds: &[Background],
        content: &View,
        inside: Slot,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Option<RingLayer>) {
        let mut children = self.draw_backdrops(node, backgrounds, inside, cx);
        let is_over = !backgrounds.is_empty() || self.is_positioned(content);
        let ring = is_over.then(RingLayer::default);
        children.extend(ring.iter().map(|ring| ring.element().into_any_element()));
        (children, ring)
    }

    /// A page can give what is a `<button>` in the Web SDK another ring.
    fn ring_of(&self, view: &View) -> FocusRing {
        if is_native_button(view) {
            self.host_style.button_focus_ring
        } else {
            FocusRing::Auto
        }
    }

    /// What assistive technology calls `node`, unless the layout says nothing.
    fn description(&self, node: NodeId) -> Option<SharedString> {
        let descriptions = self.state.descriptions(node).into_iter();
        let mut words = descriptions.map(|it| self.words(&it.refs, it.text));
        words.find(|it| !it.is_empty())
    }

    /// The first of `refs` that the host can translate, or else `text`.
    fn words<R: AsRef<str>>(&self, refs: &[R], text: &str) -> SharedString {
        refs.iter()
            .find_map(|key| self.services.translate(key.as_ref()))
            .unwrap_or_else(|| SharedString::from(text.to_owned()))
    }

    pub(crate) fn is_rtl(&self) -> bool {
        self.state.environment().is_rtl()
    }

    fn text_scale(&self) -> f64 {
        self.state.environment().text_scale
    }
}

fn empty(slot: Slot) -> AnyElement {
    slot.apply(div()).into_any_element()
}

fn button_content(view: &View) -> Option<&ButtonContent> {
    match &view.kind {
        ViewKind::Button(it) => Some(&it.content),
        _ => None,
    }
}

/// Whether `view` shows nothing but its look, its backgrounds and other views.
fn holds_views(view: &View) -> bool {
    matches!(
        view.kind,
        ViewKind::Container(_)
            | ViewKind::LinearLayout(_)
            | ViewKind::Grid(_)
            | ViewKind::ScrollLayout(_)
            | ViewKind::Pager(_)
            | ViewKind::Empty
            | ViewKind::PagerController(_)
            | ViewKind::FormController(_)
            | ViewKind::StateController(_)
            | ViewKind::VideoController(_)
            | ViewKind::CheckboxController(_)
            | ViewKind::RadioController(_)
            | ViewKind::ScoreController(_)
            | ViewKind::AsyncViewController(_)
    )
}

/// The layers between the colour of the view and its content.
fn backgrounds(view: &View) -> &[Background] {
    match &view.kind {
        ViewKind::Container(it) => &it.backgrounds,
        ViewKind::LinearLayout(it) => &it.backgrounds,
        ViewKind::Grid(it) => &it.backgrounds,
        ViewKind::ScrollLayout(it) => &it.backgrounds,
        ViewKind::Pager(it) => &it.backgrounds,
        ViewKind::ToggleLayout(it) => &it.backgrounds,
        ViewKind::Button(it) => match &it.content {
            ButtonContent::Layout { backgrounds, .. } => backgrounds,
            _ => &[],
        },
        _ => &[],
    }
}

/// The identifier that the layout gives to the view.
fn identifier(view: &View) -> Option<&str> {
    match &view.kind {
        ViewKind::Button(it) => Some(&it.identifier),
        ViewKind::TextInput(it) => Some(&it.identifier),
        ViewKind::Dropdown(it) => Some(&it.identifier),
        ViewKind::Toggle(it) => Some(&it.identifier),
        ViewKind::ToggleLayout(it) => Some(&it.identifier),
        ViewKind::Score(it) => Some(&it.identifier),
        ViewKind::Grid(it) => Some(&it.identifier),
        ViewKind::Checkbox(it) => it.identifier.as_deref(),
        ViewKind::RadioInput(it) => it.identifier.as_deref(),
        ViewKind::LinearLayout(it) => it.identifier.as_deref(),
        ViewKind::Media(it) => it.identifier.as_deref(),
        ViewKind::Pager(it) => it.identifier.as_deref(),
        ViewKind::StackImageView(it) => it.identifier.as_deref(),
        _ => None,
    }
}

/// How tests find a view: its identifier, or the kind of view it is.
fn selector(view: &View) -> String {
    if let Some(identifier) = identifier(view) {
        return identifier.to_owned();
    }
    match &view.kind {
        ViewKind::Label(it) => it.text.clone(),
        ViewKind::Container(_) => "container".into(),
        ViewKind::ScrollLayout(_) => "scroll".into(),
        ViewKind::IconView(it) => it.icon.icon.as_str().into(),
        ViewKind::PagerIndicator(_) => "pager_indicator".into(),
        ViewKind::StoryIndicator(_) => "story_indicator".into(),
        ViewKind::WebView(_) => "web_view".into(),
        ViewKind::CustomView(it) => it.name.clone(),
        _ => "view".into(),
    }
}

/// Whether the view takes clicks by its nature, and looks disabled if it cannot.
pub(crate) fn is_control(view: &View) -> bool {
    matches!(
        view.kind,
        ViewKind::Button(_)
            | ViewKind::Checkbox(_)
            | ViewKind::RadioInput(_)
            | ViewKind::Toggle(_)
            | ViewKind::ToggleLayout(_)
    )
}

/// Whether the view is a `<button>` in the Web SDK, and not a box that acts like one.
pub(crate) fn is_native_button(view: &View) -> bool {
    match &view.kind {
        ViewKind::Button(it) => !matches!(it.content, ButtonContent::Label { .. }),
        ViewKind::ToggleLayout(_) => true,
        _ => false,
    }
}

/// Whether a click on the view is none on what it is in, also if nothing comes of it.
pub(crate) fn ends_clicks(view: &View) -> bool {
    matches!(view.kind, ViewKind::TextInput(_)) || Under::of(view) == Under::Elsewhere
}

/// The same for a view that takes no input, where `under` is what the pointer is on. A button and
/// a toggle layout leave the click to what they are in.
pub(crate) fn ends_clicks_when_off(view: &View, under: Under) -> bool {
    match view.kind {
        ViewKind::Checkbox(_)
        | ViewKind::RadioInput(_)
        | ViewKind::Toggle(_)
        | ViewKind::Dropdown(_) => true,
        // Beside its numbers a score is no control.
        ViewKind::Score(_) => matches!(under, Under::Number(_)),
        _ => false,
    }
}

/// Whether the keyboard can be on the view or on something in it. A link in a label says so itself.
fn is_stop(view: &View) -> bool {
    match &view.kind {
        ViewKind::Score(_)
        | ViewKind::TextInput(_)
        | ViewKind::Dropdown(_)
        | ViewKind::Pager(_)
        | ViewKind::PagerController(_)
        | ViewKind::ScrollLayout(_)
        | ViewKind::WebView(_)
        | ViewKind::CustomView(_) => true,
        ViewKind::Media(it) => it.media_type != MediaType::Image,
        _ => is_control(view),
    }
}

/// Whether the user has to answer before the form can go.
fn is_required(view: &View) -> bool {
    let validation = match &view.kind {
        ViewKind::TextInput(it) => &it.validation,
        ViewKind::Dropdown(it) => &it.validation,
        ViewKind::Toggle(it) => &it.validation,
        ViewKind::ToggleLayout(it) => match &it.kind {
            ToggleLayoutKind::Basic { validation, .. } => validation,
            _ => return false,
        },
        ViewKind::Score(it) => &it.validation,
        _ => return false,
    };
    validation.required
}

/// Says so to assistive technology. A disabled control says that instead.
fn require<E: StatefulInteractiveElement>(element: E) -> E {
    element.a11y_synthetic_children(|it| it.parent_node().set_required())
}

/// The slot of something that is as large as the frame around it.
fn filling(slot: Slot) -> Slot {
    slot.within_wrapper()
}

fn is_toggle_layout(view: &View) -> bool {
    matches!(view.kind, ViewKind::ToggleLayout(_))
}

/// Whether an element with this extent takes part in sizing its parent.
fn hugs(extent: Extent) -> bool {
    !extent.is_known()
}
