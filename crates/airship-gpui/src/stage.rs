//! Which window shows what: the layers there are, and the messages that wait for one.

use std::{collections::VecDeque, mem, sync::Arc, time::Duration};

use airship::{DisplayOutcome, PreparedMessage, SceneSession, layout::model::AirshipLayout};
use futures::{
    channel::oneshot,
    future::{Either, select},
};
use gpui::{AnyWindowHandle, App, AppContext, EntityId, WeakEntity, Window, WindowId};

use crate::{
    layer::AirshipLayer,
    lifecycle,
    sdk::{self, Sdk},
};

/// How long a message waits for a window, for example while the app starts. It is tried again
/// later, but the first time only after 15 seconds.
const LAYER_WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct Stage {
    /// Ends with the one whose window was active last.
    layers: Vec<Place>,
    waiting: VecDeque<Display>,
    wanted: Vec<oneshot::Sender<()>>,
    is_closed: bool,
}

#[derive(Clone)]
pub(crate) struct Place {
    pub window: AnyWindowHandle,
    layer: WeakEntity<AirshipLayer>,
    drawing: Drawing,
}

/// An app can keep a layer that it does not draw.
#[derive(Clone, Copy, PartialEq)]
enum Drawing {
    /// Its window may be about to open.
    NotYet,
    Now,
    Stopped,
}

/// A message on its way to the screen.
pub(crate) struct Display {
    pub id: u64,
    pub message: PreparedMessage,
    pub layout: Arc<AirshipLayout>,
    pub session: SceneSession,
    pub done: oneshot::Sender<DisplayOutcome>,
}

impl Place {
    /// Fails if the window is gone, or busy because the caller is in the middle of its update.
    pub fn update<T>(
        &self,
        cx: &mut App,
        change: impl FnOnce(&mut AirshipLayer, &mut Window, &mut gpui::Context<AirshipLayer>) -> T,
    ) -> gpui::Result<T> {
        self.window.update(cx, |_, window, cx| {
            self.layer.update(cx, |layer, cx| change(layer, window, cx))
        })?
    }
}

fn last(drawing: Drawing, cx: &App) -> Option<Place> {
    let layers = &cx.try_global::<Sdk>()?.stage.layers;
    let last = layers.iter().rfind(|place| place.drawing == drawing);
    last.cloned()
}

/// The layer that messages, notifications and preference centers appear in. There is none while
/// nobody would see them.
pub(crate) fn drawn_front(cx: &App) -> Option<Place> {
    last(Drawing::Now, cx)
}

/// The front layer, also if its first frame is still to come.
pub(crate) fn usable_front(cx: &App) -> Option<Place> {
    drawn_front(cx).or_else(|| last(Drawing::NotYet, cx))
}

fn front(cx: &App) -> Option<Place> {
    drawn_front(cx).or_else(|| cx.try_global::<Sdk>()?.stage.layers.last().cloned())
}

pub(crate) fn front_window(cx: &App) -> Option<AnyWindowHandle> {
    front(cx).map(|place| place.window)
}

pub(crate) fn is_front(layer: EntityId, cx: &App) -> bool {
    front(cx).is_some_and(|place| place.layer.entity_id() == layer)
}

/// The layer is older than the running SDK, or outlived its window.
pub(crate) fn is_missing(layer: EntityId, cx: &App) -> bool {
    let stage = cx.try_global::<Sdk>().map(|sdk| &sdk.stage);
    stage.is_some_and(|stage| {
        let mut layers = stage.layers.iter();
        !stage.is_closed && layers.all(|place| place.layer.entity_id() != layer)
    })
}

pub(crate) fn has_layer(window: WindowId, cx: &App) -> bool {
    let layers = cx.try_global::<Sdk>().map(|sdk| &sdk.stage.layers);
    layers
        .into_iter()
        .flatten()
        .any(|place| place.window.window_id() == window)
}

pub(crate) fn enter(window: AnyWindowHandle, layer: WeakEntity<AirshipLayer>, cx: &mut App) {
    let place = Place {
        window,
        layer,
        drawing: Drawing::NotYet,
    };
    sdk::update(cx, |sdk| sdk.stage.layers.insert(0, place));
}

/// The app began to draw the layer, or stopped it.
pub(crate) fn set_on_page(layer: EntityId, is_on_page: bool, cx: &mut App) {
    let wanted = sdk::update(cx, |sdk| {
        let layers = &mut sdk.stage.layers;
        let place = layers
            .iter_mut()
            .find(|place| place.layer.entity_id() == layer)?;
        place.drawing = if is_on_page {
            Drawing::Now
        } else {
            Drawing::Stopped
        };
        is_on_page.then(|| mem::take(&mut sdk.stage.wanted))
    });
    for wanted in wanted.flatten().into_iter().flatten() {
        let _ = wanted.send(());
    }
    redraw(cx);
    cx.defer(show_waiting);
}

