use airship_layout::model::{
    Dimension, EmbeddedPlacement, HorizontalPosition, Position, Presentation, VerticalPosition,
};
use gpui::{AnyElement, Context, Window, div, prelude::*};

use super::Panel;
use crate::scene_view::SceneView;
use crate::style;

const BELOW: Position = Position {
    horizontal: HorizontalPosition::Center,
    vertical: VerticalPosition::Bottom,
};

fn takes_height_from_host(placement: &EmbeddedPlacement) -> bool {
    matches!(placement.size.height, Dimension::Percent(_))
}

impl SceneView {
    /// Whether this is an embedded scene whose height is a share of the height of the host's
    /// element. The host has to give that element a height then. Any other embedded scene
    /// brings its height along.
    pub fn takes_height_from_host(&self) -> bool {
        let Presentation::Embedded(embedded) = &self.state.layout().presentation else {
            return false;
        };
        let placement = embedded.placements.resolve(self.state.environment());
        takes_height_from_host(placement)
    }

    /// Fills the element of the host, or takes the height of its content.
    pub(super) fn present_embedded(
        &mut self,
        placement: &EmbeddedPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_height = takes_height_from_host(placement);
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
