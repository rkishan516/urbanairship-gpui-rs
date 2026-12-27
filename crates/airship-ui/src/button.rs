use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, Corners, Div, ElementId, FocusHandle, Hsla, InteractiveElement, Interactivity,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, RenderOnce, Role, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div, hsla, prelude::FluentBuilder,
};

use crate::focus::{
    Repeats, clickable, control_focus, disable, shown_on_focus, shows_focus_ring, with_keys,
};
use crate::focus_ring::{FocusRing, RingLayer};
use crate::layers::is_covered;
use crate::round_clip::{Fade, Figure, OuterBox, Reach, round_clip};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type PressHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
type Restyle = Box<dyn FnOnce(StyleRefinement) -> StyleRefinement>;

/// An unstyled push button.
///
/// Looks come from the [`Styled`] methods. It is a tab stop, and enter, space and
/// a mouse click all press it. A disabled button does none of that and is drawn
/// at half opacity unless the caller sets one.
///
/// Assistive technology reads its `aria_label`, or a child made by [`gpui::text!`].
/// GPUI does not expose a plain string child.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    base: Stateful<Div>,
    disabled: bool,
    is_stop_when_disabled: bool,
    has_repeats: bool,
    focus: Option<FocusHandle>,
    focus_ring: FocusRing,
    ring_layer: Option<RingLayer>,
    is_marked_by_press: bool,
    figure: Option<Figure>,
    hover: Option<Restyle>,
    pressed: Option<Restyle>,
    on_click: Option<ClickHandler>,
    on_press: Option<PressHandler>,
    reach: Reach,
    uncut: Option<Corners<Pixels>>,
    has_reach_of_shape: bool,
    fade: Option<Fade>,
    outer: Option<OuterBox>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()).role(Role::Button),
            id,
            disabled: false,
            is_stop_when_disabled: false,
            has_repeats: false,
            focus: None,
            focus_ring: hsla(0.6, 0.9, 0.55, 1.0).into(),
            ring_layer: None,
            is_marked_by_press: false,
            figure: None,
            hover: None,
            pressed: None,
            on_click: None,
            on_press: None,
            reach: Reach::default(),
            uncut: None,
            has_reach_of_shape: false,
            fade: None,
            outer: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The keyboard reaches the button also while it is disabled. It shows its ring then, and
    /// [`on_click`](Self::on_click) hears only of keys.
    #[doc(hidden)]
    pub fn stop_when_disabled(mut self) -> Self {
        self.is_stop_when_disabled = true;
        self
    }

    /// A key that is held clicks the button again as it does with a `<button>` of a browser: enter
    /// with each repeat, and space once more when it comes up.
    #[doc(hidden)]
    pub fn click_on_repeat(mut self) -> Self {
        self.has_repeats = true;
        self
    }

    /// Uses `handle` for focus, so that the caller can focus the button.
    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    /// What shows that the button has the keyboard focus. A colour stands for a line of two
    /// pixels.
    pub fn focus_ring(mut self, ring: impl Into<FocusRing>) -> Self {
        self.focus_ring = ring.into();
        self
    }

    /// `layer`, whose element is a child of the button, paints the ring inside the border, below the
    /// children after it.
    #[doc(hidden)]
    pub fn ring_layer(mut self, layer: RingLayer) -> Self {
        self.ring_layer = Some(layer);
        self
    }

    /// The ring also shows when a press brought the focus, as browsers do it for an `<input>`.
    #[doc(hidden)]
    pub fn ring_after_press(mut self) -> Self {
        self.is_marked_by_press = true;
        self
    }

    /// What the button draws and can be pressed on, also outside of its bounds. The ring goes
    /// around both. It needs [`uncut_content`](Self::uncut_content) to lie over the border.
    #[doc(hidden)]
    pub fn figure(mut self, figure: Figure) -> Self {
        self.figure = Some(figure);
        self
    }

    /// The style on top of the base while the pointer is over an enabled button.
    pub fn hover(
        mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement + 'static,
    ) -> Self {
        self.hover = Some(Box::new(style));
        self
    }

    /// The style on top of the base while an enabled button is held down.
    pub fn active(
        mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement + 'static,
    ) -> Self {
        self.pressed = Some(Box::new(style));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Hears of each press with the left mouse button that is for this button, also while it is
    /// disabled: not of one in a corner that is cut off, or on something that lies over it.
    #[doc(hidden)]
    pub fn on_press(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_press = Some(Box::new(handler));
        self
    }

    /// The round corners of the button do not cut what it holds, which has these `corners`. The
    /// content covers the round border, and a press on it there counts.
    #[doc(hidden)]
    pub fn uncut_content(mut self, corners: Option<Corners<Pixels>>) -> Self {
        self.uncut = corners;
        self
    }

    /// Only a press in the round shape of the button counts, also where
    /// [`uncut_content`](Self::uncut_content) covers its corners, as browsers do it for an
    /// `<input>`.
    #[doc(hidden)]
    pub fn pressed_in_its_shape(mut self) -> Self {
        self.has_reach_of_shape = true;
        self
    }

    /// Fades the button with all that it holds as one picture if it lies on a plain colour, and
    /// else each part of it for itself. `below` is that colour. Without it the [`round_clip`]
    /// elements that are painted before the button tell it.
    #[doc(hidden)]
    pub fn fade_as_one(mut self, opacity: f32, below: Option<Hsla>) -> Self {
        self.fade = Some(Fade { opacity, below });
        self
    }

    /// Paints a box with this `fill` below the button and its border. It has the corners of the
    /// button and starts at its top, but keeps to this `height`, if there is one once it is painted,
    /// where the button is higher.
    #[doc(hidden)]
    pub fn on_box(mut self, fill: Hsla, height: Rc<Cell<Option<Pixels>>>) -> Self {
        self.outer = Some(OuterBox { fill, height });
        self
    }

    /// Where the button can be pressed, once it is painted.
    #[doc(hidden)]
    pub fn reach(&self) -> Reach {
        self.reach.clone()
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Button {}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.base.extend(elements);
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_stop = !self.disabled || self.is_stop_when_disabled;
        let focus = control_focus(&self.id, self.focus, !is_stop, window, cx);
        let is_marked = shows_focus_ring(&self.id, &focus, window, cx)
            || self.is_marked_by_press && focus.is_focused(window);
        let is_marked = is_stop && is_marked;
        let ring = is_marked.then_some(self.focus_ring);
        let repeats = if self.has_repeats {
            let space = window.use_keyed_state((self.id.clone(), "space"), cx, |_, _| {
                Rc::<Cell<bool>>::default()
            });
            let space = space.read(cx).clone();
            if !focus.is_focused(window) || !window.is_window_active() {
                space.set(false);
            }
            Repeats::Click(space)
        } else {
            Repeats::Nothing
        };
        let shown = is_stop
            .then(|| shown_on_focus(&focus, window, cx))
            .flatten();
        let reach = self.reach;
        let changes = !self.disabled && (self.hover.is_some() || self.pressed.is_some());
        let clipped = |base| {
            round_clip(base)
                .focus_ring(ring)
                .ring_layer(self.ring_layer)
                .figure(self.figure)
                .reach(reach.clone())
                .uncut_content(self.uncut)
                .reach_of_shape(self.has_reach_of_shape)
                .fade(self.fade)
                .on_box(self.outer)
                .changes_fill(changes)
        };
        let mut base = self.base.children(shown).on_mouse_down(MouseButton::Left, {
            let reach = reach.clone();
            let on_press = self.on_press;
            move |event, window, cx| {
                if is_covered(window) || !reach.contains(event.position) {
                    // The focus stays where it is.
                    window.prevent_default();
                } else if let Some(on_press) = &on_press {
                    on_press(event, window, cx);
                }
            }
        });
        if self.disabled {
            if base.style().opacity.is_none() {
                base = base.opacity(0.5);
            }
            let base = disable(base, &focus, window).when(is_stop, |base| {
                let base = base.track_focus(&focus);
                base.when_some(self.on_click, |base, handler| {
                    with_keys(base, focus, repeats, Rc::new(handler))
                })
            });
            return clipped(base);
        }
        let base = base
            .track_focus(&focus)
            .cursor_pointer()
            .when_some(self.hover, |base, style| base.hover(style))
            .when_some(self.pressed, |base, style| base.active(style))
            .when_some(self.on_click, |base, handler| {
                let reach = reach.clone();
                clickable(base, Some(focus), repeats, move |event, window, cx| {
                    let is_for_this = match event {
                        ClickEvent::Mouse(click) => {
                            reach.contains(click.down.position) && reach.contains(click.up.position)
                        }
                        _ => true,
                    };
                    if is_for_this {
                        handler(event, window, cx);
                    }
                })
            });
        clipped(base)
    }
}
