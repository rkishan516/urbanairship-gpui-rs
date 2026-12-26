use airship_layout::model::{
    ColumnWidth, Grid, GridColumns, GridConfig, GridItem, GridSpacing, HorizontalPosition,
    ItemConfig, NodeId, PercentHeightBasis, Position, VerticalPosition, View,
};
use airship_layout::scene::SceneEvent;
use gpui::{AnyElement, Context, Window, canvas, point, prelude::*};

use super::rows::{Cell, Part, Row, RowHeight, Rows};
use super::web_tree::is_plain;
use super::{Frame, hugs};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Sides, Slot};

/// The columns that fit into the width of a grid.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Columns {
    count: usize,
    width: f32,
    gap: f32,
}

impl Columns {
    fn new(config: &GridConfig, room: f32, text_scale: f64) -> Self {
        let least_gap = config.column_spacing.least() as f32;
        let (count, widest) = match &config.columns {
            GridColumns::Fixed { count } => (*count as usize, f32::INFINITY),
            GridColumns::Fit {
                max,
                min_width,
                max_width,
            } => {
                let points = |width: ColumnWidth| width.points(text_scale) as f32;
                let narrowest = points(*min_width).max(1.);
                let fitting = (room + least_gap + 0.5) / (narrowest + least_gap);
                let most = max.map_or(usize::MAX, |max| max as usize);
                let widest = max_width.map_or(f32::INFINITY, points);
                ((fitting as usize).min(most), widest.max(narrowest))
            }
        };
        let count = count.clamp(1, 100);
        let gaps = (count - 1) as f32;
        let width = ((room - least_gap * gaps) / count as f32).clamp(0., widest);
        let gap = (room - width * count as f32) / gaps.max(1.);
        Self {
            count,
            width,
            gap: gap.clamp(least_gap, config.column_spacing.most() as f32),
        }
    }

    /// The width of `span` columns and the gaps between them.
    fn span(self, span: usize) -> f32 {
        self.width * span as f32 + self.gap * span.saturating_sub(1) as f32
    }

    /// How far a column is from the first one.
    fn start(self, column: usize) -> f32 {
        (self.width + self.gap) * column as f32
    }
}

/// Where an item goes in its row.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    item: usize,
    column: usize,
    span: usize,
    /// Whether the item names its column.
    is_fixed: bool,
}

