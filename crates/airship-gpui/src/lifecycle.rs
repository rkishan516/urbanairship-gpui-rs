//! Tells the SDK whether the user is with the app.

use std::time::Duration;

use gpui::{App, Task};

use crate::{
    sdk::{self, AirshipExt, Sdk},
    stage,
};

/// Between two windows of the app there is a moment in which none is active.
const GRACE: Duration = Duration::from_millis(500);
/// How often to look when nothing tells. Only a layer tells when its window becomes active, and
/// GPUI has no word for a new window without one.
const UNOBSERVED: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Lifecycle {
    is_foreground: bool,
    watch: Option<Task<()>>,
}

/// Call when a window became active, or stopped being so.
pub(crate) fn check(cx: &mut App) {
    let active = cx.active_window();
    if active.is_some() {
        enter(cx);
    }
    let is_observed = active.is_some_and(|window| stage::has_layer(window.window_id(), cx));
    let watch = (!is_observed).then(|| {
        cx.spawn(async move |cx| {
            let mut wait = GRACE;
            loop {
                cx.background_executor().timer(wait).await;
                cx.update(|cx| match cx.active_window() {
                    Some(_) => enter(cx),
                    None => leave(cx),
                });
                wait = UNOBSERVED;
            }
        })
    });
    sdk::update(cx, |sdk| sdk.lifecycle.watch = watch);
}

fn enter(cx: &mut App) {
    if set_foreground(true, cx) {
        cx.airship().foreground();
    }
}

fn leave(cx: &mut App) {
    if set_foreground(false, cx) {
        cx.airship().background();
    }
}

/// Whether that is news.
fn set_foreground(is_foreground: bool, cx: &mut App) -> bool {
    let change = |sdk: &mut Sdk| {
        std::mem::replace(&mut sdk.lifecycle.is_foreground, is_foreground) != is_foreground
    };
    sdk::update(cx, change).unwrap_or(false)
}
