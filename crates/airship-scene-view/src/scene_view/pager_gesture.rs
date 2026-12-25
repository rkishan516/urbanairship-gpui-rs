//! Presses, drags, the wheel and keys, as gestures of a pager.

use std::time::{Duration, Instant};

use airship_layout::model::{
    AccessibilityActionKind, GestureKind, NodeId, Pager, SwipeDirection, View, ViewKind,
};
use airship_layout::scene::{SceneEvent, Swipe};
use gpui::{Context, KeyDownEvent, Pixels, Point, ScrollEvent, Window, px};

use super::SceneView;
use crate::draw::{SLIDE, Slide};

/// A press that moved less than this is a tap.
const SLOP: Pixels = px(6.);
const SWIPE: Pixels = px(60.);
/// The part of a narrow pager that is enough for a swipe.
const SWIPE_PART: f32 = 0.2;
/// A wheel that rests this long has ended its swipe.
const WHEEL_REST: Duration = Duration::from_millis(200);

pub(crate) struct Press {
    start: Point<Pixels>,
    is_dragging: bool,
}

/// Adds up the small steps of a trackpad. One swipe turns one page.
#[derive(Default)]
pub(crate) struct Wheel {
    travelled: Pixels,
    is_spent: bool,
    last: Option<Instant>,
}

impl Wheel {
    /// The swipe that this step completes.
    fn step(&mut self, x: Pixels, now: Instant) -> Option<Swipe> {
        let has_rested = self
            .last
            .is_none_or(|last| now.duration_since(last) >= WHEEL_REST);
        if has_rested {
            *self = Self::default();
        }
        self.last = Some(now);
        self.travelled += x;
        if self.is_spent || self.travelled.abs() < SWIPE {
            return None;
        }
        self.is_spent = true;
        Some(if self.travelled < px(0.) {
            Swipe::Left
        } else {
            Swipe::Right
        })
    }
}

impl SceneView {
    pub(crate) fn press_pager(
        &mut self,
        node: NodeId,
        start: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let motion = self.pagers.entry(node).or_default();
        motion.press = Some(Press {
            start,
            is_dragging: false,
        });
        self.hold_pager(node, window, cx);
    }

    /// Whether a drag on the pager does something, so that it selects no text.
    pub(crate) fn is_dragged_by_pointer(&self, node: NodeId) -> bool {
        self.state.can_swipe(node)
            || self.has_gesture(node, |kind| matches!(kind, GestureKind::Swipe { .. }))
    }

    fn hold_pager(&mut self, node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_gesture(node, |kind| matches!(kind, GestureKind::Hold { .. })) {
            return;
        }
        let motion = self.pagers.entry(node).or_default();
        if !std::mem::replace(&mut motion.is_held, true) {
            let is_pressed = true;
            self.apply(
                SceneEvent::PagerHeld {
                    pager: node,
                    is_pressed,
                },
                window,
                cx,
            );
        }
    }

    pub(crate) fn release_pager(
        &mut self,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(motion) = self.pagers.get_mut(&node) else {
            return;
        };
        if std::mem::take(&mut motion.is_held) {
            let is_pressed = false;
            self.apply(
                SceneEvent::PagerHeld {
                    pager: node,
                    is_pressed,
                },
                window,
                cx,
            );
        }
    }

    pub(crate) fn drag_pager(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        is_down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_swipe = self.state.can_swipe(node);
        let Some(motion) = self.pagers.get_mut(&node) else {
            return;
        };
        let Some(press) = &mut motion.press else {
            return;
        };
        if !is_down {
            // The button came up where the pager could not see it.
            self.let_go_of_pager(node, None, window, cx);
            return;
        }
        let moved = position - press.start;
        if can_swipe && moved.x.abs() > SLOP && moved.x.abs() > moved.y.abs() {
            press.is_dragging = true;
        }
        if press.is_dragging {
            motion.slide = None;
            motion.drag = moved.x;
            // The page gives way a little even where there is no other page.
            if self.beside(node, moved.x).is_none() {
                self.pagers.entry(node).or_default().drag = moved.x / 4.;
            }
            cx.notify();
        }
    }

