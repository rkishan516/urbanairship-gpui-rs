use std::rc::Rc;

use gpui::{
    AccessibleAction, Action, App, ClickEvent, ElementId, FocusHandle, Global, InteractiveElement,
    IntoElement, KeyContext, KeyboardButton, KeyboardClickEvent, Keystroke, Modifiers, MouseButton,
    StatefulInteractiveElement, Styled, WeakFocusHandle, Window, actions, canvas,
};

use crate::keys;
use crate::layers::is_covered;
use crate::presses::is_untouched;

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
    cx.set_global(ReachedByTab(None));
    cx.intercept_keystrokes(|event, window, cx| {
        cx.set_global(ReachedByTab(None));
        if !is_tab(&event.keystroke) {
            return;
        }
        let left = window.focused(cx);
        window.defer(cx, move |window, cx| {
            let reached = window
                .focused(cx)
                .filter(|focus| Some(focus) != left.as_ref());
            cx.set_global(ReachedByTab(reached.map(|focus| focus.downgrade())));
        });
    })
    .detach();
    // GPUI finds a key context only on the way to what has focus, so no binding with one works
    // while nothing has.
    cx.intercept_keystrokes(|event, window, cx| {
        let step = if event.keystroke.modifiers.shift {
            Window::focus_prev
        } else {
            Window::focus_next
        };
        if is_tab(&event.keystroke) && enter_scope(step, |it| !it.contains(EXIT_ONLY), window, cx) {
            cx.stop_propagation();
        }
    })
    .detach();
}

/// Whether this is tab or shift-tab.
fn is_tab(key: &Keystroke) -> bool {
    key.key == "tab" && (key.modifiers == Modifiers::shift() || !key.modifiers.modified())
}

/// What the last key moved the focus to, if that key was tab, whoever moved it.
///
/// What has the focus takes it when it hears of the focus. Until then the next key or a press in
/// a field ends it.
struct ReachedByTab(Option<WeakFocusHandle>);

impl Global for ReachedByTab {}

/// Whether tab gave the focus that `focus` got just now. Says so once.
pub(crate) fn came_by_tab(focus: &FocusHandle, cx: &mut App) -> bool {
    if !cx.has_global::<ReachedByTab>() {
        return false;
    }
    let reached = cx.global_mut::<ReachedByTab>().0.take();
    reached.is_some_and(|reached| reached == *focus)
}

/// A press gives the focus from here on, not the tab key before it.
pub(crate) fn forget_tab(cx: &mut App) {
    cx.set_global(ReachedByTab(None));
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

/// Whether what has the focus keeps it until the user leaves. An open modal does, and so does what
/// appeared over the app by itself.
#[doc(hidden)]
pub fn keeps_focus(window: &Window) -> bool {
    let contexts = window.context_stack();
    is_in_modal(window) || contexts.iter().any(|it| it.contains(EXIT_ONLY))
}

/// Focuses the first tab stop in `container`, or `container` itself if it has none.
#[doc(hidden)]
pub fn focus_first(container: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(container, cx);
    step_within(container, Window::focus_next, window, cx);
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

/// The key of a stroke that presses a control. As in a browser, shift, ctrl and alt change nothing.
#[doc(hidden)]
pub fn pressing_key(stroke: &Keystroke) -> Option<KeyboardButton> {
    if stroke.modifiers.platform || stroke.modifiers.function {
        return None;
    }
    match stroke.key.as_str() {
        "enter" => Some(KeyboardButton::Enter),
        "space" => Some(KeyboardButton::Space),
        _ => None,
    }
}

/// Handles clicks, also those that assistive technology asks for. GPUI would turn
/// the latter into a mouse click at the middle of the element, which hits something
/// else if the element is covered or scrolled out of view.
///
/// GPUI has no click for enter and space with another key held. The element with this `focus`
/// gets one when they go down.
pub(crate) fn clickable<E: StatefulInteractiveElement>(
    element: E,
    focus: Option<FocusHandle>,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> E {
    let handler = Rc::new(handler);
    let by_request = handler.clone();
    let by_key = handler.clone();
    element
        .on_key_down(move |event, window, cx| {
            let stroke = &event.keystroke;
            let is_left_to_gpui = !stroke.modifiers.modified();
            let is_focused = focus.as_ref().is_some_and(|it| it.is_focused(window));
            if is_left_to_gpui || event.is_held || !is_focused {
                return;
            }
            if let Some(button) = pressing_key(stroke) {
                let click = KeyboardClickEvent {
                    button,
                    ..Default::default()
                };
                by_key(&ClickEvent::Keyboard(click), window, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, |_, window, _| {
            if is_covered(window) {
                // The focus stays where it is.
                window.prevent_default();
            }
        })
        .on_click(move |event, window, cx| {
            // GPUI also ends the press at the release of another button.
            let is_click = match event {
                ClickEvent::Mouse(click) => {
                    click.up.button == MouseButton::Left && !is_covered(window)
                }
                _ => true,
            };
            if is_click {
                handler(event, window, cx);
            }
        })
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

/// Whether the control `id` with this focus shows its focus ring.
///
/// As in a browser, a control gets one when the focus comes by the keyboard, and keeps it when the
/// mouse moves, until the focus goes. It also gets one before anybody has used a window with
/// [`track_presses`](crate::track_presses).
#[doc(hidden)]
pub fn shows_focus_ring(
    id: &ElementId,
    focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let shown = window.use_keyed_state((id.clone(), "ring"), cx, |_, _| false);
    let was_shown = *shown.read(cx);
    let is_shown = focus.is_focused(window)
        && (was_shown || window.last_input_was_keyboard() || is_untouched(window, cx));
    if is_shown != was_shown {
        shown.update(cx, |shown, _| *shown = is_shown);
    }
    is_shown
}
