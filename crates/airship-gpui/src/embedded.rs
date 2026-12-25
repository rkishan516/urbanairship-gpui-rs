use std::rc::Rc;

use airship::{EmbeddedMessage, MessageDetails};
use airship_scene_view::SceneView;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, prelude::FluentBuilder,
};

use crate::{
    presence::{Presence, Present, presence_marker},
    slot::{Slot, is_same, slot},
};

type Placeholder = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// The place in the app for the messages with one embedded id.
///
/// Shows the most important message, and after it is closed the next one. A message that
/// shows stays until it is closed, also when a more important one comes.
///
/// The view is as wide as its parent, and as high as the message. A message whose height is a
/// percentage takes it of the parent, so give the parent a height. Without a message the view
/// is as high as its placeholder.
///
/// A message counts as displayed when the view is first drawn with it. While the app does not
/// draw the view, for example because it is in a hidden tab, a story in it stands still.
///
/// Of several views with the same id in a window, the one that was drawn first shows the
/// message. When it leaves the page, the message moves on to the next, as it is. Two windows
/// each show the message, and each of them counts as a display. A view belongs to the window it
/// was made in, also after it moved to another one.
pub struct EmbeddedView {
    id: String,
    placeholder: Option<Placeholder>,
    slot: Option<Entity<Slot>>,
    message: Option<EmbeddedMessage>,
    /// The message that the app heard of last, while it is still there or its successor has yet
    /// to be drawn.
    announced: Option<EmbeddedMessage>,
    presence: Presence,
    _subscriptions: Vec<Subscription>,
}

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "one event per message, and easier to match on"
)]
pub enum EmbeddedViewEvent {
    /// A message came into view. It may be the one after another that was just closed.
    Shown(MessageDetails),
    /// The last message that came into view is gone, no other follows, and the placeholder shows.
    Emptied,
}

impl EventEmitter<EmbeddedViewEvent> for EmbeddedView {}

impl EmbeddedView {
    /// Makes the place for the messages with this embedded id, as `EmbeddedViewManager.create()`
    /// of the web SDK does. A message that waits for the id is in the view from the start.
    ///
    /// Shows only the placeholder if [`init`](crate::init) failed, or was not called yet.
    pub fn new(id: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = id.into();
        let slot = slot(&id, window, cx);
        let mut subscriptions = Vec::new();
        if let Some(slot) = &slot {
            subscriptions.push(cx.observe(slot, |this, slot, cx| this.sync(&slot, cx)));
            let view = cx.entity_id();
            let slot = slot.clone();
            subscriptions.push(cx.on_release_in(window, move |_, window, cx| {
                slot.update(cx, |slot, cx| slot.forget(view, window, cx));
            }));
        }
        let mut this = Self {
            id,
            placeholder: None,
            slot,
            message: None,
            announced: None,
            presence: Presence::default(),
            _subscriptions: subscriptions,
        };
        if let Some(slot) = this.slot.clone() {
            this.sync(&slot, cx);
        }
        this
    }

    /// What to show while there is no message. Nothing by default.
    #[must_use]
    pub fn placeholder<E: IntoElement>(
        mut self,
        draw: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.placeholder = Some(Rc::new(move |window, cx| {
            draw(window, cx).into_any_element()
        }));
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The message in this view, also if the app does not draw the view yet.
    pub fn message(&self) -> Option<&MessageDetails> {
        Some(&self.message.as_ref()?.message.details)
    }

    /// Puts the message that waits for this view into it now, as `View.render()` of the web
    /// SDK does, and returns it. GPUI paints it with the next frame.
    ///
    /// The view follows its messages by itself, but hears of a change only when GPUI runs its
    /// tasks again. Call this where the app cannot wait for that, for example to read
    /// [`message`](Self::message) right after what made a message come.
    ///
    /// A message that shows already stays as it is. `None` also in a view that leaves the
    /// message to another one with the same id.
    pub fn render_now(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&MessageDetails> {
        if let Some(slot) = self.slot.clone() {
            slot.update(cx, |slot, cx| slot.refresh(window, cx));
            self.sync(&slot, cx);
        }
        self.message()
    }

    fn sync(&mut self, slot: &Entity<Slot>, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        let slot = slot.read(cx);
        let showing = slot.showing_in(view);
        self.message = showing.map(|it| it.message.clone());
        let displayed = showing.filter(|it| it.is_displayed && slot.is_on_page(view));
        let displayed = displayed.map(|it| it.message.clone());
        if self.message.is_none() {
            if self.announced.take().is_some() {
                cx.emit(EmbeddedViewEvent::Emptied);
            }
        } else if let Some(message) = displayed
            && !(self.announced.as_ref()).is_some_and(|it| is_same(it, &message))
        {
            cx.emit(EmbeddedViewEvent::Shown(message.message.details.clone()));
            self.announced = Some(message);
        }
        cx.notify();
    }

    /// A message counts as displayed when it is first rendered. A view that the app renders
    /// hidden has to keep it back until then.
    fn scene_to_draw(&self, cx: &Context<Self>) -> Option<Entity<SceneView>> {
        let slot = self.slot.as_ref()?.read(cx);
        let view = cx.entity_id();
        let showing = slot.showing_in(view)?;
        (showing.is_displayed || slot.is_on_page(view)).then(|| showing.view.clone())
    }
}

impl Present for EmbeddedView {
    fn presence(&mut self) -> &mut Presence {
        &mut self.presence
    }

    fn presence_changed(&mut self, is_on_page: bool, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        if let Some(slot) = self.slot.clone() {
            slot.update(cx, |slot, cx| {
                if is_on_page {
                    slot.came_on_page(view, window, cx);
                } else {
                    slot.left_page(view, window, cx);
                }
            });
        }
    }

    fn window_closed(&mut self, cx: &mut Context<Self>) {
        let view = cx.entity_id();
        if let Some(slot) = &self.slot {
            slot.update(cx, |slot, cx| slot.window_closed(view, cx));
        }
    }
}

impl Render for EmbeddedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scene = self.scene_to_draw(cx);
        let takes_height = (scene.as_ref()).is_some_and(|it| it.read(cx).takes_height_from_host());
        let content = scene
            .map(IntoElement::into_any_element)
            .or_else(|| self.placeholder.as_ref().map(|draw| draw(window, cx)));
        div()
            .w_full()
            // A share of the parent's height reaches the message only through a view that is
            // as high as the parent.
            .when(takes_height, |view| view.h_full())
            .children(content)
            .child(presence_marker(cx))
    }
}
