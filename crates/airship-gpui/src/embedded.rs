use std::{collections::HashMap, panic::Location, rc::Rc};

use airship::{EmbeddedMessage, MessageDetails, SceneSession};
use airship_scene_view::{SceneView, SceneViewEvent};
use gpui::{
    AnyElement, App, Bounds, Context, Element, ElementId, Empty, Entity, EventEmitter, Global,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Render,
    RenderOnce, SharedString, Styled, Subscription, Window, div, prelude::FluentBuilder,
};

use crate::{
    presence::{Presence, Present, presence_marker},
    scene::{self, ShownMessage},
    sdk::AirshipExt,
    slot::{Slot, is_same, slot},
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
/// The view is as wide as its parent, and as high as the message with its margins. GPUI does not
/// tell it whether the parent has more room. On the web a lower message is in the middle of its
/// place, and a higher one starts at the top and is cut off at the end. For that, put a spacer on
/// both sides of the view:
///
/// ```
/// # use airship_gpui::EmbeddedView;
/// # use gpui::{Entity, IntoElement, ParentElement, Styled, div, px};
/// # fn place(view: Entity<EmbeddedView>) -> impl IntoElement {
/// div()
///     .h(px(240.))
///     .flex()
///     .flex_col()
///     .overflow_hidden()
///     .child(div().flex_1())
///     .child(view)
///     .child(div().flex_1())
/// # }
/// ```
///
/// A message whose height is a percentage takes it of the parent instead, and is in the middle
/// of it. Give the parent a height then, and nothing else that needs room. Without a height, a percentage
/// below 100 cuts the message off. With a height of 80 %, for example, it shows only 80 % of its
/// content, and nobody can click the rest. Without a message the view is as high as its
/// placeholder.
///
/// Every view shows a copy of its own, on a page of its own, and counts as displayed when it is
/// first drawn with the message. Only the first display of a message is an impression. While the
/// app does not draw the view, for example because it is in a hidden tab, it keeps its page and
/// a story in it stands still. Drawing it again is no new display.
///
/// Several views with the same id show the same message, also in several windows. When the user
/// closes it in one of them, it is closed in all, and all go on to the next message.
///
/// A view that is made while its message still waits, for example in place of one that the app
/// dropped, starts on the first page and is another display of the same message. The reports
/// count the pages of all its views together.
pub struct EmbeddedView {
    id: String,
    placeholder: Option<Placeholder>,
    slot: Option<Entity<Slot>>,
    message: Option<EmbeddedMessage>,
    /// The copy of the message, once the view was drawn with it.
    showing: Option<Showing>,
    /// The message that the app heard of last, while it is still there or its successor has yet
    /// to be drawn.
    announced: Option<EmbeddedMessage>,
    presence: Presence,
    /// Whether the view was ever drawn without a message.
    was_empty: bool,
    _follow: Option<Subscription>,
}

struct Showing {
    scene: Entity<SceneView>,
    session: SceneSession,
    is_displayed: bool,
    _events: Subscription,
}

/// What a view draws in a frame.
enum Content {
    Scene(Entity<SceneView>),
    /// Nothing yet. A message counts as displayed when it is first rendered, and the app may
    /// render the view hidden or only to measure it, so the view keeps the message back until
    /// it is on the page. It takes the room of a copy that shows, or else of the placeholder
    /// that was there before, which would say that there is no message if it were drawn.
    KeptBack(Option<Entity<SceneView>>),
    Placeholder,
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
    pub fn new(id: impl Into<String>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = id.into();
        let slot = slot(&id, cx);
        let follow = |slot| cx.observe(slot, |this: &mut Self, _, cx| this.sync(cx));
        let follow = slot.as_ref().map(follow);
        let mut this = Self {
            id,
            placeholder: None,
            slot,
            message: None,
            showing: None,
            announced: None,
            presence: Presence::default(),
            was_empty: false,
            _follow: follow,
        };
        this.sync(cx);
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
    /// A message that shows already stays as it is.
    pub fn render_now(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&MessageDetails> {
        if let Some(slot) = &self.slot {
            slot.update(cx, Slot::refresh);
        }
        self.sync(cx);
        self.message()
    }

    /// Takes over the message of the slot. The scene for a new one is made when it is drawn.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let offer = self.slot.as_ref().and_then(|slot| slot.read(cx).offer());
        let message = offer.map(|it| it.message.clone());
        let stays =
            matches!((&self.message, &message), (Some(old), Some(new)) if is_same(old, new));
        if !stays {
            self.showing = None;
        }
        self.message = message;
        self.announce(cx);
        cx.notify();
    }

    fn announce(&mut self, cx: &mut Context<Self>) {
        let Some(message) = &self.message else {
            if self.announced.take().is_some() {
                cx.emit(EmbeddedViewEvent::Emptied);
            }
            return;
        };
        let is_displayed = self.showing.as_ref().is_some_and(|it| it.is_displayed);
        let is_known = (self.announced.as_ref()).is_some_and(|it| is_same(it, message));
        if is_displayed && self.presence.is_on_page() && !is_known {
            cx.emit(EmbeddedViewEvent::Shown(message.message.details.clone()));
            self.announced = Some(message.clone());
        }
    }

    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Content {
        let window_id = window.window_handle().window_id();
        let Some(slot) = self.slot.clone().filter(|_| self.message.is_some()) else {
            return Content::Placeholder;
        };
        if self.showing.is_none() {
            if !self.presence.is_on_page() {
                return Content::KeptBack(slot.read(cx).drawn_in(window_id));
            }
            self.showing = self.open(&slot, window, cx);
        }
        let Some(Showing { scene, .. }) = &self.showing else {
            return Content::Placeholder;
        };
        slot.update(cx, |slot, _| slot.draws(scene, window_id));
        Content::Scene(scene.clone())
    }

    fn draw_placeholder(&self, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.placeholder.as_ref().map(|draw| draw(window, cx))
    }

    fn open(
        &self,
        slot: &Entity<Slot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Showing> {
        let offer = slot.read(cx).offer()?.clone();
        let session = cx.airship().scenes().embedded_session(&offer.message);
        let shown = ShownMessage {
            details: offer.message.message.details.clone(),
            session: session.clone(),
        };
        let scene = scene::open(offer.layout, shown, window, cx);
        scene.update(cx, |scene, cx| scene.set_on_page(true, window, cx));
        Some(Showing {
            session,
            is_displayed: false,
            _events: cx.subscribe(&scene, Self::follow),
            scene,
        })
    }

    fn follow(&mut self, scene: Entity<SceneView>, event: &SceneViewEvent, cx: &mut Context<Self>) {
        let Some(showing) = self.showing.as_mut().filter(|it| it.scene == scene) else {
            return;
        };
        scene::pass_on(event, &showing.session);
        if matches!(event, SceneViewEvent::Displayed) {
            showing.is_displayed = true;
            self.announce(cx);
        } else if let Some(outcome) = scene::outcome(event)
            && let Some((slot, message)) = self.slot.as_ref().zip(self.message.clone())
        {
            slot.update(cx, |slot, cx| slot.close(message, outcome, cx));
        }
    }
}

impl Present for EmbeddedView {
    fn presence(&mut self) -> &mut Presence {
        &mut self.presence
    }

    fn presence_changed(&mut self, is_on_page: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Showing { scene, .. }) = &self.showing {
            scene.update(cx, |scene, cx| scene.set_on_page(is_on_page, window, cx));
        }
        self.announce(cx);
        cx.notify();
    }

    fn window_closed(&mut self, cx: &mut Context<Self>) {
        if let Some(Showing { scene, .. }) = &self.showing {
            scene.update(cx, |scene, _| scene.window_closed());
        }
    }
}

impl Render for EmbeddedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.content(window, cx);
        let takes_height = match &content {
            Content::Scene(scene) | Content::KeptBack(Some(scene)) => {
                scene.read(cx).takes_height_from_host()
            }
            Content::KeptBack(None) | Content::Placeholder => false,
        };
        let content = match content {
            Content::Scene(scene) => Some(scene.into_any_element()),
            Content::KeptBack(scene) => scene
                .map(IntoElement::into_any_element)
                .or_else(|| {
                    (self.was_empty)
                        .then(|| self.draw_placeholder(window, cx))
                        .flatten()
                })
                .map(|content| Room(content).into_any_element()),
            Content::Placeholder => {
                self.was_empty = true;
                self.draw_placeholder(window, cx)
            }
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

/// Takes the room of an element, but does not draw it.
struct Room(AnyElement);

impl Element for Room {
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
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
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
/// message in a place that was emptied, or not drawn for a while, is on its first page when it is
/// back, and that is another display of it. Keep an `EmbeddedView` yourself where that matters, or to
/// hear of its messages.
///
/// Several places can have the same name. Each shows a copy of the message, as several views for
/// one id do.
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
            let places = cx.weak_entity();
            cx.defer(move |cx| {
                places.update(cx, |places, _| places.0 = 0).ok();
            });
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
