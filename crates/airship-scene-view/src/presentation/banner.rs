use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use airship_layout::model::{BannerPlacement, HorizontalPosition, Position, VerticalPosition};
use airship_layout::report::Resolution;
use airship_layout::scene::SceneEvent;
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Role, Window, canvas, deferred, div, prelude::*, px,
};

use super::{Panel, Room, ease, over_window};
use crate::scene_view::{Phase, SceneView};
use crate::style;

/// Above the page of the host, below its modals.
const PRIORITY: usize = 900;
const SLOP: Pixels = px(6.);
/// A drag over this much of the banner, or this far, dismisses it.
const DISMISS_PART: f32 = 0.35;
const DISMISS_DISTANCE: Pixels = px(80.);
const SNAP_BACK: std::time::Duration = std::time::Duration::from_millis(200);

/// What the pointer does to a banner.
#[derive(Default)]
pub(crate) struct BannerMotion {
    is_hovered: bool,
    press: Option<Press>,
    /// How far it was dragged toward the bottom.
    drag: Pixels,
    /// When it was let go of, on its way back.
    released: Option<Instant>,
    area: Rc<Cell<Bounds<Pixels>>>,
}

struct Press {
    start: Point<Pixels>,
    has_moved: bool,
}

impl BannerMotion {
    /// Whether the user keeps the banner, so that it may not leave by itself.
    pub fn is_kept(&self) -> bool {
        self.is_hovered || self.press.is_some()
    }
}

