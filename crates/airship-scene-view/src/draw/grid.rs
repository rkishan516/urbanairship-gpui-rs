use std::collections::HashMap;

use airship_layout::model::{
    Grid, GridColumns, GridConfig, HorizontalPosition, ItemConfig, NodeId, PercentHeightBasis,
    RowSpacing, VerticalPosition, View,
};
use airship_layout::scene::SceneEvent;
use gpui::{AnyElement, Context, Div, Window, canvas, div, prelude::*, px};

use super::{Frame, hugs};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Slot};

/// How wide each grid was drawn last.
pub(crate) type GridWidths = HashMap<NodeId, f32>;

/// The columns that fit into the width of a grid.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Columns {
    count: usize,
    width: f32,
    gap: f32,
}

impl Columns {
    fn new(config: &GridConfig, room: f32, text_scale: f64) -> Self {
        let gap = config.column_spacing.max(0.) as f32;
        let (count, widest) = match &config.columns {
            GridColumns::Fixed { count } => (*count as usize, None),
            GridColumns::Fit {
                max,
                min_width,
                max_width,
            } => {
                let least = min_width.points(text_scale).max(1.) as f32;
                let fitting = ((room + gap) / (least + gap)).floor().max(1.) as usize;
                let most = max.map_or(usize::MAX, |max| max as usize);
                let widest = max_width.as_ref().map(|it| it.points(text_scale) as f32);
                (fitting.min(most), widest)
            }
        };
        let count = count.clamp(1, 100);
        let width = ((room - gap * (count - 1) as f32) / count as f32).max(0.);
        Self {
            count,
            width: widest.map_or(width, |widest| width.min(widest.max(1.))),
            gap,
        }
    }

    /// The width of `span` columns and the gaps between them.
    fn span(self, span: usize) -> f32 {
        self.width * span as f32 + self.gap * span.saturating_sub(1) as f32
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
    item: usize,
    /// The first column, counted from 0.
    column: usize,
    span: usize,
}

/// Fills rows from the start. An item that does not fit, or whose column is
/// taken, begins the next row.
fn pack(items: impl IntoIterator<Item = (usize, ItemConfig)>, columns: usize) -> Vec<Vec<Cell>> {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut next = columns;
    for (item, config) in items {
        let span = config.column_span.map_or(1, |it| it as usize);
        let span = span.clamp(1, columns);
        let wanted = config
            .column_start
            .map(|it| (it as usize).saturating_sub(1).min(columns - span));
        let column = wanted.unwrap_or(next);
        let column = if column < next || column + span > columns || rows.is_empty() {
            rows.push(Vec::new());
            wanted.unwrap_or(0)
        } else {
            column
        };
        next = column + span;
        if let Some(row) = rows.last_mut() {
            row.push(Cell { item, column, span });
        }
    }
    rows
}

impl SceneView {
    pub(super) fn draw_grid(
        &mut self,
        view: &View,
        grid: &Grid,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The columns follow the width, so the width cannot follow the columns.
        let slot = match slot.width {
            Extent::Hug => Slot {
                width: Extent::Part(1.),
                ..slot
            },
            _ => slot,
        };
        let config = self
            .state
            .grid_config(view.id)
            .unwrap_or(&grid.config)
            .clone();
        let room = match (self.grid_widths.get(&view.id), slot.width) {
            (Some(width), _) => *width,
            (None, Extent::Points(width)) => width,
            (None, _) => self.state.environment().window.width as f32,
        };
        let columns = Columns::new(&config, room, self.text_scale());
        let shown = self.state.item_order(view.id).into_iter().filter(|index| {
            let item = grid.items.get(*index);
            item.is_some_and(|item| self.state.is_visible(item.view.id))
        });
        let items = shown.map(|index| (index, self.state.item_config(view.id, index)));
        let rows = pack(items.collect::<Vec<_>>(), columns.count);

        let inside = self.inside(view, slot);
        let mut children = self.draw_backdrops(view.id, &grid.backgrounds, inside, cx);
        children.push(self.measure_grid(view.id, cx));
        if let Some(header) = &grid.header {
            let slot = Slot::new(header.size, inside).in_corners_of(inside, 0.5, 0.);
            children.extend(self.draw_item(&header.view, slot, header.margin, window, cx));
        }
        let mut drawn = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let is_last = index + 1 == rows.len();
            let row = self.draw_row(grid, &config, columns, (row, is_last), window, cx);
            drawn.push(row);
        }
        children.push(arrange(&config, drawn, !hugs(slot.height)));
        if let Some(footer) = &grid.footer {
            let slot = Slot::new(footer.size, inside).in_corners_of(inside, 0.5, 1.);
            children.extend(self.draw_item(&footer.view, slot, footer.margin, window, cx));
        }
        self.frame(view, slot, Frame::column(children), cx)
    }

