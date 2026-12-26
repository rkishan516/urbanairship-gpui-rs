//! The rows of a grid.

use airship_layout::model::GridSpacing;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Point, Style, Window, point, px, relative, size,
};

/// Rows below each other. Flexbox cannot lay them out, because a cell can take a
/// part of the height of its row, and that height follows from the other cells.
pub(super) struct Rows {
    pub rows: Vec<Row>,
    pub width: f32,
    /// Where the rows go when they are smaller than the whole, from 0 at the
    /// top left to 1.
    pub position: Point<f32>,
    /// Whether the height is given, instead of following from the rows.
    pub has_height: bool,
}

pub(super) struct Row {
    pub cells: Vec<Cell>,
    pub height: RowHeight,
    pub space_above: GridSpacing,
}

impl Row {
    /// A header or a footer.
    pub fn of_edge(cell: Cell, space_above: GridSpacing) -> Self {
        Self {
            cells: vec![cell],
            height: RowHeight::OfTallestCell,
            space_above,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum RowHeight {
    Given(f32),
    OfTallestCell,
    /// That of the tallest cell in all rows with this height.
    OfTallestRow,
}

pub(super) struct Cell {
    pub content: AnyElement,
    /// From the left of the rows.
    pub left: f32,
    pub width: f32,
    /// Where the content goes when it is lower than the row, from 0 at the top
    /// to 1.
    pub down: f32,
    /// Absent makes the content as high as it needs to be.
    pub part: Option<Part>,
}

/// The part of a row's height that a cell takes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Part {
    pub share: f32,
    /// The margins above and below, which come on top of the share.
    pub margins: f32,
}

/// What a share of the height is a share of.
#[derive(Debug, Clone, Copy, Default)]
struct Basis {
    height: f32,
    /// Whether something else than such shares says how high the row is.
    is_known: bool,
}

/// How high a row turned out, and the cells in it.
pub(super) struct Measured {
    height: f32,
    cells: Vec<f32>,
}

impl Basis {
    fn with(self, other: Self) -> Self {
        Self {
            height: self.height.max(other.height),
            is_known: self.is_known || other.is_known,
        }
    }
}

impl Part {
    fn height(self, row: Basis, content: f32) -> f32 {
        if !row.is_known && self.share < 1. {
            return content;
        }
        let height = self.share * row.height + self.margins;
        height.max(content).min(row.height)
    }
}

impl Cell {
    /// Returns how high the content is in this much room.
    fn lay_out(&mut self, room: AvailableSpace, window: &mut Window, cx: &mut App) -> f32 {
        let room = size(AvailableSpace::Definite(px(self.width)), room);
        self.content.layout_as_root(room, window, cx).height.into()
    }
}

/// How high the cells of a row are for themselves.
///
/// A grid in a cell is laid out from within this, so it keeps the stack low: no iterator is
/// around the call.
fn natural_heights(row: &mut Row, window: &mut Window, cx: &mut App) -> Vec<f32> {
    let mut heights = Vec::new();
    for cell in &mut row.cells {
        heights.push(cell.lay_out(AvailableSpace::MinContent, window, cx));
    }
    heights
}

impl Rows {
    fn lay_out(&mut self, window: &mut Window, cx: &mut App) -> Vec<Measured> {
        let mut natural = Vec::new();
        for row in &mut self.rows {
            natural.push(natural_heights(row, window, cx));
        }
        self.settle(natural, window, cx)
    }

    /// Gives the rows and the cells their heights. `natural` are those of the cells.
    fn settle(
        &mut self,
        natural: Vec<Vec<f32>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Measured> {
        let mut tallest_row = Basis::default();
        let mut rows = Vec::new();
        for (row, cells) in self.rows.iter().zip(natural) {
            let basis = Basis {
                height: cells.iter().copied().fold(0., f32::max),
                is_known: row.cells.iter().any(|cell| cell.part.is_none()),
            };
            if row.height == RowHeight::OfTallestRow {
                tallest_row = tallest_row.with(basis);
            }
            rows.push((basis, cells));
        }
        let rows = self.rows.iter_mut().zip(rows);
        rows.map(|(row, (basis, natural))| {
            let basis = match row.height {
                RowHeight::Given(height) => Basis {
                    height,
                    is_known: true,
                },
                RowHeight::OfTallestCell => basis,
                RowHeight::OfTallestRow => tallest_row,
            };
            let cells = row.cells.iter_mut().zip(natural).map(|(cell, natural)| {
                let Some(part) = cell.part else {
                    return natural;
                };
                let height = px(part.height(basis, natural));
                cell.lay_out(AvailableSpace::Definite(height), window, cx)
            });
            Measured {
                cells: cells.collect(),
                height: basis.height,
            }
        })
        .collect()
    }

    /// The space above each row. `room` is what they have together.
    fn spaces(&self, room: f32) -> Vec<f32> {
        let spacings = self.rows.iter().map(|row| row.space_above);
        let least: f32 = spacings.clone().map(|it| it.least() as f32).sum();
        let growing = spacings.clone().filter(|it| it.most() > it.least()).count();
        let more = (room - least) / growing.max(1) as f32;
        spacings
            .map(|it| (it.least() as f32 + more).clamp(it.least() as f32, it.most() as f32))
            .collect()
    }
}

/// The height of the rows without the space between them.
fn together(rows: &[Measured]) -> f32 {
    rows.iter().map(|row| row.height).sum()
}

/// What shows of a cell at `bounds`: a shadow or a switch goes no further than its edge. Like a
/// browser it cuts between two pixels.
pub(super) fn mask_of(bounds: Bounds<Pixels>, scale: f32) -> ContentMask<Pixels> {
    let round = |at: Point<Pixels>| at.map(|it| px((f32::from(it) * scale).round() / scale));
    let bounds = Bounds::from_corners(round(bounds.origin), round(bounds.bottom_right()));
    // GPUI rounds a mask outwards, also the last digits of a whole pixel.
    let bounds = bounds.inset(px(0.01));
    ContentMask { bounds }
}

impl Element for Rows {
    type RequestLayoutState = Vec<Measured>;
    /// What shows of each cell, from the first one of the first row.
    type PrepaintState = Vec<ContentMask<Pixels>>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Vec<Measured>) {
        let measured = self.lay_out(window, cx);
        let height = together(&measured) + self.spaces(0.).iter().sum::<f32>();
        let mut style = Style {
            size: size(relative(1.).into(), px(height).into()),
            ..Style::default()
        };
        if self.has_height {
            style.flex_grow = 1.;
            style.min_size.height = px(0.).into();
        } else {
            style.flex_shrink = 0.;
        }
        (window.request_layout(style, None, cx), measured)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        measured: &mut Vec<Measured>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<ContentMask<Pixels>> {
        let scale = window.scale_factor();
        let mut masks = Vec::new();
        let left = (f32::from(bounds.size.width) - self.width) * self.position.x;
        let room = f32::from(bounds.size.height) - together(measured);
        let spaces = self.spaces(room);
        let mut top = (room - spaces.iter().sum::<f32>()) * self.position.y;
        for ((row, measured), space) in self.rows.iter_mut().zip(measured).zip(spaces) {
            top += space;
            for (cell, height) in row.cells.iter_mut().zip(&measured.cells) {
                let down = top + (measured.height - height) * cell.down;
                let at = |down: f32| bounds.origin + point(px(left + cell.left), px(down));
                let room = size(px(cell.width), px(measured.height));
                let mask = mask_of(Bounds::new(at(top), room), scale);
                window.with_content_mask(Some(mask), |window| {
                    cell.content.prepaint_at(at(down), window, cx);
                });
                masks.push(mask);
            }
            top += measured.height;
        }
        masks
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Vec<Measured>,
        masks: &mut Vec<ContentMask<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let cells = self.rows.iter_mut().flat_map(|row| &mut row.cells);
        for (cell, mask) in cells.zip(masks) {
            window.with_content_mask(Some(*mask), |window| {
                cell.content.paint(window, cx);
            });
        }
    }
}
