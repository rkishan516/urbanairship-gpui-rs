use std::rc::Rc;

use gpui::{
    AccessibleAction, Action, App, BorderStyle, Bounds, ClickEvent, ElementId, FocusHandle, Hsla,
    InteractiveElement, IntoElement, KeyContext, Modifiers, ParentElement, Pixels, Refineable,
    StatefulInteractiveElement, Style, Styled, Window, actions, canvas, point, px, quad,
    transparent_black,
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
/// Also in the key context of a scope that tab only leaves.
const EXIT_ONLY: &str = "AirshipExitOnly";
/// The key context of an open modal.
pub(crate) const MODAL_CONTEXT: &str = "AirshipModal";

pub(crate) fn bind_keys(cx: &mut App) {
    let bindings: [(&str, Box<dyn Action>); 2] = [
        ("tab", Box::new(FocusNext)),
        ("shift-tab", Box::new(FocusPrevious)),
    ];
    keys::bind(&format!("{CONTEXT} || {MODAL_CONTEXT}"), bindings, cx);
    // GPUI finds a key context only on the way to what has focus, so no binding with one works
    // while nothing has.
    cx.intercept_keystrokes(|event, window, cx| {
        let modifiers = event.keystroke.modifiers;
        let shift = Modifiers::shift();
        let step = if modifiers == shift {
            Window::focus_prev
        } else {
            Window::focus_next
        };
        let is_tab = event.keystroke.key == "tab" && (modifiers == shift || !modifiers.modified());
        if is_tab && enter_scope(step, |it| !it.contains(EXIT_ONLY), window, cx) {
            cx.stop_propagation();
        }
    })
    .detach();
}

/// Moves focus into a [`FocusScope`] or a modal that `may_enter` accepts, if nothing has it. Focus
/// stays nowhere if tab leads to something else, whose keys are up to the app.
fn enter_scope(
    step: fn(&mut Window, &mut App),
    may_enter: fn(&KeyContext) -> bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    // Moving focus would make GPUI forget the keys before this one.
    if window.has_pending_keystrokes() {
        return false;
    }
    let start = window.focused(cx);
    if start.as_ref().is_some_and(|it| it.is_rendered(window)) {
        return false;
    }
    let mut first = None;
    let is_inside = loop {
        step_unless_modal(step, window, cx);
        let contexts = window.context_stack();
        let mut scopes = contexts
            .iter()
            .filter(|it| it.contains(CONTEXT) || it.contains(MODAL_CONTEXT))
            .peekable();
        let is_in_scope = scopes.peek().is_some();
        if scopes.any(may_enter) {
            break true;
        }
        let reached = window.focused(cx);
        // Only a scope that may not be entered is stepped over.
        if !is_in_scope || reached.is_none() || reached == first {
            break false;
        }
        first = first.or(reached);
    };
    if !is_inside {
        leave_to(start, window, cx);
    }
    is_inside
}

fn leave_to(focus: Option<FocusHandle>, window: &mut Window, cx: &mut App) {
    match focus {
        Some(focus) => window.focus(&focus, cx),
        None => window.blur(cx),
    }
}

/// Whether nothing has focus, and tab would move it into a [`FocusScope`] or a modal. Then keys
/// that are bound for these work only through [`App::intercept_keystrokes`].
#[doc(hidden)]
pub fn is_focus_before_scope(window: &mut Window, cx: &mut App) -> bool {
    let start = window.focused(cx);
    let enters = enter_scope(Window::focus_next, |_| true, window, cx);
    if enters {
        leave_to(start, window, cx);
    }
    enters
}

/// Makes tab and shift-tab move focus while focus is inside an element, or nowhere.
///
/// GPUI binds neither key itself. Each method sets the element's key context,
/// so put any key context of your own on another element.
pub trait FocusScope: InteractiveElement {
    /// Tab walks every tab stop in the window. While a modal is open, it walks
    /// only those in the modal.
    fn focus_scope(self) -> Self {
        step_on_tab(self.key_context(CONTEXT))
    }

    /// For what appears over the app by itself. Tab moves from here to the rest of the window, but
    /// does not come here while nothing has focus, as the app may handle tab.
    #[doc(hidden)]
    fn exit_only_focus_scope(self) -> Self {
        step_on_tab(self.key_context(format!("{CONTEXT} {EXIT_ONLY}").as_str()))
    }

    /// For a modal of your own. Tab walks only the tab stops inside `container`,
    /// which this element must track.
    fn focus_trap(self, container: &FocusHandle) -> Self {
        trap(self.key_context(MODAL_CONTEXT), container)
    }
}

impl<E: InteractiveElement> FocusScope for E {}

fn step_on_tab<E: InteractiveElement>(element: E) -> E {
    element
        .on_action(|_: &FocusNext, window, cx| step_unless_modal(Window::focus_next, window, cx))
        .on_action(|_: &FocusPrevious, window, cx| {
            step_unless_modal(Window::focus_prev, window, cx)
        })
}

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

/// Moves focus on, into the open modal if there is one.
pub(crate) fn step_unless_modal(
    step: fn(&mut Window, &mut App),
    window: &mut Window,
    cx: &mut App,
) {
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

/// Something to lay over a control that asks the scroll areas around it to show it.
/// Nothing while `focus` is not focused or the mouse was used last.
pub(crate) fn shown_on_focus(focus: &FocusHandle, window: &Window) -> Option<impl IntoElement> {
    let is_wanted = focus.is_focused(window) && window.last_input_was_keyboard();
    let marker = || {
        canvas(
            |bounds, window, _| window.request_autoscroll(bounds),
            |_, _, _, _| (),
        )
    };
    is_wanted.then(|| marker().absolute().inset_0())
}

/// Outlines `element` while `focus` is focused and the keyboard was used last, and
/// asks the scroll areas around it to show it then.
pub(crate) fn with_focus_ring<E: ParentElement + Styled>(
    mut element: E,
    focus: &FocusHandle,
    color: Hsla,
    window: &Window,
) -> E {
    if !focus.is_focused(window) || !window.last_input_was_keyboard() {
        return element;
    }
    let mut style = Style::default();
    style.corner_radii.refine(&element.style().corner_radii);
    let ring = canvas(
        |bounds, window, _| window.request_autoscroll(bounds),
        move |bounds, _, window, _| {
            let ring = ring_around(bounds, px(3.), window.content_mask().bounds);
            let radii = style.corner_radii.to_pixels(window.rem_size());
            window.paint_quad(quad(
                ring,
                radii.clamp_radii_for_quad_size(ring.size),
                transparent_black(),
                px(2.),
                color,
                BorderStyle::Solid,
            ));
        },
    );
    element.child(ring.absolute().inset_0())
}

/// The outer edge of the ring of a control at `bounds`. It is at this distance from
/// the control, or as far as `visible` leaves room, so that a box around the control
/// does not cut the ring off.
pub(crate) fn ring_around(
    bounds: Bounds<Pixels>,
    distance: Pixels,
    visible: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let far = bounds.dilate(distance);
    Bounds::from_corners(
        point(
            visible.left().clamp(far.left(), bounds.left()),
            visible.top().clamp(far.top(), bounds.top()),
        ),
        point(
            visible.right().clamp(bounds.right(), far.right()),
            visible.bottom().clamp(bounds.bottom(), far.bottom()),
        ),
    )
}
