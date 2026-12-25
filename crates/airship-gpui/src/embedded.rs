use std::{collections::HashMap, rc::Rc};

use airship::{EmbeddedMessage, MessageDetails};
use gpui::{
    AnyElement, App, Context, ElementId, Empty, Entity, EventEmitter, Global, IntoElement,
    ParentElement, Render, RenderOnce, SharedString, Styled, Subscription, Window, div,
    prelude::FluentBuilder,
};

use crate::{
    presence::{Presence, Present, presence_marker},
    sdk::AirshipExt,
    slot::{Content, DrawnOnce, Slot, after_frame, is_same, slot},
};

type Placeholder = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

fn placeholder<E: IntoElement>(draw: impl Fn(&mut Window, &mut App) -> E + 'static) -> Placeholder {
    Rc::new(move |window, cx| draw(window, cx).into_any_element())
}

/// The place in the app for the messages with one embedded id.
///
/// Shows the most important message, and after it is closed the next one. A message that
/// shows stays until it is closed, also when a more important one comes.
///
/// The view is as wide as its parent, and as high as the message. A message whose height is a
/// percentage takes it of the parent, so give the parent a height. Without one, a percentage
/// below 100 can cut the message off. If the parent is in a flex column, for example, a message
/// with a height of 80 % shows only the upper 80 % of its content, and nobody can click the
/// rest. Without a message the view is as high as its placeholder.
///
/// A message counts as displayed when the view is first drawn with it. While the app does not
/// draw the view, for example because it is in a hidden tab, a story in it stands still.
///
/// Of several views with the same id in a window, the one that was drawn first shows the
/// message, and the others show their placeholder. When it leaves the page, the message moves
/// on to the next, as it is, and does not count as displayed again. While the app draws none of
/// them, the message waits for all of them.
///
/// Two windows each show the message, and each of them counts as a display. A view belongs to
/// the window it was made in, also after it moved to another one.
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
                slot.update(cx, |slot, cx| slot.left_page(view, window, cx));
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
        self.placeholder = Some(placeholder(draw));
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The message in this view, also if the app does not draw the view yet. `None` while
    /// another view with the same id shows the message.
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
    /// A message that shows already stays as it is.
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
        let view = cx.entity_id();
        let content = match &self.slot {
            Some(slot) => slot.read(cx).content_of(view),
            None => Content::Placeholder,
        };
        let takes_height =
            matches!(&content, Content::Scene(it) if it.read(cx).takes_height_from_host());
        let content = match content {
            Content::Scene(scene) => {
                (self.slot.clone()).map(|slot| DrawnOnce::new(slot, view, scene).into_any_element())
            }
            Content::KeptBack => None,
            Content::Placeholder => self.placeholder.as_ref().map(|draw| draw(window, cx)),
        };
        div()
            .w_full()
            // A share of the parent's height reaches the message only through a view that is
            // as high as the parent.
            .when(takes_height, |view| view.h_full())
            .children(content)
            .child(presence_marker(cx))
    }
}

/// Which embedded id the places of the app show, by the name of the place.
///
/// It is what `embeddedViews.selectors` is in the web SDK, where a CSS selector finds the
/// elements. GPUI has no document to search, so the app draws an [`EmbeddedPlace`] instead,
/// and a selector here is the name of such places.
///
/// Set the names with [`Options::embedded_selectors`](crate::Options::embedded_selectors), or
/// here at any time, also before [`init`](crate::init). Every window is drawn again after a
/// change.
#[derive(Default)]
pub struct EmbeddedSelectors(Names);

/// The embedded id for each name of a place.
type Names = HashMap<SharedString, SharedString>;

impl Global for EmbeddedSelectors {}

impl EmbeddedSelectors {
    /// Shows the messages for this embedded id in the places with this name, also in those
    /// that the app draws later. A name that had another id shows the new one instead, and
    /// one that had this id stays as it is.
    pub fn set(
        selector: impl Into<SharedString>,
        embedded_id: impl Into<SharedString>,
        cx: &mut App,
    ) {
        let (selector, embedded_id) = (selector.into(), embedded_id.into());
        Self::change(cx, |names| {
            names.insert(selector, embedded_id);
        });
    }

    /// Replaces all names and their ids with these.
    pub fn set_all<S: Into<SharedString>, I: Into<SharedString>>(
        selectors: impl IntoIterator<Item = (S, I)>,
        cx: &mut App,
    ) {
        let selectors = selectors.into_iter();
        let selectors = selectors.map(|(selector, id)| (selector.into(), id.into()));
        let selectors: Names = selectors.collect();
        Self::change(cx, |names| *names = selectors);
    }

