use std::sync::Arc;

use airship_layout::model::{
    Container, Dimension, Direction, LinearLayout, Margin, ScrollLayout, View, ViewKind,
};
use airship_ui::{FocusRing, Layers, ScrollArea, ScrollState};
use gpui::{
    AlignSelf, Along, AnyElement, Axis, Context, StyleRefinement, Window, div, prelude::*, px, rgb,
};

use super::backdrop::{self, Travel, Way};
use super::{Frame, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Shrink, Sides, Slot};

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
        let has_natural_height = container.items.iter().any(|item| {
            !matches!(item.size.height, Dimension::Percent(_))
                && self.state.is_visible(item.view.id)
        });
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
            // In a container that hugs its content, a part of the height means a
            // part of what the other items need.
            let follows = has_natural_height
                && !inside.height.is_known()
                && matches!(item.size.height, Dimension::Percent(_));
            let mut parent = inside;
            if follows {
                parent.height = Extent::Part(1.);
            }
            if !children.is_empty() {
                parent.behind = None;
            }
            let across = style::across(item.position.horizontal, is_rtl);
            let down = style::down(item.position.vertical);
            let mut slot = Slot::new(item.size, parent).in_corners_of(parent, across, down);
            if gives_height == Some(item.view.id) && slot.is_whole_width() {
                slot.corners = parent.corners;
            }
            if !slot.height.is_known() && can_scroll(&item.view) {
                slot.shrink = Shrink::ToRoom;
            }
            let Some(child) = self.draw_item(&item.view, slot, item.margin, window, cx) else {
                continue;
            };
            let open_edges = style::open_edges(item.size, item.margin, is_rtl);
            let child = layers.layer(child, open_edges, !self.is_in_what_is_tapped());
            let cell = style::place(div().flex(), item.position, is_rtl).child(child);
            let cell = if follows {
                cell.absolute().inset_0()
            } else {
                cell.col_start(1).row_start(1).min_w_0().min_h_0()
            };
            let cell = match slot.width {
                // A child that is too wide shows its start, wherever it is placed.
                Extent::Points(width) if !is_rtl => {
                    cell.min_w(px(width) + style::points(item.margin.start + item.margin.end))
                }
                _ => cell,
            };
            children.push(cell.into_any_element());
        }
        let mut frame = Frame::column(children);
        frame.layout = style::clip(StyleRefinement::default().grid().grid_cols(1).grid_rows(1));
        self.frame(view, slot, frame, cx)
    }

    /// Draws a view with the margin that its parent puts around it. `slot` is
    /// the place in the parent without the margin.
    pub(super) fn draw_item(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        margin: Margin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !style::has_margin(margin) {
            return self.draw(view, slot, window, cx);
        }
        let mut inside = slot.within_wrapper();
        inside.corners = Sides::without_margin(margin, self.is_rtl()).corners(slot.corners);
        if matches!(slot.shrink, Shrink::ToNothing | Shrink::ToRoom) {
            inside.shrink = slot.shrink;
        }
        let child = self.draw(view, inside, window, cx)?;
        let wrapper = slot.around(margin).apply(div().flex());
        let wrapper = style::pull(wrapper, slot, margin, self.is_rtl());
        Some(
            style::pad(wrapper, margin, self.is_rtl())
                .child(child)
                .into_any_element(),
        )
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
        let is_rtl = self.is_rtl();
        let is_vertical = linear.direction == Direction::Vertical;
        let shown: Vec<usize> = self
            .state
            .item_order(view.id)
            .into_iter()
            .filter(|index| {
                let item = linear.items.get(*index);
                item.is_some_and(|item| self.state.is_visible(item.view.id))
            })
            .collect();
        let fills_height = !inside.height.is_known()
            || shown
                .iter()
                .any(|index| matches!(linear.items[*index].size.height, Dimension::Percent(_)));

        let can_overlap = linear.items.iter().any(|item| {
            let Margin {
                top,
                bottom,
                start,
                end,
            } = item.margin;
            [top, bottom, start, end].iter().any(|side| *side < 0.)
        });

        let mut children = self.draw_backdrops(view.id, &linear.backgrounds, inside, cx);
        let mut layers = Layers::default();
        for (place, index) in shown.iter().enumerate() {
            let item = &linear.items[*index];
            let mut slot = Slot::new(item.size, inside);
            slot.shrink = shrink(&item.view, slot, is_vertical);
            slot.align = item.position.map(|position| {
                if is_vertical {
                    align(style::across(position.horizontal, is_rtl))
                } else {
                    align(style::down(position.vertical))
                }
            });
            if !is_vertical
                && !slot.height.is_known()
                && matches!(item.size.height, Dimension::Percent(_))
            {
                slot.align = Some(AlignSelf::Stretch);
            }
            if is_vertical && slot.is_whole_width() {
                if place == 0 {
                    slot.corners.top_left = inside.corners.top_left;
                    slot.corners.top_right = inside.corners.top_right;
                }
                if place + 1 == shown.len() && fills_height {
                    slot.corners.bottom_left = inside.corners.bottom_left;
                    slot.corners.bottom_right = inside.corners.bottom_right;
                }
            }
            let Some(child) = self.draw_item(&item.view, slot, item.margin, window, cx) else {
                continue;
            };
            children.push(if can_overlap {
                let open_edges = style::open_edges(item.size, item.margin, is_rtl);
                let resets_cursor = !self.is_in_what_is_tapped();
                let layer = layers.layer(child, open_edges, resets_cursor);
                layer.into_any_element()
            } else {
                child
            });
        }

        let layout = style::clip(StyleRefinement::default().flex().items_center());
        let spacing = style::points(linear.spacing.max(0.));
        let mut frame = Frame::column(children);
        frame.layout = match (is_vertical, is_rtl) {
            (true, _) => layout.flex_col().gap_y(spacing),
            (false, false) => layout.flex_row().gap_x(spacing),
            (false, true) => layout.flex_row_reverse().gap_x(spacing),
        };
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
        content.shrink = Shrink::Never;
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
        let child = self.draw(&scroll.view, content, window, cx);
        let (axis, way) = if is_vertical {
            (Axis::Vertical, Way::Down)
        } else {
            (Axis::Horizontal, Way::Right)
        };
        let region = ScrollArea::new(part_id(view.id, "scroll"), axis, &state, window, cx)
            .fill_height(inside.height.is_known())
            .rtl(self.is_rtl())
            .bar_width(self.host_style.scrollbar_width)
            .bar_colors(self.host_style.scrollbar_colors)
            .focus_ring(scroll_ring())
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

/// The ring that the Web SDK gives a scroll area. It covers the content.
fn scroll_ring() -> FocusRing {
    FocusRing::Solid {
        width: px(2.),
        color: rgb(0x0078d7).into(),
        offset: px(-2.),
    }
}

fn align(at: f32) -> AlignSelf {
    match at {
        0. => AlignSelf::FlexStart,
        1. => AlignSelf::FlexEnd,
        _ => AlignSelf::Center,
    }
}

/// How an item of a linear layout gives way. A fixed size stays. Text in a row
/// wraps, text in a column does not get cut, and what scrolls can always shrink.
fn shrink(view: &View, slot: Slot, is_vertical: bool) -> Shrink {
    let extent = if is_vertical { slot.height } else { slot.width };
    match extent {
        Extent::Points(_) => Shrink::Never,
        Extent::Part(_) => Shrink::ToNothing,
        Extent::Hug if is_vertical => {
            if can_scroll(view) {
                Shrink::ToNothing
            } else {
                Shrink::Never
            }
        }
        Extent::Hug => match view.kind {
            ViewKind::Button(_)
            | ViewKind::IconView(_)
            | ViewKind::StackImageView(_)
            | ViewKind::Checkbox(_)
            | ViewKind::RadioInput(_)
            | ViewKind::Toggle(_)
            | ViewKind::PagerIndicator(_) => Shrink::Never,
            _ => Shrink::ToContent,
        },
    }
}

pub(crate) fn can_scroll(view: &View) -> bool {
    let mut found = false;
    view.walk(&mut |view| {
        found |=
            matches!(&view.kind, ViewKind::ScrollLayout(it) if it.direction == Direction::Vertical);
    });
    found
}
