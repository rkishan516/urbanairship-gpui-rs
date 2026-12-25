//! What the mouse does on a pager. A finger arrives as a mouse too.

use std::mem;
use std::time::Instant;

use airship_layout::model::{AccessibilityActionKind, GestureKind, NodeId, Pager, View, ViewKind};
use airship_layout::scene::{SceneEvent, Swipe};
use gpui::{Bounds, Context, Pixels, Point, Window, px};

use super::SceneView;
use super::page_drag::{PageDrag, Pointer, RESISTANCE, Track};

/// A press that moved less than this is a tap.
const SLOP: Pixels = px(6.);
const SWIPE: Pixels = px(60.);

/// A press on the pages of a pager.
pub(super) struct PagerPress {
    pager: NodeId,
    start: Point<Pixels>,
    /// Where the pager was when the press began.
    area: Bounds<Pixels>,
    drag: PageDrag,
    /// Whether the scene knows that the pager is held.
    is_held: bool,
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
    pub(crate) fn press_pager(
        &mut self,
        node: NodeId,
        start: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let area = self.pagers.entry(node).or_default().area.get();
        let (width, height) = (area.size.width.into(), area.size.height.into());
        let can_turn = self.state.can_swipe(node);
        let is_held = self.has_gesture(node, |kind| matches!(kind, GestureKind::Hold { .. }));
        self.pager_press = Some(PagerPress {
            pager: node,
            start,
            area,
            drag: PageDrag::new(pointer(start, area, now), width, height, can_turn),
            is_held,
        });
        if is_held {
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
        self.pager_press.as_mut().filter(|it| it.pager == node)
    }

    pub(crate) fn drag_on(&mut self, node: NodeId) -> Option<&mut PageDrag> {
        self.press_on(node).map(|it| &mut it.drag)
    }

    /// The pointer moved with the button down, on the pager or elsewhere.
    pub(crate) fn drag_pager(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let rest = self.pagers.entry(node).or_default().track.offset(now);
        let Some(press) = self.press_on(node) else {
            return;
        };
        let at = pointer(position, press.area, now);
        let Some(mut offset) = press.drag.follow(at, rest) else {
            return;
        };
        if !self.has_page_beside(node, offset) {
            offset *= RESISTANCE;
        }
        self.pagers.entry(node).or_default().track = Track::Follows(offset);
        cx.notify();
    }

    /// The button came up, on the pager or elsewhere.
    pub(crate) fn release_pager(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let Some(press) = self.press_on(node) else {
            return;
        };
        let moved = position - press.start;
        let turn = press.drag.turn(pointer(position, press.area, now));
        let swipe = turn.or_else(|| {
            let is_far = moved.y.abs() >= SWIPE && moved.y.abs() > moved.x.abs();
            let swipe = if moved.y < px(0.) {
                Swipe::Up
            } else {
                Swipe::Down
            };
            (is_far && press.area.contains(&position)).then_some(swipe)
        });
        let is_dragging = press.drag.is_dragging();
        if mem::take(&mut press.is_held) {
            self.hold_pager(node, false, window, cx);
        }
        if is_dragging {
            // Nothing on the page takes the end of a drag for a click.
            cx.stop_propagation();
            self.pager_press = None;
        }
        if let Some(swipe) = swipe {
            self.apply(SceneEvent::PagerSwiped { pager: node, swipe }, window, cx);
        }
        cx.notify();
    }

    /// The button came up on the pager, and nothing on the page kept that for
    /// itself.
    pub(crate) fn tap_pager(
        &mut self,
        node: NodeId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.pager_press.take_if(|it| it.pager == node) else {
            return;
        };
        let moved = position - press.start;
        if moved.x.abs() > SLOP || moved.y.abs() > SLOP {
            return;
        }
        let at = position - press.area.origin;
        let event = SceneEvent::PagerTapped {
            pager: node,
            x: f64::from(at.x / press.area.size.width),
            y: f64::from(at.y / press.area.size.height),
        };
        self.apply(event, window, cx);
    }

    /// Ends a press whose release did not come here.
    pub(crate) fn end_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.pager_press.take() else {
            return;
        };
        if press.is_held {
            self.hold_pager(press.pager, false, window, cx);
        }
        cx.notify();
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

    fn has_gesture(&self, node: NodeId, wanted: impl Fn(&GestureKind) -> bool) -> bool {
        self.pager_model(node)
            .is_some_and(|pager| pager.gestures.iter().any(|it| wanted(&it.kind)))
    }
}
