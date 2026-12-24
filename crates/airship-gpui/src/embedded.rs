use std::{rc::Rc, sync::Arc};

use airship::{DisplayOutcome, EmbeddedMessage, MessageDetails, SceneSession};
use airship_scene_view::{SceneView, SceneViewEvent};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, Styled,
    Subscription, Task, Window, div,
};

use crate::{scene, sdk::AirshipExt};

type Placeholder = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// The place in the app for the messages with one embedded id.
///
/// Shows the most important message, and after it is closed the next one. The view is as wide
/// as its parent. Its height is that of the message, or of the parent for a message whose
/// height is a percentage.
pub struct EmbeddedView {
    id: String,
    placeholder: Option<Placeholder>,
    showing: Option<Showing>,
    /// Closed here, but the SDK still lists it.
    closed: Option<EmbeddedMessage>,
    _follow: Task<()>,
}

struct Showing {
    message: EmbeddedMessage,
    session: SceneSession,
    view: Entity<SceneView>,
    is_displayed: bool,
    _events: Subscription,
}

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "one event per message, and easier to match on"
)]
pub enum EmbeddedViewEvent {
    /// A message came into view.
    Shown(MessageDetails),
    /// There is no message any more, and the placeholder shows.
    Emptied,
}

impl EventEmitter<EmbeddedViewEvent> for EmbeddedView {}

impl EmbeddedView {
    pub fn new(id: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = id.into();
        let messages = cx.try_airship().map(|it| it.embedded().messages(&id));
        let follow = cx.spawn_in(window, async move |this, cx| {
            let Some(mut messages) = messages else {
                return;
            };
            loop {
                let current = messages.borrow_and_update().clone();
                let shown = this.update_in(cx, |this, window, cx| {
                    this.show_first(&current, window, cx);
                });
                if shown.is_err() || messages.changed().await.is_err() {
                    return;
                }
            }
        });
        Self {
            id,
            placeholder: None,
            showing: None,
            closed: None,
            _follow: follow,
        }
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

    /// The message in view.
    pub fn message(&self) -> Option<&MessageDetails> {
        let showing = self.showing.as_ref()?;
        Some(&showing.message.message.details)
    }

    fn show_first(
        &mut self,
        current: &[EmbeddedMessage],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_listed =
            |message: &EmbeddedMessage| current.iter().any(|other| is_same(message, other));
        self.closed = self.closed.take().filter(is_listed);
        let next = current
            .iter()
            .find(|message| !self.closed.as_ref().is_some_and(|it| is_same(it, message)));
        match (&self.showing, next) {
            (Some(showing), Some(next)) if is_same(&showing.message, next) => return,
            (None, None) => return,
            _ => {}
        }
        if let Some(gone) = self.showing.take()
            && gone.is_displayed
            && !is_listed(&gone.message)
        {
            scene::report_closed(&gone.view, &gone.session, cx);
        }
        match next {
            Some(next) => self.show(next.clone(), window, cx),
            None => cx.emit(EmbeddedViewEvent::Emptied),
        }
        cx.notify();
    }

    fn show(&mut self, message: EmbeddedMessage, window: &mut Window, cx: &mut Context<Self>) {
        let layout = match scene::layout_of(&message.message.message) {
            Ok(layout) => Arc::new(layout),
            Err(reason) => {
                message.dismiss(DisplayOutcome::NotDisplayable(reason));
                self.closed = Some(message);
                return;
            }
        };
        let view = scene::open(layout, &message.message.details, window, cx);
        self.showing = Some(Showing {
            session: cx.airship().scenes().embedded_session(&message),
            _events: cx.subscribe(&view, Self::follow),
            message,
            view,
            is_displayed: false,
        });
    }

    fn follow(&mut self, view: Entity<SceneView>, event: &SceneViewEvent, cx: &mut Context<Self>) {
        let Some(showing) = self.showing.as_mut().filter(|it| it.view == view) else {
            return;
        };
        scene::pass_on(event, &showing.session);
        let outcome = match event {
            SceneViewEvent::Displayed => {
                showing.is_displayed = true;
                let details = showing.message.message.details.clone();
                cx.emit(EmbeddedViewEvent::Shown(details));
                return;
            }
            SceneViewEvent::NotDisplayable(reason) => {
                DisplayOutcome::NotDisplayable(reason.to_string())
            }
            SceneViewEvent::Dismissed { cancel: true } => DisplayOutcome::Cancelled,
            SceneViewEvent::Dismissed { cancel: false } => DisplayOutcome::Finished,
            _ => return,
        };
        if let Some(Showing { message, .. }) = self.showing.take() {
            message.dismiss(outcome);
            self.closed = Some(message);
            cx.emit(EmbeddedViewEvent::Emptied);
            cx.notify();
        }
    }
}

/// The same run of the same message. A later run is another one.
fn is_same(one: &EmbeddedMessage, other: &EmbeddedMessage) -> bool {
    Arc::ptr_eq(&one.message.message, &other.message.message)
}

impl Render for EmbeddedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match (&self.showing, &self.placeholder) {
            (Some(showing), _) => Some(showing.view.clone().into_any_element()),
            (None, Some(placeholder)) => Some(placeholder(window, cx)),
            (None, None) => None,
        };
        div().w_full().children(content)
    }
}