    /// Ends the press. Without a position it was called off.
    pub(crate) fn let_go_of_pager(
        &mut self,
        node: NodeId,
        position: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.release_pager(node, window, cx);
        let can_swipe = self.state.can_swipe(node);
        let Some(motion) = self.pagers.get_mut(&node) else {
            return;
        };
        let Some(press) = motion.press.take() else {
            return;
        };
        let area = motion.area.get();
        let drag = std::mem::take(&mut motion.drag);
        if drag != px(0.) {
            let leaving = self.beside(node, drag);
            self.pagers.entry(node).or_default().slide = Some(Slide {
                began: cx.background_executor().now(),
                from: drag,
                leaving,
            });
            self.notify_after(SLIDE, cx);
        }
        let Some(position) = position else {
            return;
        };
        let moved = position - press.start;
        let (x, y) = (moved.x.abs(), moved.y.abs());
        let enough = SWIPE.min(area.size.width * SWIPE_PART);
        let swipe = if can_swipe && x > y && x >= enough.max(SLOP) {
            Some(if moved.x < px(0.) {
                Swipe::Left
            } else {
                Swipe::Right
            })
        } else if y > x && y >= SWIPE {
            Some(if moved.y < px(0.) {
                Swipe::Up
            } else {
                Swipe::Down
            })
        } else {
            None
        };
        if let Some(swipe) = swipe {
            self.apply(SceneEvent::PagerSwiped { pager: node, swipe }, window, cx);
        } else if x <= SLOP && y <= SLOP && !press.is_dragging && area.size.width > px(0.) {
            let at = position - area.origin;
            let event = SceneEvent::PagerTapped {
                pager: node,
                x: f64::from(at.x / area.size.width),
                y: f64::from(at.y / area.size.height),
            };
            self.apply(event, window, cx);
        }
    }

    pub(crate) fn wheel_pager(
        &mut self,
        node: NodeId,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(window.line_height());
        if delta.x.abs() <= delta.y.abs() || !self.state.can_swipe(node) {
            return;
        }
        cx.stop_propagation();
        let now = cx.background_executor().now();
        let motion = self.pagers.entry(node).or_default();
        if let Some(swipe) = motion.wheel.step(delta.x, now) {
            self.apply(SceneEvent::PagerSwiped { pager: node, swipe }, window, cx);
        }
    }

    /// Whether the key meant something to the pager.
    pub(crate) fn press_pager_key(
        &mut self,
        node: NodeId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.modifiers.modified() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if matches!(key, "left" | "right") {
            return self.turn_page(node, key == "right", window, cx);
        }
        let focus = self.pagers.get(&node).and_then(|it| it.focus.as_ref());
        if !focus.is_some_and(|focus| focus.is_focused(window)) {
            return false;
        }
        match key {
            "enter" => self.run_page_action(node, AccessibilityActionKind::Default, window, cx),
            "space" => {
                self.hold_pager(node, window, cx);
                self.pagers.get(&node).is_some_and(|it| it.is_held)
            }
            "up" | "down" => {
                let (wanted, swipe) = if key == "up" {
                    (SwipeDirection::Up, Swipe::Up)
                } else {
                    (SwipeDirection::Down, Swipe::Down)
                };
                let is_wanted = |kind: &GestureKind| matches!(kind, GestureKind::Swipe { direction, .. } if *direction == wanted);
                let is_known = self.has_gesture(node, is_wanted);
                if is_known {
                    self.apply(SceneEvent::PagerSwiped { pager: node, swipe }, window, cx);
                }
                is_known
            }
            _ => false,
        }
    }

    /// An arrow key does what the pointer would do at that side of the pager.
    pub(crate) fn turn_page(
        &mut self,
        node: NodeId,
        to_right: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let event = if self.state.can_swipe(node) {
            let swipe = if to_right { Swipe::Left } else { Swipe::Right };
            SceneEvent::PagerSwiped { pager: node, swipe }
        } else if self.has_gesture(node, |kind| matches!(kind, GestureKind::Tap { .. })) {
            SceneEvent::PagerTapped {
                pager: node,
                x: if to_right { 0.95 } else { 0.05 },
                y: 0.5,
            }
        } else {
            return false;
        };
        self.apply(event, window, cx);
        true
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

    /// The page that a drag to this side brings in, and the side it comes from:
    /// 1 is right.
    pub(crate) fn beside(&self, node: NodeId, drag: Pixels) -> Option<(usize, f32)> {
        let position = self.state.pager(node)?;
        let is_rtl = self.state.environment().is_rtl();
        let goes_on = (drag < px(0.)) != is_rtl;
        let index = if goes_on {
            position.index + 1
        } else {
            position.index.checked_sub(1)?
        };
        let page = *position.path.get(index)?;
        Some((page, if drag < px(0.) { 1. } else { -1. }))
    }

    fn pager_model(&self, node: NodeId) -> Option<&Pager> {
        match &self.state.view(node)?.kind {
            ViewKind::Pager(pager) => Some(pager),
            _ => None,
        }
    }

    fn has_gesture(&self, node: NodeId, wanted: impl Fn(&GestureKind) -> bool) -> bool {
        self.pager_model(node)
            .is_some_and(|pager| pager.gestures.iter().any(|it| wanted(&it.kind)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_flick_of_a_trackpad_is_one_swipe() {
        let mut wheel = Wheel::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(wheel.step(px(-40.), at(0)), None);
        assert_eq!(wheel.step(px(-40.), at(10)), Some(Swipe::Left));
        assert_eq!(wheel.step(px(-90.), at(20)), None);
        assert_eq!(wheel.step(px(70.), at(400)), Some(Swipe::Right));
    }
}
