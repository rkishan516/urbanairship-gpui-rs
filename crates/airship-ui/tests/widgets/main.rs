//! Drives every widget the way a person would, in GPUI's headless test windows.

// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]

mod accessibility;
mod controls;
#[cfg(windows)]
mod kerning;
mod modal;
mod remote_image;
mod rich_text;
mod round_clip;
mod select;
mod text_input;
mod toast;

use gpui::{
    AnyElement, Bounds, Context, Hsla, IntoElement, Pixels, Render, TestAppContext,
    VisualTestContext, Window, px,
};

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

/// The outline in this colour, if all four sides of it are in sight.
pub fn outline_in_sight(cx: &mut VisualTestContext, color: Hsla) -> Option<Bounds<Pixels>> {
    let (quads, scale) = cx.update(|it, _| (it.painted_quads(), it.scale_factor()));
    let sides = quads.iter().filter(|quad| quad.border_color == color);
    let sides = sides.map(|side| side.bounds.intersect(&side.content_mask.bounds));
    let sides: Vec<_> = sides.filter(|side| !side.is_empty()).collect();
    let outline = sides.iter().copied().reduce(|all, side| all.union(&side))?;
    (sides.len() == 4).then(|| outline.map(|it| px(it.as_f32() / scale)))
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