impl SceneView {
    pub(super) fn present_banner(
        &mut self,
        placement: &BannerPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let is_rtl = self.state.environment().is_rtl();
        let home = Position {
            horizontal: HorizontalPosition::Center,
            vertical: match placement.position.vertical {
                VerticalPosition::Top => VerticalPosition::Top,
                VerticalPosition::Center | VerticalPosition::Bottom => VerticalPosition::Bottom,
            },
        };
        let mut reach = self.banner.area.get().size;
        if reach.height == px(0.) {
            reach = viewport;
        }
        let margin = placement.margin;
        reach.height += style::points(margin.top.max(0.) + margin.bottom.max(0.));
        let appearance = self.appearance(home, reach, window, cx);
        let drag = self.drag_offset(window, cx);

        let panel = Panel {
            size: placement.size,
            border: placement.border.clone(),
            background: placement.background_color.clone(),
            shadow: placement.shadow.clone(),
            has_height: true,
            room: Some(Room {
                window: viewport,
                margin,
            }),
        };
        let is_tappable = self.state.is_message_tappable();
        let is_open = matches!(self.phase, Phase::Shown { .. });
        let panel = self
            .draw_panel(panel, window, cx)
            .occlude()
            .role(if is_tappable {
                Role::Button
            } else {
                Role::Group
            })
            .aria_label(self.title())
            .track_focus(&self.focus.clone().tab_stop(is_tappable))
            .on_key_down(cx.listener(Self::press_key))
            .focus_visible({
                let ring = self.focus_ring();
                move |style| style.border_2().border_color(ring)
            })
            .left(appearance.shift.x)
            .top(appearance.shift.y + drag)
            .on_hover(cx.listener(|this, is_hovered: &bool, window, cx| {
                this.banner.is_hovered = *is_hovered;
                this.sync_clock(window, cx);
            }))
            // A click must not take focus from what the user works on.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if this.is_press_taken {
                        return;
                    }
                    this.banner.press = Some(Press {
                        start: event.position,
                        has_moved: false,
                    });
                    this.banner.released = None;
                    this.sync_clock(window, cx);
                    cx.notify();
                }),
            )
            .when(is_tappable, |panel| {
                panel
                    .cursor_pointer()
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        let key = event.keystroke.key.as_str();
                        if this.focus.is_focused(window) && matches!(key, "enter" | "space") {
                            cx.stop_propagation();
                            this.apply(SceneEvent::MessageTapped, window, cx);
                        }
                    }))
                    .on_a11y_action(gpui::AccessibleAction::Click, {
                        let scene = cx.weak_entity();
                        move |_, window, cx| {
                            scene
                                .update(cx, |this, cx| {
                                    this.apply(SceneEvent::MessageTapped, window, cx);
                                })
                                .ok();
                        }
                    })
            })
            .child(self.follow_pointer(is_open && placement.swipe_to_dismiss, home, cx));
        let layer = div()
            .w(viewport.width)
            .h(viewport.height)
            .flex()
            .overflow_hidden()
            .opacity(appearance.opacity);
        let layer = style::place(layer, placement.position, is_rtl);
        let layer = style::pad(layer, margin, is_rtl).child(panel);
        deferred(over_window(layer))
            .with_priority(PRIORITY)
            .into_any_element()
    }

    fn drag_offset(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Pixels {
        let Some(released) = self.banner.released else {
            return self.banner.drag;
        };
        let passed = cx.background_executor().now().duration_since(released);
        let part = passed.as_secs_f32() / SNAP_BACK.as_secs_f32();
        if part >= 1. {
            self.banner.released = None;
            self.banner.drag = px(0.);
        } else {
            window.request_animation_frame();
        }
        self.banner.drag * (1. - ease(part))
    }

    /// Follows the pointer all over the window while the banner is pressed.
    /// Listens all the time, because a press and its end can come in one frame.
    fn follow_pointer(
        &self,
        can_drag: bool,
        home: Position,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scene = cx.weak_entity();
        let area = self.banner.area.clone();
        canvas(
            move |bounds, _, _| area.set(bounds),
            move |_, _, window, _| {
                let released = scene.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let is_down = event.pressed_button == Some(MouseButton::Left);
                    scene
                        .update(cx, |this, cx| {
                            if is_down {
                                this.drag_banner(event.position, can_drag, home, cx);
                            } else {
                                this.let_go_of_banner(false, home, window, cx);
                            }
                        })
                        .ok();
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                        return;
                    }
                    released
                        .update(cx, |this, cx| {
                            this.let_go_of_banner(true, home, window, cx);
                        })
                        .ok();
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn drag_banner(
        &mut self,
        position: Point<Pixels>,
        can_drag: bool,
        home: Position,
        cx: &mut Context<Self>,
    ) {
        let can_drag = can_drag && !self.is_selecting();
        let Some(press) = &mut self.banner.press else {
            return;
        };
        let moved = position - press.start;
        press.has_moved |= moved.x.abs() > SLOP || moved.y.abs() > SLOP;
        if !press.has_moved || !can_drag {
            return;
        }
        // Away from its edge it only gives way a little.
        self.banner.drag = if toward_edge(moved.y, home) > px(0.) {
            moved.y
        } else {
            moved.y / 5.
        };
        cx.notify();
    }

    fn let_go_of_banner(
        &mut self,
        may_tap: bool,
        home: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.banner.press.take() else {
            return;
        };
        let height = self.banner.area.get().size.height;
        let enough = (height * DISMISS_PART).min(DISMISS_DISTANCE);
        if press.has_moved && toward_edge(self.banner.drag, home) > enough.max(SLOP) {
            let event = SceneEvent::DismissRequested(Resolution::UserDismissed);
            self.apply(event, window, cx);
            return;
        }
        if self.banner.drag != px(0.) {
            self.banner.released = Some(cx.background_executor().now());
            self.notify_after(SNAP_BACK, cx);
        }
        self.sync_clock(window, cx);
        cx.notify();
        if may_tap && !press.has_moved && self.state.is_message_tappable() {
            self.apply(SceneEvent::MessageTapped, window, cx);
        }
    }
}

/// How far a movement goes toward the edge where the banner sits.
fn toward_edge(y: Pixels, home: Position) -> Pixels {
    if home.vertical == VerticalPosition::Top {
        -y
    } else {
        y
    }
}