    fn draw_row(
        &mut self,
        grid: &Grid,
        config: &GridConfig,
        columns: Columns,
        (row, is_last): (&[Cell], bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_rtl = self.is_rtl();
        let filled = row.last().map_or(0, |cell| cell.column + cell.span);
        let is_partial = is_last && filled < columns.count;
        let position = config
            .partial_row_position
            .filter(|_| is_partial)
            .unwrap_or(HorizontalPosition::Start);
        let mut line = div()
            .flex()
            .w_full()
            .when(is_rtl, |line| line.flex_row_reverse())
            .gap_x(px(columns.gap))
            .map(|line| match position {
                HorizontalPosition::Start => line.justify_start(),
                HorizontalPosition::Center => line.justify_center(),
                HorizontalPosition::End => line.justify_end(),
            });
        let mut next = 0;
        for cell in row {
            if cell.column > next {
                let skipped = columns.span(cell.column - next);
                line = line.child(div().flex_none().w(px(skipped)));
            }
            next = cell.column + cell.span;
            let item = &grid.items[cell.item];
            let slot = Slot::new(item.size, Slot::FILL);
            let content = self.draw_item(&item.view, slot, item.margin, window, cx);
            let ratio = config.cell_aspect_ratio.filter(|ratio| *ratio > 0.);
            line = line.child(
                style::place(div().flex(), item.position, is_rtl)
                    .flex_none()
                    .w(px(columns.span(cell.span)))
                    .when_some(ratio, |cell, ratio| {
                        cell.h(px(columns.width / ratio as f32))
                    })
                    .children(content),
            );
        }
        line
    }

    /// An element without height that tells the scene how wide the grid is.
    fn measure_grid(&self, node: NodeId, cx: &mut Context<Self>) -> AnyElement {
        let scene = cx.weak_entity();
        let known = self.grid_widths.get(&node).copied();
        canvas(
            move |bounds, window, cx| {
                let width = f32::from(bounds.size.width);
                if known.is_some_and(|known| (known - width).abs() < 0.5) {
                    return;
                }
                window.defer(cx, move |window, cx| {
                    scene
                        .update(cx, |scene, cx| {
                            scene.grid_widths.insert(node, width);
                            let event = SceneEvent::GridResized {
                                grid: node,
                                width: width.into(),
                            };
                            scene.apply(event, window, cx);
                        })
                        .ok();
                });
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h_0()
        .flex_none()
        .into_any_element()
    }
}

/// Puts the rows below each other.
fn arrange(config: &GridConfig, rows: Vec<Div>, has_height: bool) -> AnyElement {
    let count = rows.len();
    let area = div()
        .w_full()
        .when(has_height, |area| area.flex_1().min_h_0());
    let (least, most) = match config.row_spacing {
        None => (0., None),
        Some(RowSpacing::Fixed { space }) => (space, None),
        Some(RowSpacing::Spread {
            min_space,
            max_space,
        }) => (min_space, Some(max_space)),
    };
    let least = style::points(least.max(0.));
    if config.percent_height_basis == PercentHeightBasis::TallestRow && count > 0 {
        return area
            .grid()
            .grid_cols(1)
            .grid_rows(count as u16)
            .gap_y(least)
            .children(rows)
            .into_any_element();
    }
    let area = area.flex().flex_col();
    let area = match config.content_position {
        Some(VerticalPosition::Center) => area.justify_center(),
        Some(VerticalPosition::Bottom) => area.justify_end(),
        Some(VerticalPosition::Top) | None => area.justify_start(),
    };
    let Some(most) = most else {
        return area.gap_y(least).children(rows).into_any_element();
    };
    let mut children = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            let space = div()
                .flex_1()
                .min_h(least)
                .when_some(most, |space, most| space.max_h(style::points(most)));
            children.push(space);
        }
        children.push(row);
    }
    area.children(children).into_any_element()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn config(value: serde_json::Value) -> GridConfig {
        serde_json::from_value(value).expect("a grid config")
    }

    fn at(column_start: Option<u32>, column_span: Option<u32>) -> ItemConfig {
        ItemConfig {
            order: None,
            column_span,
            column_start,
        }
    }

    fn columns_of(rows: &[Vec<Cell>]) -> Vec<Vec<usize>> {
        rows.iter()
            .map(|row| row.iter().map(|cell| cell.column).collect())
            .collect()
    }

    #[test]
    fn items_fill_rows_and_wide_items_move_on() {
        let items = [at(None, None), at(None, Some(2)), at(None, Some(9))];
        let rows = pack(items.into_iter().enumerate(), 2);
        assert_eq!(columns_of(&rows), [vec![0], vec![0], vec![0]]);
        assert_eq!(rows[2][0].span, 2);
    }

    #[test]
    fn a_column_that_is_taken_begins_a_row() {
        let items = [at(Some(2), None), at(Some(3), None), at(Some(1), None)];
        let rows = pack(items.into_iter().enumerate(), 3);
        assert_eq!(columns_of(&rows), [vec![1, 2], vec![0]]);
    }

    #[test]
    fn columns_share_the_width() {
        let fixed =
            config(json!({ "columns": { "type": "fixed", "count": 3 }, "column_spacing": 10 }));
        let columns = Columns::new(&fixed, 320., 1.);
        assert_eq!((columns.count, columns.width), (3, 100.));
        assert_eq!(columns.span(2), 210.);
    }

    #[test]
    fn a_tiny_width_still_has_one_column() {
        let fit = config(json!({ "columns": {
            "type": "fit", "max": 4, "min_width": { "type": "fixed", "size": 100 }
        } }));
        assert_eq!(Columns::new(&fit, 10., 1.).count, 1);
        assert_eq!(Columns::new(&fit, 250., 1.).count, 2);
        assert_eq!(Columns::new(&fit, 5000., 1.).count, 4);
    }
}
