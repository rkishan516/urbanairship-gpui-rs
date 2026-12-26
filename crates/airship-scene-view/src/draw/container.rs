use airship_layout::model::{
    Container, Dimension, Direction, LinearLayout, Margin, ScrollLayout, Size, View, ViewKind,
};
use airship_ui::{FocusRing, Layer, Layers, ScrollArea, ScrollState};
use gpui::{Along, AnyElement, Axis, Context, StyleRefinement, Window, prelude::*, px, rgb};

use super::backdrop::{self, Travel, Way};
use super::placed::in_layer;
use super::{Frame, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Sides, Slot};

impl SceneView {
    /// Views over each other, each at its own place.
    pub(super) fn draw_container(
        &mut self,
        view: &View,
        container: &Container,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inside = self.inside(view, slot);
        let is_rtl = self.is_rtl();
        let mut hugging = container.items.iter().filter(|item| {
            item.size.height == Dimension::Auto && self.state.is_visible(item.view.id)
        });
        let gives_height = match (hugging.next(), hugging.next()) {
            (Some(item), None) if !inside.height.is_known() => Some(item.view.id),
            _ => None,
        };
        let mut children = self.draw_backdrops(view.id, &container.backgrounds, inside, cx);
        let mut layers = Layers::default();
        for item in &container.items {
            let mut parent = inside;
            if !children.is_empty() {
                parent.behind = None;
            }
            let across = style::across(item.position.horizontal, is_rtl);
            let down = style::down(item.position.vertical);
            let mut slot = Slot::new(item.size, parent).in_corners_of(parent, across, down);
            if gives_height == Some(item.view.id) && slot.is_whole_width() {
                slot.corners = parent.corners;
            }
            slot.corners = Sides::without_margin(item.margin, is_rtl).corners(slot.corners);
            if matches!(slot.height, Extent::Part(_)) {
                slot = slot.less_high(item.margin.top.max(0.) + item.margin.bottom.max(0.));
            }
            let Some(child) = self.draw(&item.view, slot, window, cx) else {
                continue;
            };
            let layer = self.layer_of(&mut layers, item.size, item.margin);
            children.push(in_layer(child, layer));
        }
        let mut frame = Frame::column(children);
        frame.layout = style::clip(StyleRefinement::default());
        self.frame(view, slot, frame, cx)
    }

    /// The next layer, for an item of this size.
    fn layer_of(&self, layers: &mut Layers, size: Size, margin: Margin) -> Layer {
        let is_rtl = self.is_rtl();
        let open_edges = style::less(style::open_edges(size, margin, is_rtl), margin, is_rtl);
        layers.layer(open_edges, !self.is_in_what_is_tapped())
    }

    pub(super) fn draw_linear(
        &mut self,
        view: &View,
        linear: &LinearLayout,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inside = self.inside(view, slot);
        let is_vertical = linear.direction == Direction::Vertical;
        let order = self.state.item_order(view.id).into_iter();
        let shown = order.filter_map(|index| linear.items.get(index));
        let shown = shown.filter(|item| self.state.is_visible(item.view.id));
        let shown: Vec<_> = shown.collect();
        let fills_height = !inside.height.is_known()
            || (shown.iter()).any(|item| matches!(item.size.height, Dimension::Percent(_)));
        let has_layers = (linear.items.iter())
            .any(|item| can_overlap(item.margin) || self.figure_of(&item.view).is_some());
        let mut layers = Layers::default();
        let mut children = self.draw_backdrops(view.id, &linear.backgrounds, inside, cx);
        for (place, item) in shown.iter().enumerate() {
            let mut slot = Slot::new(item.size, inside);
            if is_vertical && shown.len() > 1 && matches!(slot.height, Extent::Part(_)) {
                slot.points_high = None;
            }
            if is_vertical && slot.is_whole_width() {
                let sides = Sides {
                    top: place == 0,
                    bottom: place + 1 == shown.len() && fills_height,
                    left: true,
                    right: true,
                };
                slot.corners = sides.corners(inside.corners);
                let sides = Sides::without_margin(item.margin, self.is_rtl());
                slot.corners = sides.corners(slot.corners);
            }
            let Some(mut child) = self.draw(&item.view, slot, window, cx) else {
                continue;
            };
            if has_layers {
                let layer = self.layer_of(&mut layers, item.size, item.margin);
                child = in_layer(child, layer);
            }
            children.push(child);
        }
        let mut frame = Frame::column(children);
        frame.layout = style::clip(StyleRefinement::default());
        self.frame(view, slot, frame, cx)
    }

    pub(super) fn draw_scroll(
        &mut self,
        view: &View,
        scroll: &ScrollLayout,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_vertical = scroll.direction == Direction::Vertical;
        let state = self.scrolls.entry(view.id);
        let state = state.or_insert_with(|| ScrollState::new(cx)).clone();
        let inside = self.inside(view, slot);
        let mut content = self.inside(view, slot);
        if is_vertical {
            content.height = Extent::Hug;
        } else {
            content.width = Extent::Hug;
        }
        if state.has_bar() {
            content.corners = Sides {
                top: true,
                bottom: is_vertical,
                left: !(is_vertical && self.is_rtl()),
                right: !is_vertical || self.is_rtl(),
            }
            .corners(content.corners);
        }
        let (axis, way) = if is_vertical {
            (Axis::Vertical, Way::Down)
        } else {
            (Axis::Horizontal, Way::Right)
        };
        self.add_scroll_area(axis, &state);
        let child = self.draw_on_sheet(view.id, &scroll.view, content, window, cx);
        let node = view.id;
        let region = ScrollArea::new(part_id(view.id, "scroll"), axis, &state, window, cx)
            .fill_height(true)
            .rtl(self.is_rtl())
            .bar_width(self.host_style.scrollbar_width)
            .bar_colors(self.host_style.scrollbar_colors)
            .focus_ring(inner_ring())
            .on_bar(cx.listener(move |this, press, window, cx| {
                this.press_bar(node, *press, window, cx);
            }))
            .wheel_before_fields(true)
            .is_too_long(self.scrolls(axis))
            .when_some(child, ScrollArea::child);
        let handle = state.handle().clone();
        let travel = Travel {
            way,
            gone: -handle.offset().along(axis),
            range: handle.max_offset().along(axis),
        };
        let mut children =
            self.draw_backdrops_along(view.id, &scroll.backgrounds, inside, Some(travel), cx);
        children.push(region.into_any_element());
        if backdrop::moves(&scroll.backgrounds) {
            let range = move || handle.max_offset().along(axis);
            children.push(backdrop::draw_again_if(move || range() != travel.range));
        }
        let mut frame = Frame::column(children);
        frame.layout = frame.layout.min_h_0().overflow_hidden();
        self.frame(view, slot, frame, cx)
    }
}

/// The ring that the Web SDK gives a scroll area, below the content, and a field without a
/// colour for its border.
pub(super) fn inner_ring() -> FocusRing {
    FocusRing::Solid {
        width: px(2.),
        color: rgb(0x0078d7).into(),
        offset: px(-2.),
    }
}

/// Whether an item with this margin can lie over the one beside it.
fn can_overlap(margin: Margin) -> bool {
    let Margin {
        top,
        bottom,
        start,
        end,
    } = margin;
    [top, bottom, start, end].iter().any(|side| *side < 0.)
}

pub(crate) fn can_scroll(view: &View) -> bool {
    let mut found = false;
    view.walk(&mut |view| {
        found |=
            matches!(&view.kind, ViewKind::ScrollLayout(it) if it.direction == Direction::Vertical);
    });
    found
}
