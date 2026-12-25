//! What the mouse does on a pager. A finger arrives as a mouse too.

use std::mem;
use std::time::Instant;

use airship_layout::model::{
    AccessibilityActionKind, GestureKind, MediaType, NodeId, Pager, View, ViewKind,
};
use airship_layout::scene::{SceneEvent, Swipe};
use airship_ui::Button;
use gpui::{
    Bounds, Context, InteractiveElement, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    Task, Window,
};

use super::page_drag::{HOLD, PageDrag, Pointer, RESISTANCE, Track};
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

/// A press on the pages of a pager.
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

    pub(crate) fn press_pager(
        &mut self,
        node: NodeId,
        start: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let under = self.under_pointer(node);
        // A pager on a page of this one has heard of the press first.
        if under == Under::Elsewhere || self.pager_press.is_some() {
            return;
        }
        self.note_press(PressOn::Pager);
        self.is_press_taken = true;
        let now = cx.background_executor().now();
        let area = self.pagers.entry(node).or_default().area.get();
        let (width, height) = (area.size.width.into(), area.size.height.into());
        let can_turn = under != Under::Field && self.state.can_swipe(node);
        let mut hold = Hold::No;
        if self.can_be_held(node) {
            let _until = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(HOLD).await;
                this.update_in(cx, |this, window, cx| this.start_hold(node, window, cx))
                    .ok();
            });
            hold = Hold::Waits { _until };
        }
        self.pager_press = Some(PagerPress {
            pager: node,
            area,
            drag: PageDrag::new(pointer(start, area, now), width, height, can_turn),
            hold,
        });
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
        if matches!(press.hold, Hold::Waits { .. }) {
            press.hold = Hold::No;
        }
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
        let up = pointer(position, press.area, now);
        let (turn, swipe) = (press.drag.turn(up), press.drag.swipe(up));
        let hold = mem::replace(&mut press.hold, Hold::No);
        if press.drag.is_dragging() {
            // Nothing on the page takes the end of a drag for a click.
            cx.stop_propagation();
            self.pager_press = None;
        }
        // All of them can be true of one press. The Web SDK has this order.
        if let Some(swipe) = turn {
            self.swipe_pager(node, swipe, window, cx);
        }
        if matches!(hold, Hold::Runs) {
            self.hold_pager(node, false, window, cx);
        }
        if let Some(swipe) = swipe {
            self.swipe_pager(node, swipe, window, cx);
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
        let Some(press) = self.pager_press.take_if(|it| it.pager == node) else {
            return;
        };
        let up = pointer(position, press.area, cx.background_executor().now());
        if self.under_pointer(node) != Under::Page || !press.drag.is_tap(up) {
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
        if matches!(press.hold, Hold::Runs) {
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

    fn can_be_held(&self, node: NodeId) -> bool {
        self.pager_model(node).is_some_and(|pager| {
            let mut gestures = pager.gestures.iter();
            gestures.any(|it| matches!(it.kind, GestureKind::Hold { .. }))
        })
    }
}
