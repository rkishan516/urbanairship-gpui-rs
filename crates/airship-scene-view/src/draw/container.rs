use std::sync::Arc;

use airship_layout::model::{
    ButtonContent, Container, ContainerItem, Dimension, Direction, LinearItem, LinearLayout,
    Margin, MediaType, Position, ScrollLayout, Size, VerticalPosition, View, ViewKind,
};
use airship_ui::{FocusRing, Layers, ScrollArea, ScrollState};
use gpui::{
    AlignSelf, Along, AnyElement, Axis, Context, StyleRefinement, Window, div, prelude::*, px,
    relative, rgb,
};

use super::backdrop::{self, Travel, Way};
use super::least::{Least, counts};
use super::nest::Nest;
use super::share_row::{Share, ShareRow};
use super::{Frame, button_content, part_id};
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
        let has_only_parts = container
            .items
            .iter()
            .all(|item| has_part(item.size) || !self.state.is_visible(item.view.id));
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
            let (position, mut margin) = place_of(item, inside);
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
            let across = style::across(position.horizontal, is_rtl);
            let down = style::down(position.vertical);
            let mut slot = Slot::new(item.size, parent);
            if item.size.height == Dimension::Auto
                && inside.height.is_known()
                && self.fills_height(&item.view)
            {
                slot = Slot::new(whole_height(item.size), parent);
                (margin.top, margin.bottom) = (0., 0.);
            }
            let mut slot = slot.in_corners_of(parent, across, down);
            if has_only_parts && is_lesser_part(slot.width) && !inside.width.is_known() {
                slot.width = Extent::Hug;
            }
            if gives_height == Some(item.view.id) && slot.is_whole_width() {
                slot.corners = parent.corners;
            }
            let hugs_height = !slot.height.is_known();
            if hugs_height && !inside.height.is_known() && can_scroll(&item.view) {
                slot.shrink = Shrink::ToRoom;
            } else if hugs_height && gives_way(&item.view) {
                // On the web, content that scrolls takes no more of the window than what is below
                // it leaves, however low the container is.
                slot.shrink = Shrink::UpTo(window.viewport_size().height.into());
            }
            let mut open_edges = style::open_edges(item.size, margin, is_rtl);
            let is_padded = can_pad(slot, margin, is_rtl) && !self.is_outgrown(&item.view, slot);
            let child = if is_padded {
                open_edges = style::less(open_edges, margin, is_rtl);
                let sides = Sides::without_margin(margin, is_rtl);
                let mut inside = slot.with_corners(sides.corners(slot.corners));
                if matches!(slot.height, Extent::Part(_)) {
                    inside = inside.less_high(margin.top + margin.bottom);
                }
                self.draw_in_stack(&item.view, inside, Margin::default(), window, cx)
            } else {
                self.draw_in_stack(&item.view, slot, margin, window, cx)
            };
            let Some(child) = child else { continue };
            let layer = layers.layer(open_edges, !self.is_in_what_is_tapped());
            let mut cell = cell_of(slot, position, margin, follows, is_rtl);
            if hugs_height && inside.height.is_known() {
                // What is too high goes past both edges, wherever it is placed.
                cell = cell.self_center().min_h_full();
            }
            if is_padded {
                cell = style::pad(cell, margin, is_rtl);
            }
            children.push(child.into_layer(layer).within(cell).finish());
        }
        self.frame_of_container(view, slot, children, cx)
    }

    /// Whether `view` is a column of automatic height that takes all of a height that is known.
    /// The Web SDK does so where parts that make a whole share the column with another item, so
    /// that a button below content that scrolls keeps its place.
    fn fills_height(&self, view: &View) -> bool {
        let ViewKind::LinearLayout(column) = &view.kind else {
            return false;
        };
        let shown = column.items.iter();
        let shown = shown.filter(|item| self.state.is_visible(item.view.id));
        let parts = shown.map(|item| match item.size.height {
            Dimension::Percent(part) => Some(part),
            Dimension::Auto | Dimension::Points(_) => None,
        });
        let parts: Vec<_> = parts.collect();
        column.direction == Direction::Vertical
            && parts.contains(&None)
            && parts.iter().flatten().sum::<f64>() >= 100.
    }

    fn frame_of_container(
        &mut self,
        view: &View,
        slot: Slot,
        children: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut frame = Frame::column(children);
        frame.layout = style::clip(if slot.width.is_known() {
            StyleRefinement::default().grid().grid_cols(1).grid_rows(1)
        } else {
            style::one_cell()
        });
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
    ) -> Option<Nest> {
        if !style::has_margin(margin) && !self.is_outgrown(view, slot) {
            return self.draw(view, slot, window, cx).map(Nest::new);
        }
        let mut inside = slot.within_wrapper();
        inside.corners = Sides::without_margin(margin, self.is_rtl()).corners(slot.corners);
        if matches!(slot.height, Extent::Part(_)) {
            inside = inside.less_high(margin.top.max(0.) + margin.bottom.max(0.));
        }
        if slot.shrink != Shrink::Never {
            inside.shrink = slot.shrink;
        }
        let child = self.draw(view, inside, window, cx)?;
        Some(with_margin(child, slot, margin, self.is_rtl()))
    }

    /// Whether the border of `view` alone is larger than its place.
    fn is_outgrown(&self, view: &View, slot: Slot) -> bool {
        let border = self.line(view).and_then(|border| border.stroke_width);
        let border = 2. * border.unwrap_or(0.);
        let is_less = |extent| matches!(extent, Extent::Points(it) if f64::from(it) < border);
        is_less(slot.width) || is_less(slot.height)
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

        let shares_width = shares_width(linear);
        let has_only_parts = shown
            .iter()
            .all(|index| has_part(linear.items[*index].size));
        let is_auto = |size: Size| size.width == Dimension::Auto && size.height == Dimension::Auto;
        // Such a column is no flexbox on the web, so its items do not give way.
        let is_loose = is_vertical
            && !inside.height.is_known()
            && !inside.width.is_known()
            && linear.spacing <= 0.
            && shown.iter().all(|index| {
                let item = &linear.items[*index];
                is_auto(item.size) && !can_scroll(&item.view)
            });
        let last_kept = shown.iter().rposition(|index| {
            let item = &linear.items[*index];
            let is_auto = item.size.width == Dimension::Auto;
            self.least_of_item(&item.view, item.size, item.margin, is_auto) != Least::Nothing
        });
        // On the web the items of such a column get less room than they need, but they do not know.
        let shows_buttons_in_full =
            is_vertical && !inside.height.is_known() && inside.width.is_known();
        let is_full = is_vertical && self.is_full(linear, &shown, inside);
        let most = inside.known_height().filter(|_| is_full);
        // On the web such a row keeps its height, and the column cuts it.
        let is_cut = matches!(slot.shrink, Shrink::UpTo(_));
        let mut items = Vec::new();
        for (place, index) in shown.iter().enumerate() {
            let item = &linear.items[*index];
            let mut slot = Slot::new(size_in(linear, item), inside);
            if is_vertical && is_lesser_part(slot.width) && !inside.width.is_known() {
                if has_only_parts {
                    slot.width = Extent::Hug;
                }
                slot.adds_no_width = !has_only_parts;
            }
            slot.shrink = shrink(slot, &item.view, is_vertical);
            if is_vertical && shown.len() > 1 && matches!(slot.height, Extent::Part(_)) {
                slot.points_high = None;
            }
            let mut boxed = None;
            if is_vertical && !slot.height.is_known() {
                let is_width_auto = item.size.width == Dimension::Auto;
                let least = if inside.counts {
                    self.least(&item.view, is_width_auto)
                } else {
                    self.least_at_top(&item.view, is_width_auto)
                };
                slot.counts = false;
                match least {
                    Least::Points(height) => slot.shrink = Shrink::DownTo(height as f32),
                    Least::Content => {
                        slot.shrink = Shrink::ToContent;
                        slot.counts = true;
                    }
                    Least::Nothing => slot.shrink = most.map_or(slot.shrink, Shrink::UpTo),
                }
                if inside.counts {
                    let is_kept = Some(place) <= last_kept && counts(&item.view, item.size);
                    boxed = match least {
                        Least::Points(height) => Some(height as f32),
                        Least::Nothing if !is_kept => Some(0.),
                        Least::Nothing | Least::Content => None,
                    };
                    slot.counts = boxed.is_none();
                }
                if is_loose {
                    slot.shrink = Shrink::Never;
                }
            }
            let part = match slot.width {
                Extent::Part(part) => Some(part),
                Extent::Points(_) | Extent::Hug => None,
            };
            let mut cell = None;
            if is_vertical {
                let across = |it: Position| style::across(it.horizontal, is_rtl);
                slot.align = item.position.map(across).map(align);
            } else {
                let down = item.position.map(|it| align(style::down(it.vertical)));
                if is_cut || shows_top(item, slot, inside) {
                    cell = Some(high_cell(&mut slot, item.margin, down, shares_width));
                } else {
                    slot.align = down;
                }
            }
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
            let drawn = if let Some(least) = boxed {
                let cell = cell_in_column(&item.view, slot, shows_buttons_in_full);
                let place = (slot, item.margin);
                self.draw_boxed(&item.view, place, least, cell, window, cx)
            } else if keeps_words {
                self.draw_down_to_words(&item.view, slot, item.margin, window, cx)
            } else if matches!(slot.shrink, Shrink::DownTo(_)) && has_padding(&item.view) {
                let cell = cell_in_column(&item.view, slot, shows_buttons_in_full);
                self.draw_with_padding(&item.view, slot, item.margin, cell, window, cx)
            } else {
                self.draw_item(&item.view, slot, item.margin, window, cx)
            };
            let open_edges = style::open_edges(item.size, item.margin, is_rtl);
            items.extend(drawn.map(|drawn| (drawn, open_edges, cell, part)));
        }
        if shares_width && is_rtl {
            items.reverse();
        }

        let has_layers = linear.items.iter().any(|item| {
            can_overlap(item.margin)
                || shows_buttons_in_full && is_label_button(&item.view)
                || self.figure_of(&item.view).is_some()
        });
        let mut layers = Layers::default();
        let resets_cursor = !self.is_in_what_is_tapped();
        let items = items.into_iter().map(|(mut item, open_edges, cell, part)| {
            if has_layers {
                item = item.into_layer(layers.layer(open_edges, resets_cursor));
            }
            if let Some(cell) = cell {
                item = item.within(cell);
            }
            (item.finish(), part)
        });
        let items = items.collect();
        self.frame_of_linear(view, linear, slot, items, cx)
    }

    /// Whether the items that keep their height leave nothing of the column for the others. The Web
    /// SDK then shows the others in full. If the items fit to the pixel, it does so only if none of
    /// `auto` height is among them.
    fn is_full(&self, column: &LinearLayout, shown: &[usize], inside: Slot) -> bool {
        let Some(room) = inside.known_height() else {
            return false;
        };
        let mut has_auto = false;
        let kept = shown.iter().map(|index| {
            let item = &column.items[*index];
            let is_width_auto = item.size.width == Dimension::Auto;
            let least = match item.size.height {
                Dimension::Points(height) => Least::Points(height.max(0.)),
                Dimension::Auto => {
                    let least = self.least_at_top(&item.view, is_width_auto);
                    has_auto |= matches!(least, Least::Points(_));
                    least
                }
                Dimension::Percent(_) => return 0.,
            };
            let margins = item.margin.top + item.margin.bottom;
            match least {
                Least::Points(height) => height + margins,
                Least::Nothing | Least::Content => margins,
            }
        });
        let gaps = column.spacing.max(0.) * shown.len().saturating_sub(1) as f64;
        let kept = kept.sum::<f64>() + gaps;
        let room = f64::from(room);
        kept > room || kept == room && !has_auto
    }

    fn frame_of_linear(
        &mut self,
        view: &View,
        linear: &LinearLayout,
        slot: Slot,
        items: Vec<Share>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_vertical = linear.direction == Direction::Vertical;
        let is_rtl = self.is_rtl();
        let layout = StyleRefinement::default().items_center();
        let spacing = style::points(linear.spacing.max(0.));
        let layout = if is_vertical {
            layout.flex().flex_col().gap_y(spacing)
        } else if shares_width(linear) {
            // Equal shares, of which a column takes no more than its content needs.
            let count = items.len() as u16;
            let layout = layout.grid().grid_cols_max_content(count).grid_rows(1);
            if is_rtl {
                layout.gap_x(spacing).justify_end()
            } else {
                layout.gap_x(spacing)
            }
        } else if is_rtl {
            layout.flex().flex_row_reverse().gap_x(spacing)
        } else {
            layout.flex().flex_row().gap_x(spacing)
        };
        let inside = self.inside(view, slot);
        let mut children = self.draw_backdrops(view.id, &linear.backgrounds, inside, cx);
        let is_flex_row = !is_vertical && !shares_width(linear);
        let has_part = items.iter().any(|(_, part)| part.is_some());
        let layout = if is_flex_row && !slot.width.is_known() && has_part {
            children.push(ShareRow::new(layout.min_h_0(), spacing, items).into_any_element());
            style::one_cell()
        } else {
            let items = items.into_iter().map(|(item, _)| item);
            if is_flex_row && slot.fits_content() {
                let mut row = div().min_w_0().min_h_0().children(items);
                row.style().refine(&layout);
                children.push(row.into_any_element());
                style::one_cell()
            } else {
                children.extend(items);
                layout
            }
        };
        let mut frame = Frame::column(children);
        frame.layout = style::clip(layout);
        self.frame(view, slot, frame, cx)
    }

    /// Draws an item of a stack or a grid. There a label button whose width or height is a part of
    /// the room is laid out as if that was automatic. So it keeps its padding on these sides, and
    /// without a stated height its text is not cut.
    pub(super) fn draw_in_stack(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        margin: Margin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Nest> {
        let [is_part_wide, is_part_high] =
            [slot.width, slot.height].map(|it| matches!(it, Extent::Part(_)));
        if !is_label_button(view) || !is_part_wide && !is_part_high {
            return self.draw_in_place(view, slot, margin, window, cx);
        }
        let mut inside = slot.within_wrapper();
        if is_part_high {
            inside = inside.less_high(margin.top.max(0.) + margin.bottom.max(0.));
            inside.height = Extent::Hug;
        }
        if is_part_wide {
            inside.width = Extent::Hug;
        }
        if !inside.width.is_known() {
            inside.shrink = Shrink::ToWords;
        }
        let cell = match slot.width {
            Extent::Hug => style::one_cell().max_w_full(),
            _ => filled_cell(slot),
        };
        let button = self.draw(view, inside, window, cx)?;
        Some(within_box(button, cell, slot, margin, self.is_rtl()))
    }

    /// Draws an item of a stack or a grid. One of automatic width can be wider than the room: it
    /// gets no narrower than its longest word, and a text without room for a second row stays in one.
    pub(super) fn draw_in_place(
        &mut self,
        view: &Arc<View>,
        mut slot: Slot,
        margin: Margin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Nest> {
        if slot.width.is_known() || slot.shrink == Shrink::ToRoom {
            return self.draw_item(view, slot, margin, window, cx);
        }
        let is_whole = slot.height == Extent::Part(1.);
        if slot.height.is_known() && !is_whole && self.stays_in_one_row(view, slot) {
            slot.shrink = Shrink::PastRoom;
        } else if !slot.height.is_known() && holds_words(view) {
            return self.draw_down_to_words(view, slot, margin, window, cx);
        }
        self.draw_item(view, slot, margin, window, cx)
    }

    /// Whether the content of `view` is as wide as it wants in `slot`, whose height is known.
    fn stays_in_one_row(&self, view: &View, slot: Slot) -> bool {
        let label = match &view.kind {
            ViewKind::ScrollLayout(it) => return it.direction != Direction::Vertical,
            ViewKind::Button(_) if !matches!(slot.height, Extent::Points(_)) => return false,
            ViewKind::Button(it) => match &it.content {
                ButtonContent::Label { label } => label,
                _ => return false,
            },
            _ => view,
        };
        let ViewKind::Label(words) = &label.kind else {
            return false;
        };
        let content = self.state.label(label.id, words);
        let two_rows = 2. * self.row_height(content.appearance) as f32;
        slot.points_high.is_some_and(|height| height < two_rows)
    }

    /// Draws a view that gets no narrower than its longest word. GPUI has such a least width
    /// only for a box that does not cut its content.
    fn draw_down_to_words(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        margin: Margin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Nest> {
        let mut inside = slot;
        inside.height = slot.height.within_wrapper();
        inside.shrink = Shrink::ToWords;
        inside.align = None;
        let child = self.draw_item(view, inside, margin, window, cx)?;
        let mut words = StyleRefinement::default().flex();
        words.align_self = slot.align;
        let words = match slot.height {
            Extent::Points(height) => {
                words.h(px(height) + style::points(margin.top.max(0.) + margin.bottom.max(0.)))
            }
            Extent::Part(part) => words.h(relative(part)),
            Extent::Hug => words,
        };
        Some(child.within(words))
    }

    /// Draws an item of a column that counts for `least` where its own column is in one that is
    /// too low, and for its content elsewhere. Taffy asks for the least height of a column that
    /// wraps by the basis of its items, and for the height by their content.
    fn draw_boxed(
        &mut self,
        view: &Arc<View>,
        (slot, margin): (Slot, Margin),
        least: f32,
        cell: StyleRefinement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Nest> {
        let child = self.draw_item(view, slot.within_wrapper(), margin, window, cx)?;
        let margins = style::points(margin.top.max(0.) + margin.bottom.max(0.));
        let cell = cell.min_h_0().flex_grow(1.).flex_basis(px(least) + margins);
        let column = StyleRefinement::default().flex().flex_col().flex_wrap();
        Some(child.within(cell).within(slot.around(margin).apply(column)))
    }

    /// Draws an item of a column in a box without padding. In flexbox the padding of an item does
    /// not count for how much of the missing room it gives way, but on the web it does here.
    fn draw_with_padding(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        margin: Margin,
        cell: StyleRefinement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Nest> {
        let child = self.draw(view, slot.within_wrapper(), window, cx)?;
        Some(within_box(child, cell, slot, margin, self.is_rtl()))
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
        content.shrink = Shrink::PastRoom;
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
            .focus_ring(inner_ring())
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

/// A box for one view, which is as wide and as high as the box.
fn filled_cell(slot: Slot) -> StyleRefinement {
    if slot.fits_content() {
        return style::one_cell().max_w_full();
    }
    let cell = StyleRefinement::default().grid();
    cell.grid_cols(1).grid_rows(1).w_full()
}

/// Draws `child` in `cell`, a box as large as `slot`, with `margin` around it.
fn within_box(
    child: AnyElement,
    cell: StyleRefinement,
    slot: Slot,
    margin: Margin,
    is_rtl: bool,
) -> Nest {
    if !style::has_margin(margin) {
        return Nest::new(child).within(slot.apply(cell));
    }
    let boxed = Nest::new(child).within(slot.within_wrapper().apply(cell));
    with_margin(boxed.finish(), slot, margin, is_rtl)
}

/// The box for an item of a column that has to give way. A label button that `shows_in_full` starts
/// at the top of its place and lies over what is below.
fn cell_in_column(view: &View, slot: Slot, shows_in_full: bool) -> StyleRefinement {
    let cell = filled_cell(slot);
    if shows_in_full && is_label_button(view) {
        cell.items_start()
    } else {
        cell
    }
}

/// Puts `margin` around a view that is drawn for the inside of `slot`.
fn with_margin(child: AnyElement, slot: Slot, margin: Margin, is_rtl: bool) -> Nest {
    let layout = if slot.fits_content() {
        style::one_cell()
    } else {
        StyleRefinement::default().flex()
    };
    let mut wrapper = slot.around(margin).apply(layout);
    // A view that its border makes larger than its place goes past it on both sides.
    if matches!(slot.width, Extent::Points(_)) {
        wrapper = wrapper.justify_center();
    }
    if matches!(slot.height, Extent::Points(_)) {
        wrapper = wrapper.items_center();
    }
    let wrapper = style::pull(wrapper, slot, margin, is_rtl);
    Nest::new(child).within(style::pad(wrapper, margin, is_rtl))
}

/// Whether the margin of an item can be the padding of its cell. That saves the box that would
/// otherwise carry the margin.
fn can_pad(slot: Slot, margin: Margin, is_rtl: bool) -> bool {
    let Margin {
        top,
        bottom,
        start,
        end,
    } = margin;
    let is_simple = |extent| match extent {
        Extent::Hug => true,
        Extent::Part(part) => part == 1.,
        Extent::Points(_) => !is_rtl,
    };
    [top, bottom, start, end].iter().all(|side| *side >= 0.)
        && is_simple(slot.width)
        && is_simple(slot.height)
}

/// Where a container puts `item`, and the margin that counts there.
///
/// A picture of free height gets the height of a container that has one, on top of
/// its margin, and is in the middle of that. So the margin at the side it is placed
/// at moves it, and the other one goes past the edge of the container.
fn place_of(item: &ContainerItem, inside: Slot) -> (Position, Margin) {
    let (mut position, mut margin) = (item.position, item.margin);
    let is_picture =
        matches!(&item.view.kind, ViewKind::Media(media) if media.media_type == MediaType::Image);
    if is_picture && item.size.height == Dimension::Auto && inside.height.is_known() {
        match position.vertical {
            VerticalPosition::Top => (margin.top, margin.bottom) = (2. * margin.top, 0.),
            VerticalPosition::Bottom => (margin.top, margin.bottom) = (0., 2. * margin.bottom),
            VerticalPosition::Center => {}
        }
        position.vertical = VerticalPosition::Center;
    }
    (position, margin)
}

/// The one cell of the grid that a container is, for one item. One that `follows` takes no part
/// in the size of the cell.
fn cell_of(
    slot: Slot,
    position: Position,
    margin: Margin,
    follows: bool,
    is_rtl: bool,
) -> StyleRefinement {
    let cell = StyleRefinement::default().flex();
    let cell = style::place(cell, position, is_rtl);
    let cell = if follows {
        cell.absolute().inset_0()
    } else {
        cell.col_start(1).row_start(1).min_w_0().min_h_0()
    };
    match slot.width {
        // A child that is too wide shows its start, wherever it is placed.
        Extent::Points(width) if !is_rtl => {
            cell.min_w(px(width) + style::points(margin.start + margin.end))
        }
        _ => cell,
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

/// Whether an item that is too high for its `row` shows its top wherever it is placed. On the web a
/// text or a button is no higher than a row of stated height, and what is in it starts at its top.
/// The same holds for what is not placed in a row of automatic size that a column makes lower, and
/// for a text that takes a part of a row of automatic height. The others are in the middle of the
/// row, or where they are placed.
fn shows_top(item: &LinearItem, slot: Slot, row: Slot) -> bool {
    if slot.height.is_known() {
        return false;
    }
    let is_part = matches!(slot.width, Extent::Part(_));
    if row.height.is_known() {
        return !is_part || !matches!(item.view.kind, ViewKind::LinearLayout(_));
    }
    let is_text = is_part && !is_label_button(&item.view);
    item.position.is_none() && (!row.width.is_known() || is_text)
}

/// Takes the width of an item in a row over into a cell that is as high as the row. Its one line
/// is as high as the item if that is higher, so one that is too high shows its top, wherever it
/// is placed.
fn high_cell(
    slot: &mut Slot,
    margin: Margin,
    down: Option<AlignSelf>,
    shares_width: bool,
) -> StyleRefinement {
    let cell = StyleRefinement::default().grid().grid_rows_min_content(1);
    let mut cell = match slot.width {
        Extent::Part(_) => {
            let mut around = slot.around(margin);
            around.height = Extent::Hug;
            slot.width = slot.width.within_wrapper();
            slot.shrink = Shrink::ToContent;
            around.apply(cell.grid_cols(1))
        }
        Extent::Points(_) => cell.grid_cols(1).flex_none(),
        Extent::Hug if shares_width => cell.grid_cols(1),
        Extent::Hug => cell.grid_cols_min_content(1),
    };
    cell.align_self = Some(AlignSelf::Stretch);
    cell.align_items = Some(down.unwrap_or(AlignSelf::Center));
    cell
}

fn align(at: f32) -> AlignSelf {
    match at {
        0. => AlignSelf::FlexStart,
        1. => AlignSelf::FlexEnd,
        _ => AlignSelf::Center,
    }
}

/// Whether the items of `linear` are columns beside each other that each want the same width.
fn shares_width(linear: &LinearLayout) -> bool {
    linear.direction != Direction::Vertical
        && !linear.items.is_empty()
        && linear
            .items
            .iter()
            .all(|item| size_in(linear, item).width == Dimension::Auto)
}

/// The size of an item of `linear`. A grid in a row has no width of its own: it takes what the
/// others leave.
fn size_in(linear: &LinearLayout, item: &LinearItem) -> Size {
    let is_grid = matches!(item.view.kind, ViewKind::Grid(_));
    let mut size = item.size;
    if linear.direction != Direction::Vertical && is_grid && size.width == Dimension::Auto {
        size.width = Dimension::Percent(100.);
    }
    size
}

fn whole_height(size: Size) -> Size {
    Size {
        height: Dimension::Percent(100.),
        ..size
    }
}

fn is_label_button(view: &View) -> bool {
    matches!(button_content(view), Some(ButtonContent::Label { .. }))
}

/// Whether `view` has a padding of its own above and below its content.
fn has_padding(view: &View) -> bool {
    is_label_button(view) || matches!(view.kind, ViewKind::TextInput(_) | ViewKind::Dropdown(_))
}

fn is_text(view: &View) -> bool {
    matches!(view.kind, ViewKind::Label(_)) || is_label_button(view)
}

/// Whether `view` can have a word or a box in it that makes it wider than its place.
fn holds_words(view: &View) -> bool {
    use ViewKind::{Container, LinearLayout, ScrollLayout};
    is_text(view) || matches!(view.kind, Container(_) | LinearLayout(_) | ScrollLayout(_))
}

/// Whether an item of this size is as wide as a part of its parent. Where all items of a column
/// or a stack of free width are, they are as wide as their content.
fn has_part(size: Size) -> bool {
    matches!(size.width, Dimension::Percent(_))
}

fn is_lesser_part(width: Extent) -> bool {
    matches!(width, Extent::Part(part) if part < 1.)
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

/// Whether a scroll layout in a `view` of automatic height gets its own height from its content.
fn gives_way(view: &View) -> bool {
    let is_auto = |size: Size| size.height == Dimension::Auto;
    match &view.kind {
        ViewKind::ScrollLayout(scroll) => scroll.direction == Direction::Vertical,
        ViewKind::LinearLayout(linear) => {
            let mut items = linear.items.iter();
            items.any(|item| is_auto(item.size) && gives_way(&item.view))
        }
        ViewKind::Container(container) => {
            let mut items = container.items.iter();
            items.any(|item| is_auto(item.size) && gives_way(&item.view))
        }
        _ => false,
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
