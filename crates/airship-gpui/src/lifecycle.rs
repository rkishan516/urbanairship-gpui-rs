//! Tells the SDK whether the user is with the app.

use std::time::Duration;

use gpui::{App, Task};

use crate::{
    sdk::{self, AirshipExt, Sdk},
    stage,
};

/// Between two windows of the app there is a moment in which none is active.
const GRACE: Duration = Duration::from_millis(500);
/// How often to look while a window without a layer is active: nothing tells when it stops.
const UNOBSERVED: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Lifecycle {
    is_foreground: bool,
    leaving: Option<Task<()>>,
}

/// Call when a window became active, or stopped being so.
pub(crate) fn check(cx: &mut App) {
    let active = cx.active_window();
    if active.is_some() {
        enter(cx);
    }
    // The next change is told by the layer.
    if active.is_some_and(|window| stage::has_layer(window.window_id(), cx)) {
        return;
    }
    if !cx
        .try_global::<Sdk>()
        .is_some_and(|sdk| sdk.lifecycle.is_foreground)
    {
        return;
    }
    let leaving = cx.spawn(async move |cx| {
        let mut wait = GRACE;
        loop {
            cx.background_executor().timer(wait).await;
            if !cx.update(|cx| cx.active_window().is_some()) {
                return cx.update(leave);
            }
            wait = UNOBSERVED;
        }
    });
    sdk::update(cx, |sdk| sdk.lifecycle.leaving = Some(leaving));
}

fn enter(cx: &mut App) {
    let was_away = sdk::update(cx, |sdk| {
        sdk.lifecycle.leaving = None;
        !std::mem::replace(&mut sdk.lifecycle.is_foreground, true)
    });
    if was_away == Some(true) {
        cx.airship().foreground();
    }
}

fn leave(cx: &mut App) {
    sdk::update(cx, |sdk| sdk.lifecycle.is_foreground = false);
    cx.airship().background();
}
