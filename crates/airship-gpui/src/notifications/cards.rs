use std::{sync::Arc, time::Duration};

use airship::PushMessage;
use airship_ui::{FocusScope, Scheme, ToastAlign, ToastEdge, is_focus_before_scope};
use gpui::{
    App, Context, Entity, FocusHandle, IntoElement, KeyBinding, Pixels, Point, Render,
    ScrollHandle, SharedString, Subscription, Task, Window, WindowId, actions, anchored, deferred,
    div, point, prelude::*, px,
};

use super::card::{Card, Colors};
use crate::sdk::Sdk;

/// Above a modal, as a notification says something new while the user is busy with a message.
/// Below the open list of a select field.
const PRIORITY: usize = 1050;
const MARGIN: Pixels = px(16.);
const WIDTH: Pixels = px(360.);
/// As many as the notification center of Windows keeps for an app.
const MAX_CARDS: usize = 20;

const TIME_ON_SCREEN: Duration = Duration::from_secs(8);
const TICK: Duration = Duration::from_millis(500);

actions!(
    airship_gpui,
    [
        /// Moves the keyboard to the newest notification in the window, and from the
        /// notifications back to where it was.
        ///
        /// F6 does this wherever [`FocusScope`](crate::ui::FocusScope) moves focus with tab. Bind
        /// the action to use another key. The key goes on to the app while there are no
        /// notifications.
        FocusNotifications
    ]
);
actions!(airship_gpui, [NextInNotifications, PreviousInNotifications]);

const KEY: &str = "f6";
const CONTEXT: &str = "AirshipNotifications";
/// The contexts of `airship-ui`, and this one.
const ANYWHERE: &str = "AirshipFocusScope || AirshipModal || AirshipNotifications";

pub(super) fn bind_keys(cx: &mut App) -> Subscription {
    cx.bind_keys([
        KeyBinding::new(KEY, FocusNotifications, Some(ANYWHERE)),
        KeyBinding::new("escape", FocusNotifications, Some(CONTEXT)),
        KeyBinding::new("tab", NextInNotifications, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousInNotifications, Some(CONTEXT)),
    ]);
    // There is no key context while nothing has focus.
    cx.intercept_keystrokes(|event, window, cx| {
        let is_key = event.keystroke.key == KEY && !event.keystroke.modifiers.modified();
        if is_key && is_focus_before_scope(window, cx) {
            cx.stop_propagation();
            super::focus_cards(cx);
        }
    })
}

/// The notifications at the edge of the window.
pub(crate) struct Cards {
    /// The oldest comes first.
    cards: Vec<Card>,
    edge: ToastEdge,
    align: ToastAlign,
    /// Contains the cards.
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// Whether a card came that no frame has shown yet.
    has_new: bool,
    /// Runs while the user can see cards that leave by themselves.
    clock: Option<Task<()>>,
    place: Option<Place>,
}

/// The user in the window that the cards are in.
struct Place {
    window: WindowId,
    /// The card below the pointer. A new state when the cards come back to the page, as nobody
    /// says that the pointer left them meanwhile.
    hovered: Entity<Option<SharedString>>,
    /// The card that has the keyboard.
    focused: Option<SharedString>,
    /// What had the keyboard before.
    previous: Option<FocusHandle>,
    _focus_lost: Subscription,
}

