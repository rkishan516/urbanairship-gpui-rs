use std::collections::HashMap;

use gpui::{App, Global, IntoElement, MouseDownEvent, Styled, Window, WindowId, canvas};

/// Whether the user has pressed a mouse button, for each window that tracks it.
#[derive(Default)]
struct Presses(HashMap<WindowId, bool>);

impl Global for Presses {}

/// Notes the first press of a mouse button in the window that draws this element. It takes no room.
///
/// A browser shows the ring of what gets the focus before anybody has used the page. GPUI says that
/// the mouse was the last input from the start, so without this element no ring shows then.
#[doc(hidden)]
pub fn track_presses() -> impl IntoElement {
    canvas(
        |_, window, cx| {
            let id = window.window_handle().window_id();
            if !cx.default_global::<Presses>().0.contains_key(&id) {
                let open: Vec<_> = cx.windows().iter().map(|it| it.window_id()).collect();
                let presses = &mut cx.global_mut::<Presses>().0;
                presses.retain(|it, _| open.contains(it));
                presses.insert(id, false);
            }
        },
        |_, _, window, _| {
            let id = window.window_handle().window_id();
            // The capture phase comes first, so no element can keep the press to itself.
            window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                if phase.capture() {
                    cx.default_global::<Presses>().0.insert(id, true);
                }
            });
        },
    )
    .absolute()
}

/// Whether nobody has pressed a mouse button in the window yet, as far as [`track_presses`] tells.
pub(crate) fn is_untouched(window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id();
    let presses = cx.try_global::<Presses>();
    presses.is_some_and(|it| it.0.get(&id) == Some(&false))
}
