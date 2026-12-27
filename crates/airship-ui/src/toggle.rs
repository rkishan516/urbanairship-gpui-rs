use gpui::{
    AnyElement, App, Bounds, Div, ElementId, FocusHandle, Hsla, InteractiveElement, Interactivity,
    IntoElement, ParentElement, PathBuilder, Pixels, RenderOnce, Role, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Toggled, Window, canvas, div, hsla, point,
    prelude::FluentBuilder, px, white,
};

use crate::focus::{Repeats, clickable, control_focus, disable, shown_on_focus, shows_focus_ring};
use crate::round_clip::round_clip;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Checkbox,
    Radio,
    Switch,
}

/// The size and colours of a [`Toggle`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleStyle {
    /// The height of the control. A switch is 1.75 times as wide.
    pub size: Pixels,
    /// The fill while on.
    pub on: Hsla,
    /// The fill while off.
    pub off: Hsla,
    /// The border while off. While on, the border takes the fill colour.
    pub border: Hsla,
    /// The check mark, radio dot or switch thumb.
    pub mark: Hsla,
    /// The outline while the control has keyboard focus.
    pub focus_ring: Hsla,
    /// The corner radius of a checkbox.
    pub corner_radius: Pixels,
}

impl Default for ToggleStyle {
    fn default() -> Self {
        let accent = hsla(0.6, 0.9, 0.5, 1.0);
        Self {
            size: px(20.),
            on: accent,
            off: white(),
            border: hsla(0.0, 0.0, 0.6, 1.0),
            mark: white(),
            focus_ring: accent,
            corner_radius: px(4.),
        }
    }
}

type ChangeHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

/// A checkbox, radio button or switch with an optional label.
///
/// Children form the label, and a click anywhere on the control or its label
/// changes it. The caller owns the value: `on_change` reports the wanted one.
///
/// Assistive technology reads its `aria_label`, or a label made by [`gpui::text!`].
/// GPUI does not expose a plain string child, and a switch needs the `aria_label`.
#[derive(IntoElement)]
pub struct Toggle {
    kind: Kind,
    id: ElementId,
    base: Stateful<Div>,
    label: Vec<AnyElement>,
    checked: bool,
    disabled: bool,
    style: ToggleStyle,
    focus: Option<FocusHandle>,
    on_change: Option<ChangeHandler>,
}

impl Toggle {
    pub fn checkbox(id: impl Into<ElementId>, checked: bool) -> Self {
        Self::new(Kind::Checkbox, Role::CheckBox, id.into(), checked)
    }

    /// A radio button. Choosing one that is already checked reports nothing.
    pub fn radio(id: impl Into<ElementId>, checked: bool) -> Self {
        Self::new(Kind::Radio, Role::RadioButton, id.into(), checked)
    }

    pub fn switch(id: impl Into<ElementId>, checked: bool) -> Self {
        Self::new(Kind::Switch, Role::Switch, id.into(), checked)
    }

    fn new(kind: Kind, role: Role, id: ElementId, checked: bool) -> Self {
        Self {
            kind,
            base: div()
                .id(id.clone())
                .role(role)
                .aria_toggled(Toggled::from(checked))
                .flex()
                .items_center()
                .gap_2(),
            id,
            label: Vec::new(),
            checked,
            disabled: false,
            style: ToggleStyle::default(),
            focus: None,
            on_change: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn toggle_style(mut self, style: ToggleStyle) -> Self {
        self.style = style;
        self
    }

    /// Uses `handle` for focus, so that the caller can focus the control.
    pub fn focus_handle(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    fn control(&self) -> Div {
        let ToggleStyle {
            size,
            on,
            off,
            border,
            mark,
            corner_radius,
            ..
        } = self.style;
        let width = if self.kind == Kind::Switch {
            size * 1.75
        } else {
            size
        };
        let base = div()
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .w(width)
            .h(size)
            .border_1()
            .border_color(if self.checked { on } else { border })
            .bg(if self.checked { on } else { off });
        match self.kind {
            Kind::Checkbox => base.rounded(corner_radius).when(self.checked, |base| {
                base.child(check_mark(mark, size).size_full())
            }),
            Kind::Radio => base
                .rounded_full()
                .justify_center()
                .when(self.checked, |base| {
                    base.child(div().size(size * 0.4).rounded_full().bg(mark))
                }),
            Kind::Switch => base
                .rounded_full()
                .px(px(2.))
                .when(self.checked, |base| base.justify_end())
                .child(
                    div()
                        .size(size - px(6.))
                        .rounded_full()
                        .bg(if self.checked { mark } else { border }),
                ),
        }
    }
}

fn check_mark(color: Hsla, size: Pixels) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let at = |x: f32, y: f32| {
                bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
            };
            let mut path = PathBuilder::stroke(size * 0.12);
            path.move_to(at(0.22, 0.52));
            path.line_to(at(0.42, 0.72));
            path.line_to(at(0.78, 0.30));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
}

impl Styled for Toggle {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for Toggle {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Toggle {}

impl ParentElement for Toggle {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.label.extend(elements);
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = control_focus(&self.id, self.focus.clone(), self.disabled, window, cx);
        let control = self.control();
        let mut base = self.base;
        if self.disabled {
            if base.style().opacity.is_none() {
                base = base.opacity(0.5);
            }
            return disable(base, &focus, window)
                .child(control)
                .children(self.label);
        }
        let is_marked = shows_focus_ring(&self.id, &focus, window, cx);
        let ring = is_marked.then(|| self.style.focus_ring.into());
        let control =
            round_clip(control.children(shown_on_focus(&focus, window, cx))).focus_ring(ring);
        let wanted = self.kind == Kind::Radio || !self.checked;
        let changes = wanted != self.checked;
        base.track_focus(&focus)
            .cursor_pointer()
            .when_some(self.on_change.filter(|_| changes), |base, on_change| {
                clickable(base, Some(focus), Repeats::Nothing, move |_, window, cx| {
                    on_change(&wanted, window, cx)
                })
            })
            .child(control)
            .children(self.label)
    }
}
