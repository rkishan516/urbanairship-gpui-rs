//! The messages for one embedded id, whichever views there are for it.

use std::{collections::HashMap, sync::Arc};

use airship::{DisplayOutcome, EmbeddedMessage, EmbeddedViews, layout::model::AirshipLayout};
use airship_scene_view::SceneView;
use gpui::{App, AppContext, Context, Entity, Task, WeakEntity, WindowId};

use crate::{
    scene,
    sdk::{self, AirshipExt, Sdk},
};

/// What all views of the app with one embedded id have in common: the message that is on, and
/// that it is over for all of them once it is closed in one. Each view shows a scene of its own.
pub(crate) struct Slot {
    id: String,
    offers: EmbeddedViews,
    /// Closed here, but the SDK still lists them.
    closed: Vec<EmbeddedMessage>,
    offer: Option<Offer>,
    /// The scene that each window drew last.
    drawn: HashMap<WindowId, WeakEntity<SceneView>>,
    _follow: Task<()>,
}

#[derive(Clone)]
pub(crate) struct Offer {
    pub message: EmbeddedMessage,
    pub layout: Arc<AirshipLayout>,
}

/// Where the views find the slot that they share.
#[derive(Default)]
pub(crate) struct Slots(HashMap<String, WeakEntity<Slot>>);

/// There is none if the SDK does not run.
pub(crate) fn slot(id: &str, cx: &mut App) -> Option<Entity<Slot>> {
    let Slots(slots) = &cx.try_global::<Sdk>()?.slots;
    if let Some(slot) = slots.get(id).and_then(WeakEntity::upgrade) {
        slot.update(cx, Slot::refresh);
        return Some(slot);
    }
    let slot = cx.new(|cx| Slot::new(id, cx));
    sdk::update(cx, |sdk| {
        let Slots(slots) = &mut sdk.slots;
        slots.retain(|_, slot| slot.upgrade().is_some());
        slots.insert(id.to_owned(), slot.downgrade());
    });
    Some(slot)
}

impl Slot {
    fn new(id: &str, cx: &mut Context<Self>) -> Self {
        let offers = cx.airship().embedded().clone();
        let mut changes = offers.messages(id);
        let follow = cx.spawn(async move |this, cx| {
            while changes.changed().await.is_ok() {
                let followed = this.update(cx, |this, cx| {
                    this.refresh(cx);
                    // A view that was made during a draw has taken over the change already, but
                    // GPUI drops a notification from a draw.
                    cx.notify();
                });
                if followed.is_err() {
                    return;
                }
            }
        });
        let mut this = Self {
            id: id.to_owned(),
            offers,
            closed: Vec::new(),
            offer: None,
            drawn: HashMap::new(),
            _follow: follow,
        };
        this.refresh(cx);
        this
    }

    pub fn offer(&self) -> Option<&Offer> {
        self.offer.as_ref()
    }

    /// Takes over what the SDK offers at this moment. The slot hears of every change by itself,
    /// but only when GPUI runs its tasks again.
    ///
    /// A message that the SDK no longer lists was not closed by the user. The app switched
    /// messages off, for example.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let listed = self.offers.messages(&self.id).borrow().clone();
        self.closed.retain(|it| is_in(it, &listed));
        for message in listed.iter() {
            if is_in(message, &self.closed) {
                continue;
            }
            if (self.offer.as_ref()).is_some_and(|it| is_same(&it.message, message)) {
                return;
            }
            match scene::layout_of(&message.message.message) {
                Ok(layout) => {
                    self.offer = Some(Offer {
                        message: message.clone(),
                        layout: Arc::new(layout),
                    });
                    cx.notify();
                    return;
                }
                Err(reason) => {
                    message.dismiss(DisplayOutcome::NotDisplayable(reason));
                    self.closed.push(message.clone());
                }
            }
        }
        if self.offer.take().is_some() {
            cx.notify();
        }
    }

    /// Ends the message in every view, and goes on to the next one.
    pub fn close(
        &mut self,
        message: EmbeddedMessage,
        outcome: DisplayOutcome,
        cx: &mut Context<Self>,
    ) {
        if is_in(&message, &self.closed) {
            return;
        }
        message.dismiss(outcome);
        self.closed.push(message);
        self.refresh(cx);
    }

    /// A scene of the message in this window, to measure a view by that has none yet.
    pub fn drawn_in(&self, window: WindowId) -> Option<Entity<SceneView>> {
        self.drawn.get(&window)?.upgrade()
    }

    pub fn draws(&mut self, scene: &Entity<SceneView>, window: WindowId) {
        self.drawn.insert(window, scene.downgrade());
    }
}

fn is_in(message: &EmbeddedMessage, messages: &[EmbeddedMessage]) -> bool {
    messages.iter().any(|other| is_same(message, other))
}

/// The same run of the same message. A later run is another one.
pub(crate) fn is_same(one: &EmbeddedMessage, other: &EmbeddedMessage) -> bool {
    Arc::ptr_eq(&one.message.message, &other.message.message)
}
