use std::cell::Cell;
use std::rc::Rc;

use airship_layout::model::{ConstrainedSize, Dimension, EmbeddedPlacement, Presentation};
use gpui::{
    AnyElement, Bounds, Context, Point, Size, Window, canvas, div, point, prelude::*, px, relative,
    size,
};

use super::{Panel, limit};
use crate::draw::PanelRoom;
use crate::scene_view::SceneView;
use crate::style::{self, Extent};

fn takes_height_from_host(placement: &EmbeddedPlacement) -> bool {
    matches!(placement.size.height, Dimension::Percent(_))
}

impl SceneView {
    /// Whether this is an embedded scene whose height is a share of the height of the host's
    /// element. The host has to give that element a height then. Any other embedded scene
    /// brings its height along, and is in the middle of an element that is higher.
    pub fn takes_height_from_host(&self) -> bool {
        let Presentation::Embedded(embedded) = &self.state.layout().presentation else {
            return false;
        };
        let placement = embedded.placements.resolve(self.state.environment());
        takes_height_from_host(placement)
    }

    /// The scene in the middle of the host's element, as in the Web SDK.
    ///
    /// The element keeps the height that the host gives it. Without one it is as high as the
    /// scene with its margins, where a percentage counts as `auto`. After that a percentage is a
    /// part of the whole element, margins included. Only the width ends at the margins. A scene
    /// that is too high in pixels or by its content begins at its top margin, and the element
    /// cuts off the rest.
    pub(super) fn present_embedded(
        &mut self,
        placement: &EmbeddedPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stated = placement.size;
        let is_share = takes_height_from_host(placement);
        let is_rtl = self.state.environment().is_rtl();
        let has_height = stated.height != Dimension::Auto;
        let share = |dimension| match Extent::new(dimension, true) {
            Extent::Part(part) => Some(part),
            Extent::Points(_) | Extent::Hug => None,
        };
        // The element says where it is before the scene in it asks.
        let around = Rc::new(Cell::new(Bounds::default()));
        let place = PanelRoom {
            around: around.clone(),
            margin: style::edges(placement.margin, is_rtl),
            part: point(0.5, 0.5),
            shift: Point::default(),
            share: size(share(placement.size.width), share(placement.size.height)),
            limits: Size::default(),
            is_element: true,
            scroll: None,
        };
        let panel = Panel {
            size: ConstrainedSize {
                height: if has_height {
                    Dimension::Percent(100.)
                } else {
                    Dimension::Auto
                },
                min_height: None,
                max_height: None,
                ..stated
            },
            border: placement.border.clone(),
            background: placement.background_color.clone(),
            shadow: None,
            has_height,
            room: None,
            place,
        };
        let panel = self
            .draw_panel(panel, window, cx)
            .track_focus(&self.focus)
            .on_any_mouse_down(cx.listener(Self::press_beside_controls))
            .on_key_down(cx.listener(Self::press_key));
        let (left, right) = style::left_and_right(placement.margin, is_rtl);
        let panel = panel
            .ml(style::points(left.max(0.)))
            .mr(style::points(right.max(0.)));

        let row = div()
            .w_full()
            .flex()
            .justify_center()
            .mt(style::points(placement.margin.top.max(0.)))
            .mb(style::points(placement.margin.bottom.max(0.)));
        let mut row = match Extent::new(stated.height, true) {
            Extent::Points(value) => row.h(px(value)),
            Extent::Part(part) => row.h(relative(part)),
            Extent::Hug => row,
        };
        row.style().min_size.height = stated.min_height.and_then(|it| limit(it, None));
        row.style().max_size.height = stated.max_height.and_then(|it| limit(it, None));
        // The track of a grid is what a percentage counts from, also when the height of the
        // track comes from its content. One that grows with the content keeps a scene that is
        // too high at its top margin.
        div()
            .relative()
            .grid()
            .grid_cols(1)
            .when(is_share, |place| place.grid_rows(1))
            .items_center()
            .size_full()
            .overflow_hidden()
            .child(
                canvas(move |bounds, _, _| around.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(row.child(panel))
            .into_any_element()
    }
}
