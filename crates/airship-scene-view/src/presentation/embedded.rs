use airship_layout::model::{
    Dimension, EmbeddedPlacement, HorizontalPosition, Position, VerticalPosition,
};
use gpui::{AnyElement, Context, Window, div, prelude::*};

use super::Panel;
use crate::scene_view::SceneView;
use crate::style;

const BELOW: Position = Position {
    horizontal: HorizontalPosition::Center,
    vertical: VerticalPosition::Bottom,
};

impl SceneView {
    /// Fills the element of the host, or takes the height of its content.
    pub(super) fn present_embedded(
        &mut self,
        placement: &EmbeddedPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_height = matches!(placement.size.height, Dimension::Percent(_));
        let reach = window.viewport_size();
        let appearance = self.appearance(BELOW, reach, window, cx);
        let panel = Panel {
            size: placement.size,
            border: placement.border.clone(),
            background: placement.background_color.clone(),
            shadow: None,
            has_height,
            room: None,
        };
        let panel = self
            .draw_panel(panel, window, cx)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::press_key))
            .left(appearance.shift.x)
            .top(appearance.shift.y)
            .opacity(appearance.opacity);
        let space = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .w_full()
            .min_h_0()
            .when(has_height, |space| space.h_full())
            .overflow_hidden();
        style::pad(space, placement.margin, self.state.environment().is_rtl())
            .child(panel)
            .into_any_element()
    }
}