/// Fills rows from the start. An item that does not fit, or whose column is
/// taken, begins the next row.
fn pack(items: impl IntoIterator<Item = (usize, ItemConfig)>, columns: usize) -> Vec<Vec<Place>> {
    let mut rows: Vec<Vec<Place>> = Vec::new();
    let mut next = columns;
    for (item, config) in items {
        let span = config.column_span.map_or(1, |it| it as usize);
        let span = span.clamp(1, columns);
        let wanted = config
            .column_start
            .map(|it| (it as usize).min(columns - span));
        let column = wanted.unwrap_or(next);
        let column = if column < next || column + span > columns || rows.is_empty() {
            rows.push(Vec::new());
            wanted.unwrap_or(0)
        } else {
            column
        };
        next = column + span;
        if let Some(row) = rows.last_mut() {
            row.push(Place {
                item,
                column,
                span,
                is_fixed: wanted.is_some(),
            });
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
        let room = match (self.grid_widths.get(view.id), slot.width) {
            (Some(width), _) => width,
            (None, Extent::Points(width)) => width,
            (None, _) => self.state.environment().window.width as f32,
        };
        let columns = Columns::new(&config, room, self.text_scale());
        let shown = self.state.item_order(view.id).into_iter().filter(|index| {
            let item = grid.items.get(*index);
            item.is_some_and(|item| self.state.is_visible(item.view.id))
        });
        let items = shown.map(|index| (index, self.state.item_config(view.id, index)));
        let places = pack(items.collect::<Vec<_>>(), columns.count);

        let inside = self.inside(view, slot);
        let has_height = !hugs(slot.height);
        let position = config.content_position.unwrap_or(Position {
            horizontal: HorizontalPosition::Start,
            vertical: VerticalPosition::Top,
        });
        let down = style::down(position.vertical);
        let width = columns.span(columns.count);
        // A header, at 0, and a footer, at 1, have the round corners of the grid
        // where they reach its edge.
        let edge = |item: &GridItem, at: f32| {
            let is_reached = width + 0.5 >= room && (!has_height || down == at);
            let as_wide = Slot {
                height: Extent::Hug,
                ..inside
            };
            Slot::new(item.size, as_wide).in_corners_of(
                inside,
                0.5,
                if is_reached { at } else { 0.5 },
            )
        };
        let least = GridSpacing::Fixed {
            space: config.row_spacing.least(),
        };

        if is_plain(&self.state, view.id, grid) {
            let mut children = self.draw_backdrops(view.id, &grid.backgrounds, inside, cx);
            children.push(self.measure_grid(view.id, cx));
            for place in places.iter().flatten() {
                let item = &grid.items[place.item];
                let slot = Slot::new(item.size, Slot::FILL);
                children.extend(self.draw_cut_cell(&item.view, slot, window, cx));
            }
            let mut frame = Frame::column(children);
            frame.layout = style::clip(frame.layout);
            return self.frame(view, slot, frame, cx);
        }

        let mut rows = Vec::new();
        if let Some(header) = &grid.header {
            let cell = self.draw_cell(header, edge(header, 0.), (0., width), window, cx);
            rows.extend(cell.map(|cell| Row::of_edge(cell, least)));
        }
        for (index, places) in places.iter().enumerate() {
            let cells = self.draw_row(grid, &config, columns, places, window, cx);
            let has_part = cells.iter().any(|cell| cell.part.is_some());
            let height = match config.cell_aspect_ratio {
                Some(ratio) if ratio > 0. => RowHeight::Given(columns.width / ratio as f32),
                _ if has_part && config.percent_height_basis == PercentHeightBasis::TallestRow => {
                    RowHeight::OfTallestRow
                }
                _ => RowHeight::OfTallestCell,
            };
            rows.push(Row {
                cells,
                height,
                space_above: if index == 0 {
                    least
                } else {
                    config.row_spacing
                },
            });
        }
        if let Some(footer) = &grid.footer {
            let cell = self.draw_cell(footer, edge(footer, 1.), (0., width), window, cx);
            rows.extend(cell.map(|cell| Row::of_edge(cell, least)));
        }
        if let Some(first) = rows.first_mut() {
            first.space_above = GridSpacing::default();
        }

        let mut children = self.draw_backdrops(view.id, &grid.backgrounds, inside, cx);
        children.push(self.measure_grid(view.id, cx));
        let position = point(style::across(position.horizontal, self.is_rtl()), down);
        let rows = Rows {
            rows,
            width,
            position,
            has_height,
        };
        children.push(rows.into_any_element());
        let mut frame = Frame::column(children);
        frame.layout = style::clip(frame.layout);
        self.frame(view, slot, frame, cx)
    }

    fn draw_row(
        &mut self,
        grid: &Grid,
        config: &GridConfig,
        columns: Columns,
        row: &[Place],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Cell> {
        let whole = columns.span(columns.count);
        let filled = row.last().map_or(0, |place| place.column + place.span);
        let position = config
            .partial_row_position
            .filter(|_| !row.iter().any(|place| place.is_fixed))
            .unwrap_or(HorizontalPosition::Start);
        let skipped = (whole - columns.span(filled)) * style::across(position, false);
        let cells = row.iter().filter_map(|place| {
            let item = &grid.items[place.item];
            let width = columns.span(place.span);
            let start = skipped + columns.start(place.column);
            let left = if self.is_rtl() {
                whole - start - width
            } else {
                start
            };
            let slot = Slot::new(item.size, Slot::FILL);
            self.draw_cell(item, slot, (left, width), window, cx)
        });
        cells.collect()
    }

    fn draw_cell(
        &mut self,
        item: &GridItem,
        slot: Slot,
        (left, width): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Cell> {
        let margins = item.margin.top.max(0.) + item.margin.bottom.max(0.);
        let part = match slot.height {
            Extent::Part(share) => Some(Part {
                share,
                margins: margins as f32,
            }),
            _ => None,
        };
        let is_rtl = self.is_rtl();
        let mut inside = slot;
        inside.corners = Sides::without_margin(item.margin, is_rtl).corners(slot.corners);
        Some(Cell {
            content: self.draw_grid_cell(item, inside, width, window, cx)?,
            left,
            width,
            down: style::down(item.position.vertical),
            part,
        })
    }

    /// An element without height that tells the scene how wide the grid is.
    fn measure_grid(&self, node: NodeId, cx: &mut Context<Self>) -> AnyElement {
        let scene = cx.weak_entity();
        canvas(
            move |bounds, window, cx| {
                let width = f32::from(bounds.size.width);
                let is_drawn = |scene: &SceneView| scene.grid_widths.is_drawn(node, width);
                if scene.upgrade().is_none_or(|scene| is_drawn(scene.read(cx))) {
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

    fn columns_of(rows: &[Vec<Place>]) -> Vec<Vec<usize>> {
        rows.iter()
            .map(|row| row.iter().map(|place| place.column).collect())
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
        let items = [at(Some(1), None), at(Some(2), None), at(Some(0), None)];
        let rows = pack(items.into_iter().enumerate(), 3);
        assert_eq!(columns_of(&rows), [vec![1, 2], vec![0]]);
    }

    #[test]
    fn columns_share_the_width() {
        let fixed = config(json!({
            "columns": { "type": "fixed", "count": 3 },
            "column_spacing": { "type": "fixed", "space": 10 },
        }));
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
