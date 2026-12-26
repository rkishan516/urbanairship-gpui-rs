//! What the mouse does on a pager. A finger arrives as a mouse too.

use std::mem;
use std::time::Instant;

use airship_layout::model::{
    AccessibilityActionKind, Direction, GestureKind, MediaType, NodeId, Outcome, Pager,
    PagerPlayback, View, ViewKind,
};
use airship_layout::scene::{SceneEvent, SceneState};
use airship_ui::{BarPress, Button, DrawnText};
use gpui::{
    App, Bounds, Context, DispatchPhase, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Styled, Window, canvas, px,
};

use super::page_drag::{HOLD, PageDrag, Pointer, RESISTANCE, Sides, Track};
use super::{PressOn, SceneView};
use crate::draw::is_control;

/// What the pointer is on, as the pager behind it sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Under {
    /// The page itself. A press can drag it, hold it, swipe it and tap it.
    Page,
    /// A control on the page. A tap is for the control alone.
    Control,
    /// This number of a score, a control for itself.
    Number(i64),
    /// A field on the page. A drag to the side is for the field as well.
    Field,
    /// Something over the pager, or a page of the web. It keeps the whole press.
    Elsewhere,
}

impl Under {
    pub(crate) fn of(view: &View) -> Self {
        match &view.kind {
            ViewKind::TextInput(_) | ViewKind::Dropdown(_) => Self::Field,
            ViewKind::WebView(_) => Self::Elsewhere,
            // The players of these sites are pages of the web.
            ViewKind::Media(it)
                if matches!(it.media_type, MediaType::Youtube | MediaType::Vimeo) =>
            {
                Self::Elsewhere
            }
            _ if is_control(view) => Self::Control,
            _ => Self::Page,
        }
    }
}

/// Makes `element` tell the scene that the left button went down or came up on
/// it. The view in front is the first one to say so.
pub(crate) fn note_front<E: InteractiveElement>(
    element: E,
    node: NodeId,
    under: Under,
    cx: &mut Context<SceneView>,
) -> E {
    note_front_if(element, node, under, |_| true, cx)
}

/// The same for a button, which leaves its cut off corners to what is around it.
pub(crate) fn note_front_button(
    button: Button,
    node: NodeId,
    under: Under,
    cx: &mut Context<SceneView>,
) -> Button {
    let reach = button.reach();
    note_front_if(button, node, under, move |at| reach.contains(at), cx)
}

fn note_front_if<E: InteractiveElement>(
    element: E,
    node: NodeId,
    under: Under,
    is_on_it: impl Fn(Point<Pixels>) -> bool + Clone + 'static,
    cx: &mut Context<SceneView>,
) -> E {
    let note = move |this: &mut SceneView, position: Point<Pixels>| {
        if is_on_it(position) {
            this.front.get_or_insert((node, under));
        }
    };
    let released = note.clone();
    element
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, _| note(this, event.position)),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseUpEvent, _, _| released(this, event.position)),
        )
}

/// Makes a release on a link in `words` no tap of the page. It has to come after [`note_front`],
/// because GPUI asks the last listener first.
pub(crate) fn note_link<E: InteractiveElement>(
    element: E,
    node: NodeId,
    words: DrawnText,
    cx: &mut Context<SceneView>,
) -> E {
    element.on_mouse_up(
        MouseButton::Left,
        cx.listener(move |this, event: &MouseUpEvent, _, _| {
            if words.is_on_link(event.position) {
                this.front.get_or_insert((node, Under::Control));
            }
        }),
    )
}

/// A press on the pages of a pager. A press on a page that holds another pager
/// is one for each of the two, and each judges it for itself.
pub(super) struct PagerPress {
    pager: NodeId,
    /// Where the pager was when the press began.
    area: Bounds<Pixels>,
    drag: PageDrag,
    hold: Hold,
}

/// Whether a press holds the page.
enum Hold {
    /// It does not, or not any more.
    No,
    /// It will if it goes on. The pager has a gesture for that.
    Waits,
    /// The scene knows of it.
    Runs { has_paused: bool },
}

impl PagerPress {
    fn waits_for_hold(&self) -> bool {
        matches!(self.hold, Hold::Waits)
    }

    /// A tap on the page, if the press was one and came up on nothing but the page.
    fn tap(&self, under: Under, position: Point<Pixels>, now: Instant) -> Option<SceneEvent> {
        if under != Under::Page || !self.drag.is_tap(pointer(position, self.area, now)) {
            return None;
        }
        let at = position - self.area.origin;
        Some(SceneEvent::PagerTapped {
            pager: self.pager,
            x: f64::from(at.x / self.area.size.width),
            y: f64::from(at.y / self.area.size.height),
        })
    }
}

