//! How a text field shows its caret in the areas around it.
//!
//! GPUI's autoscroll is for a control that gets the focus. An area centres that, and a caret not.

use std::mem;

use gpui::{Along, App, Axis, Bounds, Global, Pixels, Point, px};

/// A caret that is to be in view.
#[derive(Clone, Copy)]
pub(crate) struct WantedCaret {
    /// In the window.
    pub bounds: Bounds<Pixels>,
    /// Goes to the top of an area, also if it is in view.
    pub at_top: bool,
}

#[derive(Default)]
struct Wanted(Option<WantedCaret>);

impl Global for Wanted {}

/// Asks the areas around the element that is laid out now to scroll to its caret.
pub(crate) fn show_caret(caret: WantedCaret, cx: &mut App) {
    replace(Some(caret), cx);
}

/// Takes what was asked for before.
pub(super) fn replace(caret: Option<WantedCaret>, cx: &mut App) -> Option<WantedCaret> {
    mem::replace(&mut cx.default_global::<Wanted>().0, caret)
}

impl WantedCaret {
    /// How far an area scrolls that shows `shown`.
    pub(super) fn way(&self, axis: Axis, shown: Bounds<Pixels>) -> f32 {
        let along = |at: Point<Pixels>| f32::from((at - shown.origin).along(axis));
        let start = along(self.bounds.origin);
        let beyond = along(self.bounds.bottom_right()) - f32::from(shown.size.along(axis));
        if start < 0. || (self.at_top && axis == Axis::Vertical) {
            start
        } else {
            beyond.max(0.)
        }
    }

    /// Where it is once an area has scrolled.
    pub(super) fn after(mut self, axis: Axis, moved: f32) -> Self {
        self.bounds.origin = self.bounds.origin.apply_along(axis, |at| at - px(moved));
        self
    }
}
