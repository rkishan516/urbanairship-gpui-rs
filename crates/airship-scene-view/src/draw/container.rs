use std::sync::Arc;

use airship_layout::model::{
    Container, Dimension, Direction, LinearItem, LinearLayout, Margin, ScrollLayout, View, ViewKind,
};
use airship_ui::{FocusRing, ScrollArea, ScrollState};
use gpui::{
    AlignSelf, Along, AnyElement, Axis, Context, StyleRefinement, Window, div, prelude::*, px,
    relative, rgb,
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
        if slot.shrink != Shrink::Never {
            inside.shrink = slot.shrink;
        }
        let child = self.draw(view, inside, window, cx)?;
        let wrapper = slot.around(margin).apply(div().flex());
        let wrapper = style::pull(wrapper, slot, margin, self.is_rtl());
        let is_field = matches!(view.kind, ViewKind::TextInput(_) | ViewKind::Dropdown(_));
        let shrinks = is_field && !slot.width.is_known();
        let wrapper = wrapper.when(shrinks, |it| it.max_w_full());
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

        let shares_width = !is_vertical
            && !linear.items.is_empty()
            && linear
                .items
                .iter()
                .all(|it| it.size.width == Dimension::Auto);

        let mut items = Vec::new();
        for (place, index) in shown.iter().enumerate() {
            let item = &linear.items[*index];
            let mut slot = Slot::new(item.size, inside);
            slot.shrink = shrink(slot, &item.view, is_vertical);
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
            let keeps_words = !is_vertical && !shares_width && !slot.width.is_known();
            let drawn = if keeps_words {
                self.draw_down_to_words(item, slot, window, cx)
            } else {
                self.draw_item(&item.view, slot, item.margin, window, cx)
            };
            items.extend(drawn);
        }

        let layout = style::clip(StyleRefinement::default().items_center());
        let spacing = style::points(linear.spacing.max(0.));
        let layout = if is_vertical {
            layout.flex().flex_col().gap_y(spacing)
        } else if shares_width {
            // Equal shares, of which a column takes no more than its content needs.
            let count = items.len() as u16;
            let layout = layout.grid().grid_cols_max_content(count).grid_rows(1);
            if is_rtl {
                items.reverse();
                layout.gap_x(spacing).justify_end()
            } else {
                layout.gap_x(spacing)
            }
        } else if is_rtl {
            layout.flex().flex_row_reverse().gap_x(spacing)
        } else {
            layout.flex().flex_row().gap_x(spacing)
        };
        let mut children = self.draw_backdrops(view.id, &linear.backgrounds, inside, cx);
        children.extend(items);
        let mut frame = Frame::column(children);
        frame.layout = layout;
        self.frame(view, slot, frame, cx)
    }

    /// Draws an item of a row that gets no narrower than its longest word. GPUI has such a
    /// least width only for a box that does not cut its content.
    fn draw_down_to_words(
        &mut self,
        item: &LinearItem,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut inside = slot;
        inside.height = slot.height.within_wrapper();
        inside.shrink = Shrink::ToContent;
        inside.align = None;
        let child = self.draw_item(&item.view, inside, item.margin, window, cx)?;
        let mut words = div().flex();
        words.style().align_self = slot.align;
        let words = match slot.height {
            Extent::Points(height) => words
                .h(px(height)
                    + style::points(item.margin.top.max(0.) + item.margin.bottom.max(0.))),
            Extent::Part(part) => words.h(relative(part)),
            Extent::Hug => words,
        };
        Some(words.child(child).into_any_element())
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
        let (axis, way) = if is_vertical {
            (Axis::Vertical, Way::Down)
        } else {
            (Axis::Horizontal, Way::Right)
        };
        self.add_scroll_area(axis, &state);
        let child = self.draw(&scroll.view, content, window, cx);
        let node = view.id;
        let region = ScrollArea::new(part_id(view.id, "scroll"), axis, &state, window, cx)
            .fill_height(inside.height.is_known())
            .rtl(self.is_rtl())
            .bar_width(self.host_style.scrollbar_width)
            .bar_colors(self.host_style.scrollbar_colors)
            .focus_ring(scroll_ring())
            .on_bar(cx.listener(move |this, press, window, cx| {
                this.press_bar(node, *press, window, cx);
            }))
            .wheel_before_fields(true)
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

/// How an item of a linear layout gives way.
fn shrink(slot: Slot, view: &View, is_vertical: bool) -> Shrink {
    let extent = if is_vertical { slot.height } else { slot.width };
    match extent {
        Extent::Points(_) => Shrink::Never,
        Extent::Part(_) => Shrink::First,
        Extent::Hug if is_vertical && can_scroll(view) => Shrink::Second,
        Extent::Hug => Shrink::ToNothing,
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