    /// Empties the places with this name. Their messages keep waiting for their embedded id.
    pub fn remove(selector: &str, cx: &mut App) {
        Self::change(cx, |names| {
            names.remove(selector);
        });
    }

    /// Empties the places with any name.
    pub fn remove_all(cx: &mut App) {
        Self::change(cx, Names::clear);
    }

    /// The places are elements, and only a new frame draws them with other ids.
    fn change(cx: &mut App, change: impl FnOnce(&mut Names)) {
        change(&mut cx.default_global::<Self>().0);
        cx.refresh_windows();
    }

    fn embedded_id(selector: &str, cx: &App) -> Option<SharedString> {
        cx.try_global::<Self>()?.0.get(selector).cloned()
    }
}

/// A place for the messages of the embedded id that its name is set to in
/// [`EmbeddedSelectors`]. It is what an element that matches a selector is in the web SDK.
///
/// The place keeps an [`EmbeddedView`] for the id and is sized like one. The view lasts for as
/// long as the app draws the place in one frame after the other, and the name keeps its id. A
/// message in a place that was emptied, or not drawn for a while, starts anew when it is back
/// and counts as displayed again. Keep an `EmbeddedView` yourself where that matters, or to
/// hear of its messages.
///
/// Several places can have the same name. One of them shows the message, and the others show
/// their placeholder, as several views for one id do.
///
/// ```no_run
/// use airship_gpui::{EmbeddedPlace, EmbeddedSelectors, Options};
/// use gpui::{App, Context, Window, div, prelude::*, px};
///
/// struct Sidebar;
///
/// impl Render for Sidebar {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         let offers = EmbeddedPlace::new("sidebar-offers")
///             .placeholder(|_, _| div().child("No offers today"));
///         div().w(px(320.)).h(px(240.)).child(offers)
///     }
/// }
///
/// fn with_places(options: Options) -> Options {
///     options.embedded_selectors([("sidebar-offers", "home_offers")])
/// }
///
/// fn show_winter_offers(cx: &mut App) {
///     EmbeddedSelectors::set("sidebar-offers", "winter_offers", cx);
/// }
/// ```
#[derive(IntoElement)]
pub struct EmbeddedPlace {
    selector: SharedString,
    placeholder: Option<Placeholder>,
}

impl EmbeddedPlace {
    /// A place with this name, which [`EmbeddedSelectors`] knows it by.
    pub fn new(selector: impl Into<SharedString>) -> Self {
        Self {
            selector: selector.into(),
            placeholder: None,
        }
    }

    /// What to show while the place has no message. Nothing by default.
    #[must_use]
    pub fn placeholder<E: IntoElement>(
        mut self,
        draw: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.placeholder = Some(placeholder(draw));
        self
    }
}

/// Numbers the places with one name that a view draws in a frame, so that each gets an
/// [`EmbeddedView`] of its own. In two copies of one view the elements have the same ids, and
/// a click on the second copy does nothing.
#[derive(Default)]
struct Places(usize);

impl Places {
    fn next_number(&mut self, cx: &mut Context<Self>) -> usize {
        if self.0 == 0 {
            after_frame(cx, |places| places.0 = 0);
        }
        self.0 += 1;
        self.0
    }
}

impl RenderOnce for EmbeddedPlace {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // A view that is made before Airship runs never gets a message, so the place waits.
        let runs = cx.try_airship().is_some();
        let embedded_id = EmbeddedSelectors::embedded_id(&self.selector, cx).filter(|_| runs);
        let Some(embedded_id) = embedded_id else {
            return match &self.placeholder {
                Some(draw) => draw(window, cx),
                None => Empty.into_any_element(),
            };
        };
        let places = window.use_keyed_state(self.selector.clone(), cx, |_, _| Places::default());
        let number = places.update(cx, Places::next_number);
        // The id is a part of the key, so that a name with another id gets another view, and
        // GPUI drops the view for the old id.
        let key = (
            ElementId::from((self.selector, number)),
            embedded_id.clone(),
        );
        let view = window.use_keyed_state(key, cx, |window, cx| {
            EmbeddedView::new(embedded_id, window, cx)
        });
        view.update(cx, |view, _| view.placeholder = self.placeholder);
        view.into_any_element()
    }
}
