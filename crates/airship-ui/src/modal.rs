use std::{rc::Rc, time::Duration};

use gpui::{
    Action, Animation, AnimationExt, AnyElement, App, Bounds, Context, Div, ElementId, FocusHandle,
    Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Subscription, Window,
    actions, anchored, black, deferred, div, point, prelude::FluentBuilder, px,
};

use crate::{
    focus::{MODAL_CONTEXT, step_unless_modal, trap},
    keys,
    over_pages::over_pages,
};

actions!(
    airship_ui,
    [
        /// Dismisses the open modal.
        Dismiss
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let dismiss: Box<dyn Action> = Box::new(Dismiss);
    keys::bind(MODAL_CONTEXT, [("escape", dismiss)], cx);
}

/// The [`deferred`] priority that modals draw at.
const MODAL_PRIORITY: usize = 1000;

const FADE: Duration = Duration::from_millis(150);

/// How the user asked to close a [`Modal`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissReason {
    Escape,
    Scrim,
}

type DismissHandler = Rc<dyn Fn(&DismissReason, &mut Window, &mut App)>;

/// A dialog over the whole window, whichever element renders it.
///
/// It dims and blocks everything below, takes keyboard focus while it is
/// rendered, keeps tab inside, and gives focus back once it is gone. Children are
/// the panels. The [`Styled`] methods place them, and centre them by default.
/// The caller decides what to do about `on_dismiss`, usually to stop rendering it.
#[derive(IntoElement)]
pub struct Modal {
    id: ElementId,
    base: Div,
    label: Option<SharedString>,
    scrim: Hsla,
    initial_focus: Option<FocusHandle>,
    dismissed_by_escape: bool,
    dismissed_by_scrim: bool,
    on_dismiss: Option<DismissHandler>,
}

impl Modal {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            base: div().flex().items_center().justify_center(),
            label: None,
            scrim: black().opacity(0.5),
            initial_focus: None,
            dismissed_by_escape: true,
            dismissed_by_scrim: true,
            on_dismiss: None,
        }
    }

    /// The name that assistive technology announces.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The colour over the rest of the window.
    pub fn scrim(mut self, color: Hsla) -> Self {
        self.scrim = color;
        self
    }

    /// What to focus when the modal opens. Without it, the modal itself takes
    /// focus and tab goes to its first control.
    pub fn initial_focus(mut self, handle: &FocusHandle) -> Self {
        self.initial_focus = Some(handle.clone());
        self
    }

    /// Whether escape dismisses the modal. It does by default.
    pub fn dismissed_by_escape(mut self, dismissed: bool) -> Self {
        self.dismissed_by_escape = dismissed;
        self
    }

    /// Whether a click outside the panels dismisses the modal. It does by default.
    pub fn dismissed_by_scrim(mut self, dismissed: bool) -> Self {
        self.dismissed_by_scrim = dismissed;
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&DismissReason, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl Styled for Modal {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Modal {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements);
    }
}

/// Lives while the modal is rendered in consecutive frames.
struct OpenModal {
    focus: FocusHandle,
    /// What had focus before the modal opened.
    previous: Option<FocusHandle>,
    panels: Vec<Bounds<Pixels>>,
    /// Whether the mouse button went down outside the panels.
    is_scrim_pressed: bool,
    _subscriptions: [Subscription; 2],
}

impl OpenModal {
    fn new(
        initial_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        // The handles can take focus only after this frame has been drawn.
        window.defer(cx, {
            let focus = focus.clone();
            move |window, cx| {
                if !focus.contains_focused(window, cx) {
                    window.focus(&initial_focus.unwrap_or(focus), cx);
                }
            }
        });
        Self {
            previous: window.focused(cx),
            focus,
            panels: Vec::new(),
            is_scrim_pressed: false,
            _subscriptions: [
                cx.on_focus_lost(window, Self::keep_focus),
                cx.on_release_in(window, Self::restore_focus),
            ],
        }
    }

    /// Takes focus back when the focused control inside the modal disappears.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = window.focus_lost_restore_target(cx);
        if let Some(target) = target.filter(|target| self.focus.contains(target, window)) {
            window.focus(&target, cx);
        }
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        let focused_elsewhere = window
            .focused(cx)
            .is_some_and(|focused| focused != self.focus && focused.is_rendered(window));
        if let Some(previous) = self.previous.take()
            && !focused_elsewhere
        {
            if previous.is_rendered(window) {
                window.focus(&previous, cx);
            } else {
                step_unless_modal(Window::focus_next, window, cx);
            }
        }
    }

    fn is_outside_panels(&self, position: Point<Pixels>) -> bool {
        !self.panels.iter().any(|panel| panel.contains(&position))
    }
}

impl RenderOnce for Modal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let initial_focus = self.initial_focus;
        let open = window.use_keyed_state((self.id.clone(), "open"), cx, |window, cx| {
            OpenModal::new(initial_focus, window, cx)
        });
        let focus = open.read(cx).focus.clone();
        let viewport = window.viewport_size();

        let on_escape = self.on_dismiss.clone().filter(|_| self.dismissed_by_escape);
        let on_scrim = self.on_dismiss.filter(|_| self.dismissed_by_scrim);
        let layer = self
            .base
            .on_children_prepainted({
                let open = open.downgrade();
                move |panels, _, cx| {
                    open.update(cx, |open, _| open.panels = panels).ok();
                }
            })
            .id(self.id.clone())
            .role(Role::Dialog)
            .a11y_synthetic_children(|dialog| dialog.parent_node().set_modal())
            .when_some(self.label, |layer, label| layer.aria_label(label))
            .w(viewport.width)
            .h(viewport.height)
            .bg(self.scrim)
            .occlude()
            .key_context(MODAL_CONTEXT)
            .track_focus(&focus)
            // Escape stops here even if it dismisses nothing, so that it cannot reach the host.
            .on_action(move |_: &Dismiss, window, cx| {
                if let Some(dismiss) = &on_escape {
                    dismiss(&DismissReason::Escape, window, cx);
                }
            })
            .when_some(on_scrim, |layer, dismiss| {
                // `on_click` would tell assistive technology that the dialog can be clicked.
                let pressed = open.clone();
                layer
                    .capture_any_mouse_down(move |event, _, cx| {
                        pressed.update(cx, |open, _| {
                            open.is_scrim_pressed = event.button == MouseButton::Left
                                && open.is_outside_panels(event.position);
                        });
                    })
                    .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                        let is_click = open.update(cx, |open, _| {
                            std::mem::take(&mut open.is_scrim_pressed)
                                && open.is_outside_panels(event.position)
                        });
                        if is_click {
                            dismiss(&DismissReason::Scrim, window, cx);
                        }
                    })
            });
        let layer = over_pages("layer", trap(layer, &focus)).with_animation(
            (self.id, "fade"),
            Animation::new(FADE),
            |layer, shown| layer.opacity(shown),
        );
        deferred(anchored().position(point(px(0.), px(0.))).child(layer))
            .with_priority(MODAL_PRIORITY)
    }
}
