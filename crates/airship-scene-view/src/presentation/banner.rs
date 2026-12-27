use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use airship_layout::model::{BannerPlacement, HorizontalPosition, Position, VerticalPosition};
use airship_layout::report::Resolution;
use airship_layout::scene::SceneEvent;
use airship_ui::over_pages;
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Role, Window, canvas, deferred, div, point, prelude::*, px,
};

use super::{Panel, Room, ease};
use crate::draw::PanelRoom;
use crate::scene_view::{Phase, PressOn, SceneView};
use crate::style;

/// Above the page of the host, below its modals.
const PRIORITY: usize = 900;
const SLOP: Pixels = px(6.);
/// From here on a press is for the banner alone, and for nothing on it.
const TAKES_PRESS: Pixels = px(8.);
/// A drag over this much of the banner, or this far, dismisses it.
const DISMISS_PART: f32 = 0.35;
const DISMISS_DISTANCE: Pixels = px(80.);
const SNAP_BACK: std::time::Duration = std::time::Duration::from_millis(200);

/// What the pointer does to a banner.
#[derive(Default)]
pub(crate) struct BannerMotion {
    press: Option<Press>,
    /// How far it was dragged toward the bottom.
    drag: Pixels,
    /// When it was let go of, on its way back.
    released: Option<Instant>,
    area: Rc<Cell<Bounds<Pixels>>>,
}

struct Press {
    start: Point<Pixels>,
    /// The edge where the banner sits.
    home: Position,
    has_moved: bool,
    is_taken: bool,
    /// Then a tap is for the control alone.
    is_on_control: bool,
}

impl BannerMotion {
    /// Whether the press is for the banner alone.
    pub fn has_taken_press(&self) -> bool {
        self.press.as_ref().is_some_and(|it| it.is_taken)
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
        let mut size = self.banner.area.get().size;
        if size.height == px(0.) {
            // Nothing is known before the first frame, so that one is out of sight.
            size = viewport;
        }
        let margin = placement.margin;
        let appearance = self.banner_appearance(home, size, window, cx);
        let drag = self.drag_offset(window, cx);

        let part = point(
            style::across(placement.position.horizontal, is_rtl),
            style::down(placement.position.vertical),
        );
        let edges = style::edges(placement.margin, is_rtl);
        let place = PanelRoom {
            shift: appearance.shift + point(px(0.), drag),
            ..PanelRoom::in_window(edges, part, window)
        };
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
            place,
        };
        let is_tappable = self.state.is_message_tappable();
        let is_open = matches!(self.phase, Phase::Shown { .. });
        let panel = self.draw_panel(panel, window, cx);
        let is_stop = self.is_banner_stop();
        let panel = panel
            .occlude()
            .role(if is_tappable {
                Role::Button
            } else {
                Role::Region
            })
            .aria_label(self.title())
            .track_focus(&self.focus.clone().tab_stop(is_stop))
            .on_key_down(cx.listener(Self::press_key))
            .left(appearance.shift.x)
            .top(appearance.shift.y + drag)
            .on_any_mouse_down(cx.listener(Self::press_beside_controls))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if this.texts.press == PressOn::Field {
                        return;
                    }
                    this.banner.press = Some(Press {
                        start: event.position,
                        home,
                        has_moved: false,
                        is_taken: false,
                        is_on_control: this.is_press_taken,
                    });
                    this.banner.released = None;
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
        let layer = layer.child(over_pages("panel", style::keep_clear(panel, edges, window)));
        deferred(self.over_window(layer))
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
                                this.drag_banner(event.position, can_drag, home, window, cx);
                            } else {
                                this.let_go_of_banner(false, window, cx);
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
                            this.let_go_of_banner(true, window, cx);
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_drag = can_drag && !self.is_selecting();
        let is_free = !self.is_dragging_pages();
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
        if is_free && !press.is_taken && moved.y.abs() >= TAKES_PRESS {
            press.is_taken = true;
            self.give_up_presses(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn let_go_of_banner(
        &mut self,
        may_tap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.banner.press.take() else {
            return;
        };
        let height = self.banner.area.get().size.height;
        let enough = (height * DISMISS_PART).min(DISMISS_DISTANCE);
        if press.has_moved && toward_edge(self.banner.drag, press.home) > enough.max(SLOP) {
            let event = SceneEvent::DismissRequested(Resolution::UserDismissed);
            self.apply(event, window, cx);
            return;
        }
        if self.banner.drag != px(0.) {
            self.banner.released = Some(cx.background_executor().now());
            self.notify_after(SNAP_BACK, cx);
        }
        cx.notify();
        let is_tap = may_tap && !press.has_moved && !press.is_on_control;
        if is_tap && self.state.is_message_tappable() {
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
