//! Drives every widget the way a person would, in GPUI's headless test windows.

// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]

mod accessibility;
#[cfg(windows)]
mod caret_in_view;
#[cfg(windows)]
mod caret_places;
mod controls;
#[cfg(windows)]
mod kerning;
mod modal;
mod over_pages;
mod remote_image;
mod rich_text;
#[cfg(windows)]
mod right_to_left;
mod round_clip;
mod select;
#[cfg(windows)]
mod soft_hyphen;
mod text_input;
#[cfg(windows)]
mod text_rows;
mod toast;

use gpui::{AnyElement, Context, IntoElement, Render, TestAppContext, VisualTestContext, Window};

type Draw<T> = fn(&mut T, &mut Window, &mut Context<Stage<T>>) -> AnyElement;

/// A window root that draws one test's elements over that test's state.
pub struct Stage<T: 'static> {
    pub state: T,
    draw: Draw<T>,
}

impl<T> Render for Stage<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        (self.draw)(&mut self.state, window, cx)
    }
}

pub fn stage<T: 'static>(
    cx: &mut TestAppContext,
    state: impl FnOnce(&mut Window, &mut Context<Stage<T>>) -> T,
    draw: Draw<T>,
) -> (gpui::Entity<Stage<T>>, &mut VisualTestContext) {
    cx.update(airship_ui::init);
    cx.add_window_view(|window, cx| {
        // GPUI reports focus changes only in the active window.
        window.activate_window();
        Stage {
            state: state(window, cx),
            draw,
        }
    })
}

/// Clicks the middle of the element with this debug selector.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
}

/// Presses the left mouse button, and the `other` one before the left one goes up.
pub fn press_with(
    cx: &mut VisualTestContext,
    at: gpui::Point<gpui::Pixels>,
    other: gpui::MouseButton,
) {
    let none = gpui::Modifiers::none();
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, none);
    cx.simulate_mouse_down(at, other, none);
    cx.simulate_mouse_up(at, other, none);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, none);
}

/// Moves focus without a key or a click, as the app or assistive technology can.
pub fn focus(cx: &mut VisualTestContext, handle: &gpui::FocusHandle) {
    cx.update(|window, cx| window.focus(handle, cx));
    cx.run_until_parked();
}

/// Presses and releases keys. `simulate_keystrokes` only presses them, but a
/// focused control reacts when enter or space comes up.
pub fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).expect("a valid key"),
        });
    }
}