impl Cards {
    pub fn new((edge, align): (ToastEdge, ToastAlign), cx: &mut Context<Self>) -> Self {
        Self {
            cards: Vec::new(),
            edge,
            align,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            has_new: false,
            clock: None,
            place: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn show(&mut self, tag: SharedString, push: Arc<PushMessage>, cx: &mut Context<Self>) {
        // The pointer stays on a card that is replaced.
        self.cards.retain(|card| card.tag != tag);
        if self.cards.len() == MAX_CARDS {
            let oldest = self.cards[0].tag.clone();
            self.dismiss(&oldest, cx);
        }
        self.cards.push(Card::new(tag, push, cx));
        self.has_new = true;
        cx.notify();
    }

    pub fn remove(&mut self, tag: &SharedString, cx: &mut Context<Self>) {
        self.cards.retain(|card| card.tag != *tag);
        self.hover(tag, false, cx);
        cx.notify();
    }

    pub fn dismiss(&mut self, tag: &SharedString, cx: &mut Context<Self>) {
        self.remove(tag, cx);
        super::dismissed(tag, cx);
    }

    pub fn respond(&mut self, tag: &SharedString, button: Option<&str>, cx: &mut Context<Self>) {
        self.remove(tag, cx);
        super::respond(tag, button, cx);
    }

    pub fn hover(&self, tag: &SharedString, is_hovered: bool, cx: &mut Context<Self>) {
        let Some(place) = &self.place else {
            return;
        };
        place.hovered.update(cx, |hovered, _| {
            if is_hovered {
                *hovered = Some(tag.clone());
            } else if hovered.as_ref() == Some(tag) {
                *hovered = None;
            }
        });
    }

    fn is_hovered(&self, cx: &App) -> bool {
        let place = self.place.as_ref();
        place.is_some_and(|place| place.hovered.read(cx).is_some())
    }

    fn has_timed_card(&self) -> bool {
        self.cards.iter().any(|card| !card.push.require_interaction)
    }

    fn run_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clock.is_some() || !window.is_window_active() || !self.has_timed_card() {
            return;
        }
        self.clock = Some(cx.spawn_in(window, async move |this, cx| {
            let mut is_running = true;
            while is_running {
                cx.background_executor().timer(TICK).await;
                let ticked = this.update_in(cx, |this, window, cx| this.tick(window, cx));
                is_running = ticked.unwrap_or(false);
            }
            // If the cards are in another window by now, it starts the clock again.
            this.update(cx, |this, cx| {
                this.clock = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Returns false once the user sees no card that leaves by itself.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !window.is_window_active() || !self.focus.is_rendered(window) {
            return false;
        }
        let has_keyboard = self.place.as_ref().is_some_and(|it| it.focused.is_some());
        if has_keyboard || self.is_hovered(cx) {
            for card in &mut self.cards {
                card.seen = Duration::ZERO;
            }
            return self.has_timed_card();
        }
        let mut done = Vec::new();
        for index in 0..self.cards.len() {
            let is_in_view = self.is_in_view(index);
            let card = &mut self.cards[index];
            if is_in_view && !card.push.require_interaction {
                card.seen += TICK;
                if card.seen >= TIME_ON_SCREEN {
                    done.push(card.tag.clone());
                }
            }
        }
        for tag in done {
            self.dismiss(&tag, cx);
        }
        self.has_timed_card()
    }

    /// Whether the user sees most of the card, or as much of it as the window has room for.
    fn is_in_view(&self, index: usize) -> bool {
        let bounds = self.scroll.bounds_for_item(self.slot(index));
        bounds.is_some_and(|bounds| {
            let view = self.scroll.bounds();
            let seen = (bounds + self.scroll.offset()).intersect(&view).size.height;
            seen * 2. > bounds.size.height.min(view.size.height)
        })
    }

    /// Where a card is, counted from the top. The newest is next to the edge of the window.
    fn slot(&self, index: usize) -> usize {
        match self.edge {
            ToastEdge::Top => self.cards.len() - 1 - index,
            ToastEdge::Bottom => index,
        }
    }

    /// Notes who has the keyboard, and scrolls to the card that got it or that is new.
    fn follow_user(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = window.window_handle().window_id();
        let hovered = window.use_keyed_state("hovered", cx, |_, _| None);
        let place = match self.place.take().filter(|place| place.window == id) {
            Some(place) => Place { hovered, ..place },
            None => Place {
                window: id,
                hovered,
                focused: None,
                previous: None,
                _focus_lost: cx.on_focus_lost(window, Self::keep_focus),
            },
        };
        let is_reading = place.hovered.read(cx).is_some();
        let place = self.place.insert(place);

        if self.focus.contains_focused(window, cx) {
            let focused = |card: &Card| card.focus.contains_focused(window, cx);
            // There is none if the card was just removed. Then `keep_focus` comes next.
            if let Some(index) = self.cards.iter().position(focused) {
                let tag = Some(self.cards[index].tag.clone());
                if place.focused != tag {
                    place.focused = tag;
                    self.scroll.scroll_to_item(self.slot(index));
                }
            }
        } else {
            place.focused = None;
            place.previous = window.focused(cx).or(place.previous.take());
            if self.has_new && !is_reading {
                match self.edge {
                    ToastEdge::Top => self.scroll.set_offset(Point::default()),
                    // The view ends with the card, unless there is no room for all of it.
                    ToastEdge::Bottom => {
                        self.scroll.scroll_to_top_of_item(self.cards.len() - 1);
                    }
                }
            }
        }
        self.has_new = false;
    }

    /// The control that had the keyboard is gone, perhaps with its card.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.place.as_mut().and_then(|place| place.focused.take());
        if focused.is_some() {
            // An open message wants the keyboard too when it hears of this.
            cx.defer_in(window, |this, window, cx| this.enter(window, cx));
        }
    }

    pub fn switch_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus.contains_focused(window, cx) {
            self.leave(window, cx);
        } else {
            self.enter(window, cx);
        }
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(newest) = self.cards.last() else {
            return self.leave(window, cx);
        };
        window.focus(&newest.focus, cx);
        window.focus_next(cx);
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.place.as_mut().and_then(|place| place.previous.take());
        match previous.filter(|previous| previous.is_rendered(window)) {
            Some(previous) => window.focus(&previous, cx),
            None => self.step_out(window, cx),
        }
    }

    /// To the page if it has something for the keyboard, else to nowhere.
    fn step_out(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mut first = None;
        loop {
            window.focus_next(cx);
            if !self.focus.contains_focused(window, cx) {
                return;
            }
            let reached = window.focused(cx);
            if reached == first {
                return window.blur(cx);
            }
            first = first.or(reached);
        }
    }

    fn step(
        &mut self,
        step: fn(&mut Window, &mut App),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = window.focused(cx);
        step(window, cx);
        if self.focus.contains_focused(window, cx) {
            return;
        }
        // The focus scope around the cards knows the way out, also when a message is open.
        if let Some(start) = start {
            window.focus(&start, cx);
        }
        cx.propagate();
    }

    /// Where a card comes from, seen from its place.
    fn away(&self) -> Point<Pixels> {
        let distance = px(48.);
        match (self.align, self.edge) {
            (ToastAlign::Start, _) => point(-distance, px(0.)),
            (ToastAlign::End, _) => point(distance, px(0.)),
            (ToastAlign::Center, ToastEdge::Top) => point(px(0.), -distance),
            (ToastAlign::Center, ToastEdge::Bottom) => point(px(0.), distance),
        }
    }
}

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.cards.is_empty() {
            return div().into_any_element();
        }
        self.follow_user(window, cx);
        self.run_clock(window, cx);

        let viewport = window.viewport_size();
        let scheme = cx.global::<Sdk>().hooks.scheme;
        let colors = Colors::new(scheme.unwrap_or(Scheme::from(window.appearance())));
        let away = self.away();
        let mut cards: Vec<_> = self
            .cards
            .iter()
            .map(|card| card.draw(&colors, away, cx).into_any_element())
            .collect();
        if self.edge == ToastEdge::Top {
            cards.reverse();
        }
        let list = div()
            .id("airship-notifications")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextInNotifications, window, cx| {
                this.step(Window::focus_next, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &PreviousInNotifications, window, cx| {
                    this.step(Window::focus_prev, window, cx)
                }),
            )
            .flex()
            .flex_col()
            .gap_2()
            .p(MARGIN)
            .w((WIDTH + MARGIN * 2.).min(viewport.width))
            .max_h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(cards);
        let layer = div()
            .exit_only_focus_scope()
            // The app below must not scroll along.
            .on_scroll(cx.listener(|this, _, _, cx| {
                if this.is_hovered(cx) {
                    cx.stop_propagation();
                }
            }))
            .flex()
            .flex_col()
            .w(viewport.width)
            .h(viewport.height)
            .map(|layer| match self.edge {
                ToastEdge::Top => layer.justify_start(),
                ToastEdge::Bottom => layer.justify_end(),
            })
            .map(|layer| match self.align {
                ToastAlign::Start => layer.items_start(),
                ToastAlign::Center => layer.items_center(),
                ToastAlign::End => layer.items_end(),
            })
            .child(list);
        deferred(anchored().position(Point::default()).child(layer))
            .with_priority(PRIORITY)
            .into_any_element()
    }
}
