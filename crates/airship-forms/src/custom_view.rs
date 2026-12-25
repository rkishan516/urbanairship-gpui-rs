use std::{fmt, rc::Rc};

use gpui::{AnyElement, Context, IntoElement, Window};

type Draw<T> = dyn Fn(&T, &mut Window, &mut Context<T>) -> AnyElement;

/// Draws a [`SubscriptionForm`](crate::SubscriptionForm) or an
/// [`OptInPrompt`](crate::OptInPrompt) the way the app wants it. Everything else stays with
/// this crate: what the user typed, what is wrong with it, sending, timing and events.
///
/// The closure runs for every frame, like `render` of any view. It reads what to show from its
/// first argument, and [`Context::listener`] reaches the methods that act.
pub struct CustomView<T>(Rc<Draw<T>>);

impl<T> CustomView<T> {
    pub fn new<E: IntoElement>(
        draw: impl Fn(&T, &mut Window, &mut Context<T>) -> E + 'static,
    ) -> Self {
        Self(Rc::new(move |state, window, cx| {
            draw(state, window, cx).into_any_element()
        }))
    }

    pub(crate) fn draw(&self, state: &T, window: &mut Window, cx: &mut Context<T>) -> AnyElement {
        (self.0)(state, window, cx)
    }
}

impl<T> Clone for CustomView<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// A view equals its clones only.
impl<T> PartialEq for CustomView<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> fmt::Debug for CustomView<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomView").finish_non_exhaustive()
    }
}