/// What the end of `hold` is to the scene.
fn released(pager: NodeId, hold: &Hold) -> Option<SceneEvent> {
    matches!(hold, Hold::Runs { .. }).then_some(SceneEvent::PagerHeld {
        pager,
        is_pressed: false,
    })
}

/// GPUI's events do not say when they happened, so `time` is when they arrive.
fn pointer(position: Point<Pixels>, area: Bounds<Pixels>, time: Instant) -> Pointer {
    let at = position - area.origin;
    Pointer {
        x: at.x.into(),
        y: at.y.into(),
        time,
    }
}

impl SceneView {
    /// What the pointer is on, for a pager that it is on as well.
    fn under_pointer(&self, pager: NodeId) -> Under {
        let Some((node, mut under)) = self.front else {
            return Under::Page;
        };
        for view in self.state.with_parents(node) {
            if view.id == pager {
                return under;
            }
            if under == Under::Page {
                under = Under::of(view);
            }
        }
        Under::Elsewhere
    }

    /// The sides to which a drag from here takes the pages of `pager`. What is
    /// between the pointer and the pager keeps those to which it can go itself.
    fn free_sides(&self, pager: NodeId) -> Sides {
        if !self.state.can_swipe(pager) {
            return Sides::NONE;
        }
        let front = self.front.map_or(pager, |(node, _)| node);
        let between = self.state.with_parents(front);
        between
            .take_while(|view| view.id != pager)
            .fold(Sides::BOTH, |free, view| {
                free.without(self.kept_sides(view))
            })
    }

    fn kept_sides(&self, view: &View) -> Sides {
        match &view.kind {
            ViewKind::TextInput(_) | ViewKind::Dropdown(_) => Sides::BOTH,
            ViewKind::Pager(_) if self.state.can_swipe(view.id) => Sides::BOTH,
            // To a browser it is a scroll area that stands at its start on every page.
            ViewKind::Pager(_) => {
                let has_pages = (self.state.pager(view.id)).is_some_and(|it| it.path.len() > 1);
                let is_rtl = self.state.environment().is_rtl();
                Sides {
                    left: has_pages && !is_rtl,
                    right: has_pages && is_rtl,
                }
            }
            ViewKind::ScrollLayout(it) if it.direction == Direction::Horizontal => {
                let Some(scroll) = self.scrolls.get(&view.id) else {
                    return Sides::NONE;
                };
                let gone = -scroll.handle().offset().x;
                Sides {
                    left: gone < scroll.handle().max_offset().x,
                    right: gone > px(0.),
                }
            }
            _ => Sides::NONE,
        }
    }

    pub(crate) fn press_pager(
        &mut self,
        node: NodeId,
        start: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let under = self.under_pointer(node);
        if under == Under::Elsewhere {
            return;
        }
        self.note_press(PressOn::Pager);
        let now = cx.background_executor().now();
        let area = self.pagers.entry(node).or_default().area.get();
        let (width, height) = (area.size.width.into(), area.size.height.into());
        let hold = if self.can_be_held(node) {
            if !self.pager_presses.iter().any(PagerPress::waits_for_hold) {
                self.hold_due = Some(Self::after(HOLD, cx, |this, cx| {
                    Self::in_window(this, cx, Self::start_holds).ok();
                }));
            }
            Hold::Waits
        } else {
            Hold::No
        };
        let sides = self.free_sides(node);
        self.pager_presses.push(PagerPress {
            pager: node,
            area,
            drag: PageDrag::new(pointer(start, area, now), width, height, sides),
            hold,
        });
    }

    /// A press on the bar of a scroll layout or a text area is also one on the pages that `node`
    /// is on. The bar keeps the moves in between, so it drags no page.
    pub(crate) fn press_bar(
        &mut self,
        node: NodeId,
        press: BarPress,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.front = Some((node, Under::Page));
        let pagers: Vec<_> = self.pagers_around(node).collect();
        match press {
            BarPress::Down(position) => {
                for pager in pagers {
                    self.press_pager(pager, position, cx);
                }
            }
            BarPress::Up(position) => {
                self.release_pagers(position, window, cx);
                for pager in pagers {
                    self.tap_pager(pager, position, window, cx);
                }
            }
        }
    }

    /// Whether `node` is on a page that waits for presses. A browser lets nothing be dragged
    /// away from there.
    pub(crate) fn is_on_pages(&self, node: NodeId) -> bool {
        self.pagers_around(node).next().is_some()
    }

    /// The pagers around `node` that wait for presses, the inner ones first.
    fn pagers_around(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let parents = self.state.with_parents(node);
        parents.filter_map(|view| match &view.kind {
            ViewKind::Pager(pager) => self.takes_presses(view.id, pager).then_some(view.id),
            _ => None,
        })
    }

    pub(crate) fn takes_presses(&self, node: NodeId, pager: &Pager) -> bool {
        self.state.can_swipe(node) || !pager.gestures.is_empty()
    }

