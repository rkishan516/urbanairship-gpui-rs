//! The message for one embedded id in one window, whichever views there are for it.

use std::{panic::Location, sync::Arc};

use airship::{DisplayOutcome, EmbeddedMessage, EmbeddedViews, SceneSession};
use airship_scene_view::{SceneView, SceneViewEvent};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Element, ElementId, Entity, EntityId,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Subscription, Task,
    WeakEntity, Window, WindowId,
};

use crate::{
    scene,
    sdk::{self, AirshipExt, Sdk},
};

/// One message for all views with the same embedded id in the same window.
///
/// While such views are on the page, exactly one of them has the message and draws it: the one
/// that came first. The others have no message and draw their placeholder. When it leaves the
/// page, the next one has the message, with the same [`SceneView`], so the message goes on
/// where it was and is not displayed a second time.
///
/// While no such view is on the page, the message waits for all of them. Each says that it has
/// it, and the first to come on the page gets it.
///
/// GPUI tells only after a frame which views were in it. The views in a frame therefore settle
/// among themselves, with [`DrawnOnce`], which of them draws the message there: the one that
/// has it, or if that one is not in the frame, the first that is new on the page.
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
    /// The view that draws the message in the frame that is under way.
    drawn_by: Option<EntityId>,
    _follow: Task<()>,
}

pub(crate) struct Showing {
    pub message: EmbeddedMessage,
    pub view: Entity<SceneView>,
    pub is_displayed: bool,
    session: SceneSession,
    _events: Subscription,
}

/// What a view draws in a frame.
pub(crate) enum Content {
    /// Drawn with [`DrawnOnce`], because another view may draw the message in the same frame.
    Scene(Entity<SceneView>),
    /// Nothing yet. A message counts as displayed when it is first rendered, and the app may
    /// render its views hidden. They keep it back until one of them is on the page. The
    /// placeholder would say meanwhile that there is no message.
    KeptBack,
    Placeholder,
}

/// Where the views of a window find the slot that they share.
#[derive(Default)]
pub(crate) struct Slots(Vec<Key>);

struct Key {
    window: WindowId,
    id: String,
    slot: WeakEntity<Slot>,
}

/// Runs after the frame that is under way, and before the next one.
pub(crate) fn after_frame<T: 'static>(cx: &mut Context<T>, act: impl FnOnce(&mut T) + 'static) {
    let entity = cx.weak_entity();
    cx.defer(move |cx| {
        entity.update(cx, |entity, _| act(entity)).ok();
    });
}

/// There is none if the SDK does not run.
pub(crate) fn slot(id: &str, window: &mut Window, cx: &mut App) -> Option<Entity<Slot>> {
    let window_id = window.window_handle().window_id();
    let Slots(slots) = &cx.try_global::<Sdk>()?.slots;
    let known = slots
        .iter()
        .find(|it| it.window == window_id && it.id == id)
        .and_then(|it| it.slot.upgrade());
    if let Some(slot) = known {
        slot.update(cx, |slot, cx| slot.refresh(window, cx));
        return Some(slot);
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
                this.update_in(cx, |this, window, cx| {
                    this.show_first(window, cx);
                    // A view that was made during a draw has taken over the change already, but
                    // GPUI drops a notification from a draw.
                    cx.notify();
                })
                .ok();
            }
        });
        let mut this = Self {
            id: id.to_owned(),
            offers,
            listed: Arc::default(),
            closed: Vec::new(),
            showing: None,
            on_page: Vec::new(),
            drawn_by: None,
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

    /// The message, if `view` has it.
    pub fn showing_in(&self, view: EntityId) -> Option<&Showing> {
        let has_it = self.on_page.is_empty() || self.is_first(view);
        self.showing.as_ref().filter(|_| has_it)
    }

    pub fn content_of(&self, view: EntityId) -> Content {
        let Some(showing) = &self.showing else {
            return Content::Placeholder;
        };
        if self.is_on_page(view) && !self.is_first(view) {
            Content::Placeholder
        } else if showing.is_displayed || !self.on_page.is_empty() {
            Content::Scene(showing.view.clone())
        } else {
            Content::KeptBack
        }
    }

    pub fn is_on_page(&self, view: EntityId) -> bool {
        self.on_page.contains(&view)
    }

    fn is_first(&self, view: EntityId) -> bool {
        self.on_page.first() == Some(&view)
    }

    /// Whether `view` draws the message in the frame that is under way. A view that is new on
    /// the page loses it again if the one that has the message asks after it.
    fn claim(&mut self, view: EntityId, cx: &mut Context<Self>) -> bool {
        if self.drawn_by.is_none() {
            after_frame(cx, |slot| slot.drawn_by = None);
        }
        if self.drawn_by.is_none() || self.is_first(view) {
            self.drawn_by = Some(view);
        }
        self.drawn_by == Some(view)
    }

    pub fn came_on_page(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.on_page.push(view);
        self.show_first(window, cx);
        cx.notify();
        self.sync_clock(window, cx);
    }

    /// The view is no longer drawn, or gone for good.
    pub fn left_page(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        self.on_page.retain(|it| *it != view);
        cx.notify();
        self.sync_clock(window, cx);
    }

    /// The window of the view closed, but the app keeps the view.
    pub fn window_closed(&mut self, view: EntityId, cx: &mut Context<Self>) {
        self.on_page.retain(|it| *it != view);
        if self.on_page.is_empty()
            && let Some(showing) = &self.showing
        {
            showing.view.update(cx, |view, _| view.window_closed());
        }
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
        let view = scene::open(Arc::new(layout), &message.message.details, window, cx);
        Ok(Showing {
            session: cx.airship().scenes().embedded_session(&message),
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

/// Draws the message, but only in one view per frame.
///
/// GPUI places all elements of a frame before it paints the first one. When a view is asked to
/// paint, it is therefore settled which view draws the message.
pub(crate) struct DrawnOnce {
    slot: Entity<Slot>,
    view: EntityId,
    scene: AnyElement,
}

impl DrawnOnce {
    pub fn new(slot: Entity<Slot>, view: EntityId, scene: Entity<SceneView>) -> Self {
        Self {
            slot,
            view,
            scene: scene.into_any_element(),
        }
    }
}

impl Element for DrawnOnce {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.scene.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.slot.update(cx, |slot, cx| slot.claim(self.view, cx)) {
            self.scene.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.slot.read(cx).drawn_by == Some(self.view) {
            self.scene.paint(window, cx);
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