pub(crate) fn leave(layer: EntityId, cx: &mut App) {
    sdk::update(cx, |sdk| {
        let layers = &mut sdk.stage.layers;
        layers.retain(|place| place.layer.entity_id() != layer);
    });
    redraw(cx);
    cx.defer(show_waiting);
    lifecycle::check(cx);
}

/// The window of the layer became active.
pub(crate) fn raise(layer: EntityId, cx: &mut App) {
    sdk::update(cx, |sdk| {
        let layers = &mut sdk.stage.layers;
        let raised = layers
            .iter()
            .position(|place| place.layer.entity_id() == layer);
        if let Some(raised) = raised {
            let place = layers.remove(raised);
            layers.push(place);
        }
    });
    redraw(cx);
}

/// An app may keep the layer of a closed window.
pub(crate) fn window_closed(window: WindowId, cx: &mut App) {
    let left = sdk::update(cx, |sdk| {
        let layers = sdk.stage.layers.iter();
        layers
            .filter(|place| place.window.window_id() == window)
            .map(|place| place.layer.clone())
            .collect::<Vec<_>>()
    });
    for layer in left.into_iter().flatten() {
        layer.update(cx, |layer, cx| layer.leave(cx)).ok();
        leave(layer.entity_id(), cx);
    }
    lifecycle::check(cx);
}

/// Notifications move with the front layer.
fn redraw(cx: &mut App) {
    let layers = sdk::update(cx, |sdk| {
        let layers = sdk.stage.layers.iter();
        layers
            .map(|place| place.layer.entity_id())
            .collect::<Vec<_>>()
    });
    for layer in layers.into_iter().flatten() {
        cx.notify(layer);
    }
}

/// Answers once a layer is drawn, and drops `ready` if none comes.
pub(crate) fn when_ready(ready: oneshot::Sender<()>, cx: &mut App) {
    if drawn_front(cx).is_some() {
        let _ = ready.send(());
        return;
    }
    let (drawn, layer_drawn) = oneshot::channel();
    sdk::update(cx, |sdk| {
        let wanted = &mut sdk.stage.wanted;
        wanted.retain(|wanted| !wanted.is_canceled());
        wanted.push(drawn);
    });
    let too_late = cx.background_executor().timer(LAYER_WAIT);
    cx.background_spawn(async move {
        if let Either::Left((Ok(()), _)) = select(layer_drawn, too_late).await {
            let _ = ready.send(());
        }
    })
    .detach();
}

pub(crate) fn present(display: Display, cx: &mut App) {
    sdk::update(cx, |sdk| sdk.stage.waiting.push_back(display));
    cx.defer(show_waiting);
}

/// Shows what was meant for a layer that is gone in another one.
pub(crate) fn present_again(displays: Vec<Display>, cx: &mut App) {
    sdk::update(cx, |sdk| {
        for display in displays.into_iter().rev() {
            sdk.stage.waiting.push_front(display);
        }
    });
    cx.defer(show_waiting);
}

/// Takes a message away without an answer. Nothing happens if it is gone already.
pub(crate) fn withdraw(id: u64, cx: &mut App) {
    let layers = sdk::update(cx, |sdk| {
        sdk.stage.waiting.retain(|display| display.id != id);
        sdk.stage.layers.clone()
    });
    for place in layers.into_iter().flatten() {
        place
            .layer
            .update(cx, |layer, cx| layer.withdraw(id, cx))
            .ok();
    }
}

/// The app quits: what is on screen counts as closed by the user, and the rest shows next time.
pub(crate) fn close(cx: &mut App) {
    let layers = sdk::update(cx, |sdk| {
        sdk.stage.is_closed = true;
        sdk.stage.waiting.clear();
        mem::take(&mut sdk.stage.layers)
    });
    for place in layers.into_iter().flatten() {
        place.layer.update(cx, |layer, cx| layer.leave(cx)).ok();
    }
}

/// The app quits, and nothing more is shown.
pub(crate) fn is_closed(cx: &App) -> bool {
    cx.try_global::<Sdk>()
        .is_some_and(|sdk| sdk.stage.is_closed)
}

fn show_waiting(cx: &mut App) {
    while let Some(place) = drawn_front(cx) {
        let is_idle = |sdk: &mut Sdk| sdk.stage.waiting.is_empty() || sdk.stage.is_closed;
        if sdk::update(cx, is_idle).unwrap_or(true) {
            return;
        }
        let shown = place.update(cx, |layer, window, cx| {
            let waiting = sdk::update(cx, |sdk| mem::take(&mut sdk.stage.waiting));
            for display in waiting.into_iter().flatten() {
                layer.show(display, window, cx);
            }
        });
        if shown.is_err() {
            leave(place.layer.entity_id(), cx);
        }
    }
}