    fn start_holds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut held = Vec::new();
        for press in &mut self.pager_presses {
            if press.waits_for_hold() {
                press.hold = Hold::Runs { has_paused: false };
                held.push(press.pager);
            }
        }
        let is_paused = |this: &Self| {
            held.iter()
                .map(|it| this.is_paused(*it))
                .collect::<Vec<_>>()
        };
        let before = is_paused(self);
        let events = held.iter().map(|&pager| SceneEvent::PagerHeld {
            pager,
            is_pressed: true,
        });
        self.apply_together(events.collect(), window, cx);
        let after = is_paused(self);
        for (pager, (was_paused, is_paused)) in held.into_iter().zip(before.into_iter().zip(after))
        {
            // The press is over if a hold has closed the scene.
            if let Some(press) = self.press_on(pager) {
                press.hold = Hold::Runs {
                    has_paused: is_paused && !was_paused,
                };
            }
        }
    }

    fn is_paused(&self, node: NodeId) -> bool {
        self.state.pager(node).is_some_and(|it| it.is_paused)
    }

    fn press_on(&mut self, node: NodeId) -> Option<&mut PagerPress> {
        self.pager_presses.iter_mut().find(|it| it.pager == node)
    }

    pub(crate) fn drag_on(&mut self, node: NodeId) -> Option<&mut PageDrag> {
        self.press_on(node).map(|it| &mut it.drag)
    }

    /// Follows the pointer all over the window while a pager is pressed. It
    /// belongs after the content: a control has to see the release, or it still
    /// waits for it after a drag.
    pub(crate) fn follow_presses(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scene = cx.weak_entity();
        // Listens all the time, because a press and its end can come in one frame.
        let listen = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
            let (pressed, moved) = (scene.clone(), scene.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let press = |this: &mut Self, cx: &mut Context<Self>| {
                        this.front = None;
                        this.end_presses(window, cx);
                    };
                    pressed.update(cx, press).ok();
                }
            });
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    let go_on = |this: &mut Self, cx: &mut Context<Self>| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_pagers(event.position, cx);
                        } else {
                            this.end_presses(window, cx);
                        }
                    };
                    moved.update(cx, go_on).ok();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let release = |this: &mut Self, cx: &mut Context<Self>| {
                        this.pressed = this.front.take();
                        this.is_click_kept = false;
                        this.release_pagers(event.position, window, cx);
                    };
                    scene.update(cx, release).ok();
                }
            });
        };
        canvas(|_, _, _| (), listen).absolute().inset_0()
    }

    /// The pointer moved with the button down, on the pagers or elsewhere.
    fn drag_pagers(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let mut presses = mem::take(&mut self.pager_presses);
        for press in &mut presses {
            let node = press.pager;
            let rest = self.pagers.entry(node).or_default().track.offset(now);
            let at = pointer(position, press.area, now);
            let Some(mut offset) = press.drag.follow(at, rest) else {
                continue;
            };
            if press.waits_for_hold() {
                press.hold = Hold::No;
            }
            if !self.has_page_beside(node, offset) {
                offset *= RESISTANCE;
            }
            self.pagers.entry(node).or_default().track = Track::Follows(offset);
            cx.notify();
        }
        self.pager_presses = presses;
    }

    /// The button came up, on the pagers or elsewhere.
    fn release_pagers(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.banner.has_taken_press() {
            // To the pages and their links the button never comes up.
            cx.stop_propagation();
            self.let_go_of_banner(false, window, cx);
            return;
        }
        if self.pager_presses.is_empty() {
            return;
        }
        let now = cx.background_executor().now();
        let mut presses = mem::take(&mut self.pager_presses);
        let ends: Vec<_> = presses
            .iter_mut()
            .map(|press| {
                let up = pointer(position, press.area, now);
                let hold = mem::replace(&mut press.hold, Hold::No);
                (press.pager, press.drag.turn(up), hold, press.drag.swipe(up))
            })
            .collect();
        // All of them can be true of one press. The Web SDK has this order.
        let mut events = Vec::new();
        for (pager, turn, hold, swipe) in ends {
            let swiped = |swipe| SceneEvent::PagerSwiped { pager, swipe };
            events.extend(turn.map(swiped));
            events.extend(released(pager, &hold));
            events.extend(swipe.map(swiped));
        }
        let dragged = presses.iter().position(|it| it.drag.is_dragging());
        let is_drag = dragged.is_some();
        if let Some(dragged) = dragged {
            // Nothing on the page takes the end of a drag for a click, but the
            // pagers around it can still take it for a tap, and a banner can leave.
            cx.stop_propagation();
            let around = presses.drain(dragged + 1..);
            events.extend(around.filter_map(|it| it.tap(Under::Page, position, now)));
        } else {
            self.pager_presses = presses;
        }
        self.apply_together(events, window, cx);
        if is_drag {
            self.let_go_of_banner(false, window, cx);
        }
        cx.notify();
    }

    /// The button came up on the pager, and with it on all around it. No link took that for itself.
    pub(crate) fn tap_pager(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut presses = self.pager_presses.iter();
        if let Some(index) = presses.position(|it| it.pager == node) {
            let now = cx.background_executor().now();
            let presses = self.pager_presses.split_off(index);
            let taps = presses
                .iter()
                .filter_map(|it| it.tap(self.under_pointer(it.pager), position, now));
            self.apply_together(taps.collect(), window, cx);
        }
    }

    /// Ends the presses, because their release does not come here.
    pub(super) fn end_presses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_presses_on(|_, _| true, window, cx);
    }

    /// Ends the presses on pagers that do not show any more.
    pub(super) fn end_lost_presses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_presses_on(|state, pager| !state.is_shown(pager), window, cx);
    }

    fn end_presses_on(
        &mut self,
        ends: impl Fn(&SceneState, NodeId) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut ended = mem::take(&mut self.pager_presses);
        self.pager_presses = ended
            .extract_if(.., |it| !ends(&self.state, it.pager))
            .collect();
        if !ended.is_empty() {
            let events = ended.iter().filter_map(|it| released(it.pager, &it.hold));
            self.apply_together(events.collect(), window, cx);
            cx.notify();
        }
    }

    pub(crate) fn is_dragging_pages(&self) -> bool {
        self.pager_presses.iter().any(|it| it.drag.is_dragging())
    }

    /// Ends the presses, because the banner around the pagers follows the pointer from now on.
    /// They were no gestures then, and no release of a hold runs. The Web SDK leaves a story that
    /// the hold has paused still for ever. Here it goes on if the release would let it.
    pub(crate) fn give_up_presses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for press in mem::take(&mut self.pager_presses) {
            let pager = press.pager;
            let has_paused = matches!(press.hold, Hold::Runs { has_paused: true });
            if has_paused && self.resumes_on_release(pager) {
                self.apply(SceneEvent::PagerResumed(pager), window, cx);
            }
        }
    }

    fn resumes_on_release(&self, node: NodeId) -> bool {
        let gestures = self.pager_model(node).map_or(&[][..], |it| &it.gestures);
        gestures.iter().any(|it| match &it.kind {
            GestureKind::Hold { release, .. } => {
                let mut outcomes = release.iter();
                outcomes.any(|it| {
                    matches!(it, Outcome::PagerPlayback { command }
                        if *command != PagerPlayback::Pause)
                })
            }
            _ => false,
        })
    }

    /// Forgets the presses. Returns what the scene has yet to hear of them.
    pub(super) fn drop_presses(&mut self) -> impl Iterator<Item = SceneEvent> + use<> {
        let presses = mem::take(&mut self.pager_presses).into_iter();
        presses.filter_map(|it| released(it.pager, &it.hold))
    }

    /// Whether there is a page on the side that the pages leave free when they
    /// are this far from their place.
    fn has_page_beside(&self, node: NodeId, offset: f32) -> bool {
        let goes_on = (offset < 0.) != self.state.environment().is_rtl();
        self.state.pager(node).is_some_and(|it| {
            if goes_on {
                it.can_go_next
            } else {
                it.can_go_previous
            }
        })
    }

    /// Runs the accessibility action of this kind on the page that shows.
    pub(crate) fn run_page_action(
        &mut self,
        node: NodeId,
        kind: AccessibilityActionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let page = self.state.pager(node).map_or(0, |it| it.page);
        let index = self.pager_model(node).and_then(|pager| {
            let page = pager.items.get(page)?;
            page.accessibility_actions
                .iter()
                .position(|action| action.kind == kind)
        });
        let Some(index) = index else {
            return false;
        };
        let event = SceneEvent::PageAccessibilityAction { pager: node, index };
        self.apply(event, window, cx);
        true
    }

    /// The pager that shows, and is the first in the layout.
    pub(crate) fn first_pager(&self) -> Option<NodeId> {
        let mut found = None;
        self.state.layout().view.walk(&mut |view: &View| {
            let is_pager = matches!(view.kind, ViewKind::Pager(_));
            if found.is_none() && is_pager && self.state.is_shown(view.id) {
                found = Some(view.id);
            }
        });
        found
    }

    fn pager_model(&self, node: NodeId) -> Option<&Pager> {
        match &self.state.view(node)?.kind {
            ViewKind::Pager(pager) => Some(pager),
            _ => None,
        }
    }

    fn can_be_held(&self, node: NodeId) -> bool {
        self.pager_model(node).is_some_and(|pager| {
            let mut gestures = pager.gestures.iter();
            gestures.any(|it| matches!(it.kind, GestureKind::Hold { .. }))
        })
    }
}
