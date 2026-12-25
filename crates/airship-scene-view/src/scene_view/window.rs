//! The window that a scene is in.
//!
//! GPUI's `Context::spawn_in` and `Context::defer_in` come back in the window that was the last
//! one to read the entity while it drew. That can be another one than the one that shows it.

use std::time::Duration;

use gpui::{AppContext, AsyncApp, Context, Result, Task, WeakEntity, Window};

use super::SceneView;

impl SceneView {
    /// Runs `f` in the window of the scene. Fails if there is no scene or no window any more.
    pub(super) fn in_window<R>(
        this: &WeakEntity<Self>,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> Result<R> {
        let window = this.read_with(cx, |this, _| this.window)?;
        cx.update_window(window, |_, window, cx| {
            this.update(cx, |this, cx| f(this, window, cx))
        })?
    }

    pub(super) fn after(
        delay: Duration,
        cx: &mut Context<Self>,
        f: impl FnOnce(&WeakEntity<Self>, &mut AsyncApp) + 'static,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            f(&this, cx);
        })
    }

    /// Runs `f` after what GPUI does now, such as a frame.
    pub(super) fn defer(
        window: &Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            this.update(cx, |this, cx| f(this, window, cx)).ok();
        });
    }
}
