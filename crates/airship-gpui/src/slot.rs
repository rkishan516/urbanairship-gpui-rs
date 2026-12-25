//! The message for one embedded id in one window, whichever views there are for it.

use std::sync::Arc;

use airship::{DisplayOutcome, EmbeddedMessage, EmbeddedViews, SceneSession};
use airship_scene_view::{SceneView, SceneViewEvent};
use gpui::{
    App, AppContext, Context, Entity, EntityId, Subscription, Task, WeakEntity, Window, WindowId,
};

use crate::{
    scene::{self, ShownMessage},
    sdk::{self, AirshipExt, Sdk},
};

pub(crate) struct Slot {
    id: String,
    offers: EmbeddedViews,
    /// What the SDK offered when the slot last looked, the most important first.
    listed: Arc<[EmbeddedMessage]>,
    /// Closed here, but the SDK still lists them.
    closed: Vec<EmbeddedMessage>,
    showing: Option<Showing>,
    /// The views that are drawn, in the order in which they came.
    on_page: Vec<EntityId>,
    /// The view that shows the message. It stays the one while no view is drawn.
    host: Option<EntityId>,
    _follow: Task<()>,
}

pub(crate) struct Showing {
    pub message: EmbeddedMessage,
    pub view: Entity<SceneView>,
    pub is_displayed: bool,
    session: SceneSession,
    _events: Subscription,
}

/// Where the views of a window find the slot that they share.
#[derive(Default)]
pub(crate) struct Slots(Vec<Key>);

struct Key {
    window: WindowId,
    id: String,
    slot: WeakEntity<Slot>,
}

/// There is none if the SDK does not run.
pub(crate) fn slot(id: &str, window: &mut Window, cx: &mut App) -> Option<Entity<Slot>> {
    let window_id = window.window_handle().window_id();
    let Slots(slots) = &cx.try_global::<Sdk>()?.slots;
    let known = slots
        .iter()
        .find(|it| it.window == window_id && it.id == id)
        .and_then(|it| it.slot.upgrade());
    if known.is_some() {
        return known;
    }
    let slot = cx.new(|cx| Slot::new(id, window, cx));
    let key = Key {
        window: window_id,
        id: id.to_owned(),
        slot: slot.downgrade(),
    };
    sdk::update(cx, |sdk| {
        let Slots(slots) = &mut sdk.slots;
        slots.retain(|it| it.slot.upgrade().is_some());
        slots.push(key);
    });
    Some(slot)
}

impl Slot {
    fn new(id: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offers = cx.airship().embedded().clone();
        let mut changes = offers.messages(id);
        let follow = cx.spawn_in(window, async move |this, cx| {
            while changes.changed().await.is_ok() {
                if this.update(cx, |this, _| this.take_offers()).is_err() {
                    return;
                }
                // Fails while the app keeps the views without a window.
                this.update_in(cx, Self::show_first).ok();
            }
        });
        let mut this = Self {
            id: id.to_owned(),
            offers,
            listed: Arc::default(),
            closed: Vec::new(),
            showing: None,
            on_page: Vec::new(),
            host: None,
            _follow: follow,
        };
        this.refresh(window, cx);
        this
    }

    /// Takes over what the SDK offers at this moment. The slot hears of every change by itself,
    /// but only when GPUI runs its tasks again.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_offers();
        self.show_first(window, cx);
    }

    fn take_offers(&mut self) {
        let listed = self.offers.messages(&self.id).borrow().clone();
        self.closed.retain(|it| is_in(it, &listed));
        self.listed = listed;
    }

    /// The message, if `view` is the place for it.
    pub fn showing_in(&self, view: EntityId) -> Option<&Showing> {
        let is_place = self.host.is_none_or(|host| host == view);
        self.showing.as_ref().filter(|_| is_place)
    }

    pub fn is_on_page(&self, view: EntityId) -> bool {
        self.on_page.contains(&view)
    }

    pub fn came_on_page(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.on_page.push(view);
        self.show_first(window, cx);
        self.choose_host(window, cx);
    }

    pub fn left_page(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.on_page.retain(|it| *it != view);
        self.choose_host(window, cx);
    }

    /// The window of the view closed, but the app keeps the view.
    pub fn window_closed(&mut self, view: EntityId, cx: &mut Context<Self>) {
        self.on_page.retain(|it| *it != view);
        if self.on_page.is_empty()
            && let Some(showing) = &self.showing
        {
            showing.view.update(cx, |view, _| view.window_closed());
        }
    }

    /// The view is gone for good.
    pub fn forget(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.host = self.host.filter(|host| *host != view);
        self.left_page(view, window, cx);
    }

    fn choose_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.host.is_some_and(|host| self.is_on_page(host)) {
            self.host = self.on_page.first().copied().or(self.host);
        }
        self.sync_clock(window, cx);
        cx.notify();
    }

    fn sync_clock(&self, window: &mut Window, cx: &mut App) {
        if let Some(showing) = &self.showing {
            let is_on_page = !self.on_page.is_empty();
            showing
                .view
                .update(cx, |view, cx| view.set_on_page(is_on_page, window, cx));
        }
    }

    /// A message that is no longer listed was closed in another window, which reported it, or
    /// the app switched messages off. Neither is a decision of the user here.
    fn show_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        loop {
            let next = self.listed.iter().find(|it| !is_in(it, &self.closed));
            if let (Some(showing), Some(next)) = (&self.showing, next)
                && is_same(&showing.message, next)
            {
                return;
            }
            self.showing = None;
            cx.notify();
            let Some(next) = next.cloned() else {
                return;
            };
            match self.open(next.clone(), window, cx) {
                Ok(showing) => {
                    self.showing = Some(showing);
                    self.sync_clock(window, cx);
                    return;
                }
                Err(reason) => self.close(next, DisplayOutcome::NotDisplayable(reason)),
            }
        }
    }

    fn open(
        &self,
        message: EmbeddedMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Showing, String> {
        let layout = scene::layout_of(&message.message.message)?;
        let session = cx.airship().scenes().embedded_session(&message);
        let shown = ShownMessage {
            details: message.message.details.clone(),
            session: session.clone(),
        };
        let view = scene::open(Arc::new(layout), shown, window, cx);
        Ok(Showing {
            session,
            _events: cx.subscribe_in(&view, window, Self::follow),
            message,
            view,
            is_displayed: false,
        })
    }

    fn close(&mut self, message: EmbeddedMessage, outcome: DisplayOutcome) {
        message.dismiss(outcome);
        self.closed.push(message);
    }

    fn follow(
        &mut self,
        view: &Entity<SceneView>,
        event: &SceneViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(showing) = self.showing.as_mut().filter(|it| it.view == *view) else {
            return;
        };
        scene::pass_on(event, &showing.session);
        if matches!(event, SceneViewEvent::Displayed) {
            showing.is_displayed = true;
            cx.notify();
        } else if let Some(outcome) = scene::outcome(event)
            && let Some(Showing { message, .. }) = self.showing.take()
        {
            self.close(message, outcome);
            self.show_first(window, cx);
        }
    }
}

fn is_in(message: &EmbeddedMessage, messages: &[EmbeddedMessage]) -> bool {
    messages.iter().any(|other| is_same(message, other))
}

/// The same run of the same message. A later run is another one.
pub(crate) fn is_same(one: &EmbeddedMessage, other: &EmbeddedMessage) -> bool {
    Arc::ptr_eq(&one.message.message, &other.message.message)
}
