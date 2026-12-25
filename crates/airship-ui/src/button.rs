use gpui::{
    App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement, Interactivity, IntoElement,
    ParentElement, RenderOnce, Role, Stateful, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, div, hsla, prelude::FluentBuilder,
};

use crate::focus::{clickable, control_focus, disable, shown_on_focus, shows_focus_ring};
use crate::focus_ring::FocusRing;
use crate::round_clip::round_clip;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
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
    focus: Option<FocusHandle>,
    focus_ring: FocusRing,
    hover: Option<Restyle>,
    pressed: Option<Restyle>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()).role(Role::Button),
            id,
            disabled: false,
            is_stop_when_disabled: false,
            focus: None,
            focus_ring: hsla(0.6, 0.9, 0.55, 1.0).into(),
            hover: None,
            pressed: None,
            on_click: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The keyboard reaches the button also while it is disabled. It shows its ring then, and no
    /// key presses it.
    #[doc(hidden)]
    pub fn stop_when_disabled(mut self) -> Self {
        self.is_stop_when_disabled = true;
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
        let is_marked = is_stop && shows_focus_ring(&self.id, &focus, window, cx);
        let ring = is_marked.then_some(self.focus_ring);
        let shown = is_stop.then(|| shown_on_focus(&focus, window)).flatten();
        let mut base = self.base.children(shown);
        if self.disabled {
            if base.style().opacity.is_none() {
                base = base.opacity(0.5);
            }
            let base = disable(base, &focus, window).when(is_stop, |base| base.track_focus(&focus));
            return round_clip(base).focus_ring(ring);
        }
        let base = base
            .track_focus(&focus)
            .cursor_pointer()
            .when_some(self.hover, |base, style| base.hover(style))
            .when_some(self.pressed, |base, style| base.active(style))
            .when_some(self.on_click, |base, handler| clickable(base, handler));
        round_clip(base).focus_ring(ring)
    }
}
