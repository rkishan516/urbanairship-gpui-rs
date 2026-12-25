//! What the mouse does on a pager. A finger arrives as a mouse too.

use std::mem;
use std::time::Instant;

use airship_layout::model::{
    AccessibilityActionKind, Direction, GestureKind, MediaType, NodeId, Outcome, Pager, View,
    ViewKind,
};
use airship_layout::report::Report;
use airship_layout::scene::{SceneEffect, SceneEvent, SceneState, Swipe};
use airship_ui::{BarPress, DrawnText};
use gpui::{
    App, Bounds, Context, DispatchPhase, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Styled, Task, Window, canvas, px,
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
    let note = move |this: &mut SceneView| {
        this.front.get_or_insert((node, under));
    };
    element
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, _, _| note(this)),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseUpEvent, _, _| note(this)),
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
    Waits { _until: Task<()> },
    /// The scene knows of it.
    Runs,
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
        let mut hold = Hold::No;
        if self.can_be_held(node) {
            let _until = Self::after(HOLD, cx, move |this, cx| {
                Self::in_window(this, cx, |this, window, cx| {
                    this.start_hold(node, window, cx)
                })
                .ok();
            });
            hold = Hold::Waits { _until };
        }
        let sides = self.free_sides(node);
        self.pager_presses.push(PagerPress {
            pager: node,
            area,
            drag: PageDrag::new(pointer(start, area, now), width, height, sides),
            hold,
        });
    }

    /// A press on the bar of a scroll layout is also one on the pages that the layout is on. The
    /// bar keeps the moves in between, so it drags no page.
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

    fn start_hold(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(press) = self.press_on(node) {
            press.hold = Hold::Runs;
            self.hold_pager(node, true, window, cx);
        }
    }

    fn hold_pager(
        &mut self,
        node: NodeId,
        is_pressed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = SceneEvent::PagerHeld {
            pager: node,
            is_pressed,
        };
        self.apply(event, window, cx);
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
                        this.front = None;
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
            if matches!(press.hold, Hold::Waits { .. }) {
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
        let mut taps = Vec::new();
        let dragged = presses.iter().position(|it| it.drag.is_dragging());
        let is_drag = dragged.is_some();
        if let Some(dragged) = dragged {
            // Nothing on the page takes the end of a drag for a click, but the
            // pagers around it can still take it for a tap, and a banner can leave.
            cx.stop_propagation();
            taps = presses.split_off(dragged + 1);
        } else {
            self.pager_presses = presses;
        }
        // All of them can be true of one press. The Web SDK has this order.
        for (pager, turn, hold, swipe) in ends {
            if let Some(swipe) = turn {
                self.swipe_pager(pager, swipe, window, cx);
            }
            if matches!(hold, Hold::Runs) {
                self.hold_pager(pager, false, window, cx);
            }
            if let Some(swipe) = swipe {
                self.swipe_pager(pager, swipe, window, cx);
            }
        }
        for press in taps {
            self.tap(&press, Under::Page, position, window, cx);
        }
        if is_drag {
            self.let_go_of_banner(false, window, cx);
        }
        cx.notify();
    }

    fn swipe_pager(
        &mut self,
        node: NodeId,
        swipe: Swipe,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply(SceneEvent::PagerSwiped { pager: node, swipe }, window, cx);
    }

    /// The button came up on the pager, and no link took that for itself.
    pub(crate) fn tap_pager(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut presses = self.pager_presses.iter();
        if let Some(index) = presses.position(|it| it.pager == node) {
            let press = self.pager_presses.remove(index);
            self.tap(&press, self.under_pointer(node), position, window, cx);
        }
    }

    /// Taps the page if the press was a tap, and came up on nothing but the page.
    fn tap(
        &mut self,
        press: &PagerPress,
        under: Under,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let up = pointer(position, press.area, cx.background_executor().now());
        if under != Under::Page || !press.drag.is_tap(up) {
            return;
        }
        let at = position - press.area.origin;
        let event = SceneEvent::PagerTapped {
            pager: press.pager,
            x: f64::from(at.x / press.area.size.width),
            y: f64::from(at.y / press.area.size.height),
        };
        self.apply(event, window, cx);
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
        for press in ended {
            if matches!(press.hold, Hold::Runs) {
                self.hold_pager(press.pager, false, window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn is_dragging_pages(&self) -> bool {
        self.pager_presses.iter().any(|it| it.drag.is_dragging())
    }

    /// Ends the presses, because the banner around the pagers follows the pointer from now on.
    /// They were no gestures then. The Web SDK runs no release of a hold either, but it leaves a
    /// story that the hold has paused still for ever.
    pub(crate) fn give_up_presses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for press in mem::take(&mut self.pager_presses) {
            if !matches!(press.hold, Hold::Runs) || !self.resumes_on_release(press.pager) {
                continue;
            }
            let mut effects = self.catch_up(cx.background_executor().now());
            let released = self.state.apply(SceneEvent::PagerHeld {
                pager: press.pager,
                is_pressed: false,
            });
            let is_gesture = |it: &SceneEffect| {
                matches!(it, SceneEffect::Report { report, .. }
                    if matches!(report, Report::GesturePerformed(_)))
            };
            effects.extend(released.into_iter().filter(|it| !is_gesture(it)));
            self.follow_state(effects, window, cx);
        }
    }

    fn resumes_on_release(&self, node: NodeId) -> bool {
        let gestures = self.pager_model(node).map_or(&[][..], |it| &it.gestures);
        gestures.iter().any(|it| match &it.kind {
            GestureKind::Hold { release, .. } => {
                let mut outcomes = release.iter();
                outcomes.any(|it| matches!(it, Outcome::PagerPlayback { .. }))
            }
            _ => false,
        })
    }

    /// Forgets the presses. Returns what the scene has yet to hear of them.
    pub(super) fn drop_presses(&mut self) -> impl Iterator<Item = SceneEvent> + use<> {
        let presses = mem::take(&mut self.pager_presses).into_iter();
        let held = presses.filter(|it| matches!(it.hold, Hold::Runs));
        held.map(|it| SceneEvent::PagerHeld {
            pager: it.pager,
            is_pressed: false,
        })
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
