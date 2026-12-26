use airship_layout::model::{Modal, ModalPlacement};
use airship_layout::report::Resolution;
use airship_layout::scene::SceneEvent;
use airship_ui::{FocusScope, over_pages, shade_over_pages};
use gpui::{AnyElement, ClickEvent, Context, Role, Window, deferred, div, point, prelude::*};

use super::{Panel, Room};
use crate::draw::PanelRoom;
use crate::scene_view::SceneView;
use crate::style;

/// The same as the modals of `airship-ui`, below their open lists.
const PRIORITY: usize = 1000;

impl SceneView {
    pub(super) fn present_modal(
        &mut self,
        modal: &Modal,
        placement: &ModalPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let is_rtl = self.state.environment().is_rtl();
        let has_shade = !placement.web.ignore_shade;
        let appearance = self.modal_appearance(has_shade, window, cx);
        let part = point(
            style::across(placement.position.horizontal, is_rtl),
            style::down(placement.position.vertical),
        );
        let edges = style::edges(placement.margin, is_rtl);
        let place = PanelRoom {
            shift: appearance.shift,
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
                margin: placement.margin,
            }),
            place,
        };
        let panel = self
            .draw_panel(panel, window, cx)
            .occlude()
            .role(Role::Dialog)
            .a11y_synthetic_children(|dialog| dialog.parent_node().set_modal())
            .aria_label(self.title())
            .left(appearance.shift.x)
            .top(appearance.shift.y)
            .opacity(appearance.opacity)
            // A press beside the controls takes the focus from them.
            .track_focus(&self.focus)
            .when(!has_shade, |panel| {
                panel.on_key_down(cx.listener(Self::press_key))
            });
        let shade = placement.shade_color.as_ref();
        let shade = shade.map(|color| style::hsla(self.state.color(color)));
        let shade = shade.map(|color| color.opacity(appearance.shade));
        let layer = div()
            .id("shade")
            .debug_selector(|| "shade".into())
            .w(viewport.width)
            .h(viewport.height)
            .flex()
            .overflow_hidden()
            .when(has_shade, |layer| {
                layer
                    .when_some(shade, |layer, shade| layer.bg(shade))
                    .occlude()
                    .track_focus(&self.focus)
                    .focus_trap(&self.focus)
                    // As on the web, a press on the shade leaves the focus where it is.
                    .on_any_mouse_down(|_, window, _| window.prevent_default())
                    .on_key_down(cx.listener(Self::press_key))
            })
            .when(has_shade && modal.dismiss_on_touch_outside, |layer| {
                layer.on_click(cx.listener(|this, click: &ClickEvent, window, cx| {
                    if matches!(click, ClickEvent::Mouse(_)) {
                        let event = SceneEvent::DismissRequested(Resolution::UserDismissed);
                        this.apply(event, window, cx);
                    }
                }))
            });
        let layer = style::place(layer, placement.position, is_rtl);
        let layer = style::pad(layer, placement.margin, is_rtl);
        let layer = layer.child(over_pages("panel", style::round_half_up(panel, window)));
        let layer = if has_shade {
            let shade = shade.unwrap_or_else(gpui::transparent_black);
            shade_over_pages("shade", layer, shade).into_any_element()
        } else {
            layer.into_any_element()
        };
        deferred(self.over_window(layer))
            .with_priority(PRIORITY)
            .into_any_element()
    }
}
