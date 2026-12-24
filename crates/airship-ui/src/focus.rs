use std::rc::Rc;

use gpui::{
    AccessibleAction, Action, App, ClickEvent, ElementId, FocusHandle, Hsla, InteractiveElement,
    ParentElement, StatefulInteractiveElement, Styled, Window, actions, div, px,
};

use crate::keys;

actions!(
    airship_ui,
    [
        /// Focuses the next tab stop.
        FocusNext,
        /// Focuses the previous tab stop.
        FocusPrevious
    ]
);

const CONTEXT: &str = "AirshipFocusScope";
/// The key context of an open modal.
pub(crate) const MODAL_CONTEXT: &str = "AirshipModal";

pub(crate) fn bind_keys(cx: &mut App) {
    let bindings: [(&str, Box<dyn Action>); 2] = [
        ("tab", Box::new(FocusNext)),
        ("shift-tab", Box::new(FocusPrevious)),
    ];
    keys::bind(&format!("{CONTEXT} || {MODAL_CONTEXT}"), bindings, cx);
}

/// Makes tab and shift-tab move focus while focus is inside an element.
///
/// GPUI binds neither key itself. Each method sets the element's key context,
/// so put any key context of your own on another element.
pub trait FocusScope: InteractiveElement {
    /// Tab walks every tab stop in the window. While a modal is open, it walks
    /// only those in the modal.
    fn focus_scope(self) -> Self {
        self.key_context(CONTEXT)
            .on_action(|_: &FocusNext, window, cx| {
                step_unless_modal(Window::focus_next, window, cx)
            })
            .on_action(|_: &FocusPrevious, window, cx| {
                step_unless_modal(Window::focus_prev, window, cx)
            })
    }

    /// For a modal of your own. Tab walks only the tab stops inside `container`,
    /// which this element must track.
    fn focus_trap(self, container: &FocusHandle) -> Self {
        trap(self.key_context(MODAL_CONTEXT), container)
    }
}

impl<E: InteractiveElement> FocusScope for E {}

pub(crate) fn trap<E: InteractiveElement>(element: E, container: &FocusHandle) -> E {
    let next = container.clone();
    let previous = container.clone();
    element
        .on_action(move |_: &FocusNext, window, cx| {
            step_within(&next, Window::focus_next, window, cx)
        })
        .on_action(move |_: &FocusPrevious, window, cx| {
            step_within(&previous, Window::focus_prev, window, cx)
        })
}

fn step_unless_modal(step: fn(&mut Window, &mut App), window: &mut Window, cx: &mut App) {
    if is_in_modal(window) {
        cx.propagate();
        return;
    }
    let start = window.focused(cx);
    step(window, cx);
    let next = window.focused(cx);
    // Focus can be on something that a modal covers: the app or assistive
    // technology can put it there.
    while !is_in_modal(window) {
        step(window, cx);
        let reached = window.focused(cx);
        if reached.is_none() || reached == start || reached == next {
            if let Some(next) = next {
                window.focus(&next, cx);
            }
            return;
        }
    }
}

fn is_in_modal(window: &Window) -> bool {
    let contexts = window.context_stack();
    contexts.iter().any(|it| it.contains(MODAL_CONTEXT))
}

fn step_within(
    container: &FocusHandle,
    step: fn(&mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) {
    let start = window.focused(cx);
    let mut first = None;
    loop {
        step(window, cx);
        let reached = window.focused(cx);
        let inside = reached
            .as_ref()
            .is_some_and(|handle| handle != container && container.contains(handle, window));
        if inside {
            return;
        }
        if reached.is_none() || reached == start || reached == first {
            window.focus(&start.unwrap_or_else(|| container.clone()), cx);
            return;
        }
        first = first.or(reached);
    }
}

/// The caller's handle, or one that lives as long as the element `id` is rendered,
/// set up as a tab stop unless the control is disabled.
pub(crate) fn control_focus(
    id: &ElementId,
    supplied: Option<FocusHandle>,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> FocusHandle {
    let handle = supplied.unwrap_or_else(|| {
        window
            .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
    });
    handle.tab_stop(!disabled)
}

/// Tells assistive technology that a control is disabled.
///
/// The control stays focused if it was when it was turned off. Tab goes on from
/// there, and it still has focus if it is turned on again.
pub(crate) fn disable<E: StatefulInteractiveElement>(
    element: E,
    focus: &FocusHandle,
    window: &Window,
) -> E {
    let element = element.a11y_synthetic_children(|it| it.parent_node().set_disabled());
    if focus.is_focused(window) {
        element.track_focus(focus)
    } else {
        element
    }
}

/// Handles clicks, also those that assistive technology asks for. GPUI would turn
/// the latter into a mouse click at the middle of the element, which hits something
/// else if the element is covered or scrolled out of view.
pub(crate) fn clickable<E: StatefulInteractiveElement>(
    element: E,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> E {
    let handler = Rc::new(handler);
    let by_request = handler.clone();
    element
        .on_click(move |event, window, cx| handler(event, window, cx))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            by_request(&ClickEvent::default(), window, cx)
        })
}

/// Outlines `element` while `focus` is focused and the keyboard was used last.
pub(crate) fn with_focus_ring<E: ParentElement + Styled>(
    mut element: E,
    focus: &FocusHandle,
    color: Hsla,
    window: &Window,
) -> E {
    if !focus.is_focused(window) || !window.last_input_was_keyboard() {
        return element;
    }
    let mut ring = div()
        .absolute()
        .top(px(-3.))
        .left(px(-3.))
        .right(px(-3.))
        .bottom(px(-3.))
        .border_2()
        .border_color(color);
    ring.style().corner_radii = element.style().corner_radii.clone();
    element.child(ring)
}
