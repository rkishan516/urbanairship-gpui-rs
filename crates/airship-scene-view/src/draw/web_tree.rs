//! The boxes that the Web SDK makes of a scene, for [`css`](super::css).

use std::collections::HashMap;

use airship_layout::model::{
    ButtonContent, ButtonImage, Container, Dimension, Direction, Grid, GridColumns, GridItem,
    GridSpacing, HorizontalPosition, LinearItem, LinearLayout, Margin, MediaType, NodeId, Position,
    ScrollLayout, Size, TextInputType, ToggleStyle, VerticalPosition, View, ViewKind,
};
use airship_layout::scene::SceneState;

use crate::style;

use super::css::{Align, Kind, Layout, Length, Measure, Place, Sides, Tree, Wish};

/// The room of a label button around its words, where a side follows from them.
const PADDING: f32 = 12.;
/// How much faster than the rest a part of the box around shrinks.
const SHRINKS_FIRST: f32 = 1e6;
/// How often the web's script looks at the parts and the least sizes that it set.
const PASSES: usize = 2;
/// How often at most it looks at the room below a scroll layout. What is in the middle moves
/// half as far each time, so this is enough for a layout of thousands of points.
const WINDOW_PASSES: usize = 16;

/// What the scene and the app say about every layout.
#[derive(Debug, Clone, Copy)]
pub struct Ways {
    pub is_rtl: bool,
    /// How wide a scroll bar is.
    pub bar: f32,
    /// How many pixels of the screen are one of the layout.
    pub scale: f32,
}

/// What a view is told about its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Told {
    pub width: Dimension,
    pub height: Dimension,
    /// The width that the layout states for it, which it is not always told.
    pub stated_width: Dimension,
    pub stated_height: Dimension,
    /// Whether the view around has a stated width.
    pub has_wide_parent: bool,
    /// Whether the width of the view around is known. A part of an unknown width is not.
    pub is_width_around_known: bool,
    /// Whether the height of the view around is known.
    pub has_high_parent: bool,
    /// Whether it can be as high as it likes, in a scroll layout.
    pub is_scrolled: bool,
    pub is_scroll_content: bool,
    /// Whether it is an item of a linear layout.
    pub is_linear_item: bool,
    /// Whether there is a linear layout anywhere around it.
    pub is_in_linear: bool,
    /// Whether it follows others in a column that is no flex box, where no row of words is held.
    pub is_in_block: bool,
    /// Whether it is a part of a row of automatic width that has items of other widths too.
    pub is_scripted_part: bool,
    /// Whether it is an item of a container, however many buttons are between them.
    pub is_container_item: bool,
}

impl Told {
    pub fn root(width: Dimension, height: Dimension) -> Self {
        Self {
            width,
            height,
            stated_width: width,
            stated_height: height,
            has_wide_parent: true,
            is_width_around_known: true,
            has_high_parent: height != Dimension::Auto,
            is_scrolled: false,
            is_scroll_content: false,
            is_linear_item: false,
            is_in_linear: false,
            is_in_block: false,
            is_scripted_part: false,
            is_container_item: false,
        }
    }
}

/// A size that the web's script sets after it saw the first layout.
#[derive(Debug, Clone)]
enum Script {
    /// The parts of a box of free size are parts of what the rest leaves.
    Parts {
        around: usize,
        axis: Direction,
        /// The items with their part, or without one.
        items: Vec<(usize, Option<f32>)>,
        gap: f32,
    },
    /// These parts of the width that a column has from the rest of its items.
    PartsOfColumn {
        column: usize,
        parts: Vec<(usize, f32)>,
        rest: Vec<usize>,
    },
    /// As wide as what is in this box.
    WidthOf { grid: usize, around: usize },
    /// No wider than their columns, if there is room for columns.
    Cells {
        grid: usize,
        count: usize,
        /// The items with a width in points, and that width.
        items: Vec<(usize, f32)>,
    },
    /// No higher than what the window leaves.
    Window { scroll: usize, below: Vec<Below> },
    /// The least heights of the items of a column.
    Least {
        column: usize,
        items: Vec<Keep>,
        gap: f32,
    },
}

/// A box in a column, and what comes after it.
#[derive(Debug, Clone, Copy)]
struct Below {
    column: usize,
    after: usize,
}

/// What an item keeps in a column that is too low.
#[derive(Debug, Clone)]
struct Keep {
    item: usize,
    least: Least,
    margin: f32,
    is_auto: bool,
}

/// How low a view gets.
#[derive(Debug, Clone)]
enum Least {
    /// As low as the room makes it.
    Any,
    Points(f32),
    /// As much as its content wants, less this.
    Content {
        id: usize,
        less: f32,
    },
    /// The highest of these.
    Most(Vec<Least>),
    /// Everything above the last one that keeps a height, and that.
    Sum {
        items: Vec<(Least, Least, f32)>,
        gap: f32,
    },
    /// With a border or a margin around it.
    Within(Box<Least>, f32),
}

impl Least {
    fn height(&self, tree: &mut Tree, places: &[Place], measure: &mut dyn Measure) -> Option<f32> {
        match self {
            Self::Any => None,
            Self::Points(height) => Some(*height),
            Self::Content { id, less } => {
                let height = tree.height(*id, places[*id].width, measure);
                Some((height - less).round())
            }
            Self::Most(all) => {
                let heights = all.iter().filter_map(|it| it.height(tree, places, measure));
                heights.reduce(f32::max)
            }
            Self::Sum { items, gap } => {
                let leasts: Vec<_> = items
                    .iter()
                    .map(|(least, ..)| least.height(tree, places, measure))
                    .collect();
                let last = leasts.iter().rposition(Option::is_some)?;
                let mut sum = gap * items.len().saturating_sub(1) as f32;
                for (index, ((_, content, margin), least)) in items.iter().zip(leasts).enumerate() {
                    let content = if index < last {
                        content.height(tree, places, measure)
                    } else {
                        None
                    };
                    sum += least.into_iter().chain(content).fold(0., f32::max) + margin;
                }
                Some(sum)
            }
            Self::Within(inner, edges) => inner
                .height(tree, places, measure)
                .map(|height| height + edges),
        }
    }
}

/// Something in the tree that measures itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Leaf {
    pub node: NodeId,
    pub told: Told,
    /// For a drawing, how wide it is for each pixel of its height.
    pub drawing: Option<f32>,
    /// A browser lets a field that is as wide as the box around it shrink to nothing.
    pub is_field: bool,
    /// Words are as high in a wider room as in one that they just fit.
    pub is_words: bool,
}

#[derive(Default)]
pub struct WebTree {
    pub tree: Tree,
    pub root: usize,
    /// The box with the look of each view.
    pub boxes: HashMap<NodeId, usize>,
    /// The box that cuts each view in a cell of a grid.
    pub cells: HashMap<NodeId, usize>,
    pub leaves: HashMap<usize, Leaf>,
    /// The box around each button with words.
    pub outers: HashMap<usize, usize>,
    /// Whether a view is in a line, so that it counts where the letters in it stand.
    pub has_lines: bool,
    scripts: Vec<Script>,
}

impl WebTree {
    pub fn new(state: &SceneState, view: &View, told: Told, ways: Ways) -> Self {
        Self::build(state, ways, |builder| builder.view(view, told))
    }

    /// The tree of one cell of a grid whose rows are laid out elsewhere. A part of the height is
    /// one of the row, and the cell is as high as that already.
    pub fn of_cell(state: &SceneState, item: &GridItem, column: f32, ways: Ways) -> Self {
        let mut own = Item::of(item);
        if column <= 0. && matches!(own.size.width, Dimension::Points(_)) {
            own.size.width = Dimension::Points(0.);
        }
        if matches!(own.size.height, Dimension::Percent(_)) {
            own.size.height = Dimension::Percent(100.);
        }
        let whole = Dimension::Percent(100.);
        Self::build(state, ways, |builder| {
            let cell = builder.cell(own, Told::root(whole, whole), true);
            let around = builder.add(stack(true), vec![cell]);
            if let Dimension::Points(width) = own.size.width {
                builder.web.scripts.push(Script::Cells {
                    grid: around,
                    count: 1,
                    items: vec![(cell, within_reach(width))],
                });
            }
            around
        })
    }

    fn build<'a>(
        state: &'a SceneState,
        ways: Ways,
        content: impl FnOnce(&mut Builder<'a>) -> usize,
    ) -> Self {
        let mut builder = Builder {
            state,
            ways,
            web: Self::default(),
            columns: Vec::new(),
            grids: Vec::new(),
            is_across: false,
        };
        let content = content(&mut builder);
        let layout = Layout {
            width: Length::Part(1.),
            ..Layout::default()
        };
        for Pending { scroll, below } in std::mem::take(&mut builder.columns) {
            builder.web.scripts.push(Script::Window { scroll, below });
        }
        let root = builder.add(layout, vec![content]);
        builder.know_width(root, 0);
        builder.web.root = root;
        builder.web.tree.is_rtl = ways.is_rtl;
        builder.web
    }

    /// How wide the content wants to be.
    pub fn width(&mut self, measure: &mut dyn Measure) -> f32 {
        self.start(measure);
        self.tree.wish(self.root, Wish::Most, measure)
    }

    fn start(&mut self, measure: &mut dyn Measure) {
        for script in &self.scripts {
            script.start(&mut self.tree, measure);
        }
    }

    /// Where the boxes are in a room of this size, if the layout can be `high` in a window that is
    /// `window` high.
    pub fn solve(
        &mut self,
        (width, height): (f32, Option<f32>),
        (high, window): (f32, f32),
        measure: &mut dyn Measure,
    ) -> Vec<Place> {
        let is_part = |script: &&Script| matches!(script, Script::PartsOfColumn { .. });
        self.start(measure);
        let mut places = self.tree.solve(self.root, width, height, measure);
        // The other scripts must not measure what is in a part before it has its width.
        for _ in 0..PASSES {
            let mut has_changed = false;
            for script in self.scripts.iter().filter(is_part) {
                has_changed |= script.run(&mut self.tree, &places, (high, window), measure);
            }
            if !has_changed {
                break;
            }
            places = self.tree.solve(self.root, width, height, measure);
        }
        for pass in 0..WINDOW_PASSES {
            let mut has_changed = false;
            for script in &self.scripts {
                if pass >= PASSES && !matches!(script, Script::Window { .. }) {
                    continue;
                }
                has_changed |= script.run(&mut self.tree, &places, (high, window), measure);
            }
            if !has_changed {
                break;
            }
            places = self.tree.solve(self.root, width, height, measure);
        }
        places
    }
}

/// Sets a length, and says whether it was another one.
fn set(length: &mut Length, new: Length) -> bool {
    let is_new = match (*length, new) {
        (Length::Points(old), Length::Points(new)) => (old - new).abs() > 0.01,
        (old, new) => old != new,
    };
    if is_new {
        *length = new;
    }
    is_new
}

impl Script {
    /// The web starts with wide parts and makes them narrower until the column rests. From
    /// nothing, they come to the same width at once. Where the rest has no width, it takes them
    /// for something that it has not measured, and they stay parts for the browser.
    fn start(&self, tree: &mut Tree, measure: &mut dyn Measure) {
        let Self::PartsOfColumn { parts, rest, .. } = self else {
            return;
        };
        let has_rest = rest
            .iter()
            .any(|item| tree.wish(*item, Wish::Most, measure) > 0.);
        for (item, part) in parts {
            let width = match has_rest {
                true if *part < 1. => ZERO,
                true => Length::Auto,
                false => Length::Part(*part),
            };
            tree.change(*item, |own| own.width = width);
        }
    }

    /// Whether it changed something.
    fn run(
        &self,
        tree: &mut Tree,
        places: &[Place],
        (high, window): (f32, f32),
        measure: &mut dyn Measure,
    ) -> bool {
        let mut has_changed = false;
        match self {
            Self::Parts {
                around,
                axis,
                items,
                gap,
            } => {
                let is_row = *axis == Direction::Horizontal;
                let own = *tree.layout(*around);
                let mut rest = gap * items.len().saturating_sub(1) as f32;
                let edges = if is_row {
                    own.padding.across()
                } else {
                    own.padding.down()
                };
                let mut parts = 0.;
                for (item, part) in items {
                    let margin = tree.layout(*item).margin;
                    if let Some(part) = part {
                        parts += part;
                    } else if is_row {
                        rest += margin.across() + places[*item].width.round();
                    } else {
                        rest += places[*item].height.round() + margin.down();
                    }
                }
                // The web takes a width of nothing for one that it has not measured.
                if rest <= 0. {
                    return false;
                }
                let whole = rest / (1. - parts);
                tree.change(*around, |own| {
                    own.shrink = 0.;
                    let side = match is_row {
                        true => &mut own.width,
                        false => &mut own.height,
                    };
                    has_changed |= set(side, Length::Points(whole + edges));
                });
                for (item, part) in items {
                    if let Some(part) = part {
                        tree.change(*item, |own| {
                            own.shrink = 0.;
                            has_changed |= set(&mut own.basis, Length::Points(part * whole));
                        });
                    }
                }
            }
            Self::PartsOfColumn {
                column,
                parts,
                rest,
            } => {
                let own = tree.layout(*column);
                let inside = places[*column].width - own.padding.across();
                // An item keeps its width in a column that is squeezed, and the web still takes
                // parts of that width. Not so if a row has set the width of the column.
                let is_set = own.shrink == 0. && matches!(own.basis, Length::Points(_));
                let widest = rest
                    .iter()
                    .filter(|_| !is_set)
                    .map(|item| places[*item].width + tree.layout(*item).margin.across())
                    .fold(inside, f32::max);
                for (item, part) in parts {
                    if matches!(tree.layout(*item).width, Length::Part(_)) {
                        continue;
                    }
                    has_changed |= tree.change(*item, |own| {
                        set(&mut own.width, Length::Points((widest * part).min(inside)));
                    });
                }
            }
            Self::WidthOf { grid, around } => {
                let inside = places[*around].width - tree.layout(*around).padding.across();
                has_changed |= tree.change(*grid, |own| {
                    set(&mut own.width, Length::Points(inside));
                });
            }
            Self::Cells { grid, count, items } => {
                let own = tree.layout(*grid);
                let gaps = own.gap * (count - 1) as f32;
                let inside = places[*grid].width - own.padding.across();
                let column = (inside - gaps) / *count as f32;
                for (item, width) in items {
                    has_changed |= tree.change(*item, |own| {
                        // The web takes a grid without any width for one that it has not measured.
                        let most = match inside > 0. {
                            true => (column - own.margin.across()).max(0.),
                            false => f32::INFINITY,
                        };
                        set(&mut own.width, Length::Points(width.min(most)));
                    });
                }
            }
            Self::Window { scroll, below } => {
                // Every other box in the columns takes whole pixels here.
                let mut free = high - places[*scroll].y;
                for Below { column, after } in below {
                    let own = tree.layout(*column);
                    let children = tree.children(*column);
                    let at = children.iter().position(|it| it == after).unwrap_or(0);
                    free -= tree.layout(*after).margin.bottom + own.padding.bottom;
                    for above in &children[..at] {
                        let height = places[*above].height;
                        free += height - height.round();
                    }
                    for next in &children[at + 1..] {
                        let height = places[*next].height.round();
                        free -= height + tree.layout(*next).margin.down() + own.gap;
                    }
                }
                // Without any room, the Web SDK takes it for one that it has not measured, and lets
                // the scroll layout be as high as the window.
                let most = if free > 0. { free } else { window };
                has_changed |= tree.change(*scroll, |own| {
                    set(&mut own.max_height, Length::Points(most));
                });
            }
            Self::Least { column, items, gap } => {
                // The Web SDK asks for the height in whole pixels, and lets what is not stated go
                // one over it.
                let edges = tree.layout(*column).padding.down();
                let room = places[*column].height.round() - edges;
                let gaps = gap * items.len().saturating_sub(1) as f32;
                let mut kept = gaps;
                let mut has_auto = false;
                let mut leasts = Vec::new();
                for item in items {
                    let least = item.least.height(tree, places, measure);
                    kept += least.unwrap_or(0.) + item.margin;
                    has_auto |= item.is_auto && least.is_some();
                    leasts.push(least);
                }
                // A least height in whole pixels makes nothing higher where there is room for all.
                let wanted: f32 = items
                    .iter()
                    .map(|it| places[it.item].height + it.margin)
                    .sum();
                let has_room = wanted + gaps <= places[*column].height - edges + 0.01;
                let is_full = if has_auto {
                    kept > room + 1.01
                } else {
                    kept > room - 0.01
                };
                for (item, least) in items.iter().zip(leasts).filter(|(it, _)| it.is_auto) {
                    let own = tree.layout(item.item).min_height;
                    let is_missed = is_full
                        && (own == Length::Auto
                            || own == ZERO
                                && least
                                    .is_some_and(|it| it - places[item.item].height.round() == 1.));
                    let is_near = least.is_some_and(|least| {
                        let more = least - places[item.item].height;
                        more > 0. && more < 1.
                    });
                    let least = match least {
                        // One pixel under it is not too low for the Web SDK yet.
                        Some(_) if is_missed => Length::Auto,
                        Some(least) if has_room && is_near => Length::Points(least - 1.),
                        Some(least) => Length::Points(least),
                        None if is_full => Length::Auto,
                        None => Length::Points(0.),
                    };
                    has_changed |= tree.change(item.item, |own| {
                        set(&mut own.min_height, least);
                    });
                }
            }
        }
        has_changed
    }
}

struct Builder<'a> {
    state: &'a SceneState,
    ways: Ways,
    web: WebTree,
    /// The columns around the view that is being built, for the scroll layouts in it.
    columns: Vec<Pending>,
    /// Grids of automatic width that are not in a box of known width yet.
    grids: Vec<usize>,
    /// Whether nothing between the view and a scroll layout to the side around it has a width.
    is_across: bool,
}

/// A scroll layout of automatic height whose boxes around are not all there yet.
struct Pending {
    scroll: usize,
    below: Vec<Below>,
}

const FULL: Length = Length::Part(1.);
const ZERO: Length = Length::Points(0.);

fn is_part(size: Dimension) -> bool {
    matches!(size, Dimension::Percent(_))
}

fn part(size: Dimension) -> Option<f32> {
    match size {
        Dimension::Percent(part) => Some(within_reach(part.max(0.) / 100.)),
        _ => None,
    }
}

/// A number that GPUI can still lay out.
fn within_reach(length: f64) -> f32 {
    style::points(length).into()
}

fn side(size: &Size, axis: Direction) -> Dimension {
    match axis {
        Direction::Horizontal => size.width,
        Direction::Vertical => size.height,
    }
}

fn length(size: Dimension) -> Length {
    match size {
        Dimension::Points(points) => Length::Points(within_reach(points)),
        Dimension::Percent(part) => Length::Part(within_reach(part.max(0.) / 100.)),
        Dimension::Auto => Length::Auto,
    }
}

/// What the web calls a button around a layout, a controller and the like say nothing about how
/// their only content is laid out.
fn within(view: &View) -> Option<&View> {
    match &view.kind {
        ViewKind::Button(button) => match &button.content {
            ButtonContent::Layout { view, .. } => Some(view),
            _ => None,
        },
        ViewKind::ToggleLayout(it) => Some(&it.view),
        ViewKind::PagerController(it) => Some(&it.view),
        ViewKind::FormController(it) => Some(&it.view),
        ViewKind::StateController(it) => Some(&it.view),
        ViewKind::VideoController(it) => Some(&it.view),
        ViewKind::CheckboxController(it) => Some(&it.view),
        ViewKind::RadioController(it) | ViewKind::ScoreController(it) => Some(&it.view),
        _ => None,
    }
}

/// Whether the web makes a button of a view, which has a width of its own.
fn is_button(view: &View) -> bool {
    matches!(view.kind, ViewKind::Button(_) | ViewKind::ToggleLayout(_))
}

/// Whether a view is a grid, or says nothing about the layout of one. A button has a width of its
/// own, which its margins do not make smaller.
fn holds_grid(view: &View) -> bool {
    match view.kind {
        ViewKind::Grid(_) => true,
        _ if is_button(view) => false,
        _ => within(view).is_some_and(holds_grid),
    }
}

/// An item of a container, a linear layout or a grid.
#[derive(Clone, Copy)]
struct Item<'a> {
    size: Size,
    margin: Margin,
    position: Position,
    view: &'a View,
}

impl<'a> Item<'a> {
    fn of(item: &'a GridItem) -> Self {
        Self {
            size: item.size,
            margin: item.margin,
            position: item.position,
            view: &item.view,
        }
    }
}

const CENTER: Position = Position {
    horizontal: HorizontalPosition::Center,
    vertical: VerticalPosition::Center,
};

/// The parts of the items along an axis, as far as they are visible.
struct Along {
    parts: f32,
    has_rest: bool,
}

impl Along {
    fn is_full(&self) -> bool {
        self.has_rest && self.parts >= 0.999
    }
    fn is_open(&self) -> bool {
        self.has_rest && self.parts > 0. && self.parts < 0.999
    }
}

impl<'a> Builder<'a> {
    /// The width that an item says for itself. A grid is as wide as its columns where nothing
    /// around it has a width, even if it is a part of that.
    fn width_of(&self, size: Size, view: &View) -> Dimension {
        match size.width {
            Dimension::Percent(_) if self.is_across && holds_grid(view) => Dimension::Auto,
            width => width,
        }
    }

    fn add(&mut self, layout: Layout, children: Vec<usize>) -> usize {
        self.web.tree.add(layout, children)
    }

    /// The grids of automatic width in `around` are as wide as that is inside.
    fn know_width(&mut self, around: usize, first: usize) {
        for grid in self.grids.split_off(first) {
            self.web.scripts.push(Script::WidthOf { grid, around });
        }
    }

    fn border(&self, view: &View) -> f32 {
        let border = self.state.border(view.id);
        let width = within_reach(border.and_then(|it| it.stroke_width).unwrap_or(0.));
        if width <= 0. {
            return 0.;
        }
        // A browser draws whole pixels of the screen, and at least one.
        (width * self.ways.scale).floor().max(1.) / self.ways.scale
    }

    fn edges(&self, view: &View) -> Sides {
        // The web gives a toggle layout no border.
        if matches!(view.kind, ViewKind::ToggleLayout(_)) {
            return Sides::default();
        }
        Sides::all(self.border(view))
    }

    fn shown(&self, view: &View) -> bool {
        self.state.is_visible(view.id)
    }

    fn items_of(&self, view: &View, linear: &'a LinearLayout) -> Vec<&'a LinearItem> {
        let order = self.state.item_order(view.id);
        let items = order
            .into_iter()
            .filter_map(|index| linear.items.get(index));
        items.filter(|item| self.shown(&item.view)).collect()
    }

    fn along(&self, items: &[&LinearItem], axis: Direction) -> Along {
        let mut along = Along {
            parts: 0.,
            has_rest: false,
        };
        for item in items {
            match part(side(&item.size, axis)) {
                Some(part) => along.parts += part,
                None => along.has_rest |= !self.is_of_parts(&item.size, &item.view, axis),
            }
        }
        along
    }

    /// Whether nothing in a view says how long it is, because all in it is a part of it.
    fn is_of_parts(&self, size: &Size, view: &View, axis: Direction) -> bool {
        match side(size, axis) {
            Dimension::Points(_) => return false,
            Dimension::Percent(_) => return true,
            Dimension::Auto => {}
        }
        let are_parts = |items: &mut dyn Iterator<Item = (&Size, &View)>| {
            let mut items = items.filter(|(_, view)| self.shown(view)).peekable();
            items.peek().is_some() && items.all(|(size, view)| self.is_of_parts(size, view, axis))
        };
        match &view.kind {
            ViewKind::Container(it) => {
                are_parts(&mut it.items.iter().map(|item| (&item.size, &*item.view)))
            }
            ViewKind::LinearLayout(it) => {
                are_parts(&mut it.items.iter().map(|item| (&item.size, &*item.view)))
            }
            _ => within(view).is_some_and(|content| self.is_of_parts(size, content, axis)),
        }
    }

    /// Whether a linear layout of automatic length takes all of the room along its direction. Its
    /// parts leave nothing for the rest otherwise.
    fn fills(&self, view: &'a View, axis: Direction) -> bool {
        match &view.kind {
            ViewKind::LinearLayout(it) if it.direction == axis => {
                self.along(&self.items_of(view, it), axis).is_full()
            }
            ViewKind::ScrollLayout(it) if axis == Direction::Horizontal => {
                self.fills(&it.view, axis)
            }
            _ => within(view).is_some_and(|content| self.fills(content, axis)),
        }
    }

    /// Margins are inside a side that is a part of the box around.
    fn margin(&self, layout: &mut Layout, margin: Margin, width: Dimension, height: Dimension) {
        let (left, right) = (within_reach(margin.start), within_reach(margin.end));
        let (top, bottom) = (within_reach(margin.top), within_reach(margin.bottom));
        if is_part(width) {
            layout.padding.left = left.max(0.);
            layout.padding.right = right.max(0.);
        } else {
            layout.margin.left = left;
            layout.margin.right = right;
        }
        if is_part(height) {
            layout.padding.top = top.max(0.);
            layout.padding.bottom = bottom.max(0.);
        } else {
            layout.margin.top = top;
            layout.margin.bottom = bottom;
        }
    }

    fn view(&mut self, view: &'a View, told: Told) -> usize {
        let is_across = self.is_across;
        self.is_across &= told.width == Dimension::Auto;
        let id = self.view_in(view, told);
        self.is_across = is_across;
        id
    }

    fn view_in(&mut self, view: &'a View, told: Told) -> usize {
        match &view.kind {
            ViewKind::Container(it) => self.container(view, it, told),
            ViewKind::LinearLayout(it) => self.linear(view, it, told),
            ViewKind::Grid(it) if is_plain(self.state, view.id, it) => self.grid(view, it, told),
            ViewKind::ScrollLayout(it) if it.direction == Direction::Vertical => {
                self.scroll(view, it, told)
            }
            ViewKind::ScrollLayout(it) => self.scroll_across(view, it, told),
            _ => match within(view) {
                Some(content) if self.shown(content) => {
                    let is_button = is_button(view);
                    let inside = Told {
                        is_width_around_known: told.is_width_around_known
                            && !(is_button && told.width == Dimension::Auto),
                        ..told
                    };
                    let inside = self.view(content, inside);
                    if !matches!(view.kind, ViewKind::StateController(_)) {
                        self.put_in_line(content, inside);
                    }
                    let layout = Layout {
                        width: FULL,
                        height: FULL,
                        padding: self.edges(view),
                        ..Layout::default()
                    };
                    let id = self.add(layout, vec![inside]);
                    self.web.boxes.insert(view.id, id);
                    id
                }
                _ => self.leaf(view, told),
            },
        }
    }

    /// Puts a button around a layout in a line of the block that it is alone in. The web makes no
    /// box of a controller of states.
    fn put_in_line(&mut self, view: &View, id: usize) {
        let Some(content) = within(view) else { return };
        if matches!(view.kind, ViewKind::StateController(_)) {
            if let Some(&inside) = self.web.tree.children(id).first() {
                self.put_in_line(content, inside);
            }
        } else if is_button(view) {
            self.web.tree.change(id, |own| own.is_in_line = true);
            self.web.has_lines = true;
        }
    }

    fn leaf(&mut self, view: &View, told: Told) -> usize {
        let is_label = matches!(view.kind, ViewKind::Label(_));
        let is_words = matches!(&view.kind, ViewKind::Button(it)
            if matches!(it.content, ButtonContent::Label { .. }));
        let told = match is_label || is_words {
            true => Told {
                width: told.stated_width,
                height: told.stated_height,
                ..told
            },
            false => told,
        };
        let icon = match (self.state.icon(view.id), self.state.button_image(view.id)) {
            (Some(icon), _) | (None, Some(ButtonImage::Icon(icon))) => Some(icon),
            _ => None,
        };
        let drawing = match is_switch_in_a_square(view) {
            true => Some(1.),
            false => icon.map(|it| within_reach(it.scale.unwrap_or(1.).max(0.))),
        };
        let mut layout = Layout {
            kind: Kind::Leaf,
            width_of_height: drawing,
            width: FULL,
            height: FULL,
            min_width: ZERO,
            padding: self.edges(view),
            is_unheard: is_label
                && told.is_container_item
                && matches!(told.height, Dimension::Percent(part) if part != 100.),
            ..Layout::default()
        };
        if is_picture(view) && told.height == Dimension::Auto {
            layout.height = Length::Auto;
        }
        if is_label && told.width == Dimension::Auto && !told.is_scroll_content {
            layout.width = Length::Auto;
            layout.max_width = FULL;
        }
        if is_words {
            let (across, down) = told.word_padding();
            layout.padding.left += across;
            layout.padding.right += across;
            layout.padding.top += down;
            layout.padding.bottom += down;
        }
        let leaf = self.add(layout, Vec::new());
        self.web.leaves.insert(
            leaf,
            Leaf {
                node: view.id,
                told,
                drawing,
                is_field: matches!(view.kind, ViewKind::TextInput(_) | ViewKind::Dropdown(_)),
                is_words: is_label || is_words,
            },
        );
        let id = match is_words {
            true => {
                let around = Layout {
                    width: FULL,
                    height: FULL,
                    min_width: ZERO,
                    ..Layout::default()
                };
                let outer = self.add(around, vec![leaf]);
                self.web.outers.insert(leaf, outer);
                outer
            }
            false => leaf,
        };
        // Of the two boxes for a button with words it is the inner one that has the border.
        self.web.boxes.insert(view.id, leaf);
        id
    }

    fn scroll(&mut self, view: &'a View, scroll: &'a ScrollLayout, told: Told) -> usize {
        let has_height = told.height != Dimension::Auto;
        let outer = std::mem::take(&mut self.columns);
        let content = self.shown(&scroll.view).then(|| {
            let inside = Told {
                height: Dimension::Auto,
                stated_height: Dimension::Auto,
                has_high_parent: false,
                is_scrolled: true,
                is_scroll_content: true,
                is_linear_item: false,
                is_scripted_part: false,
                is_container_item: false,
                ..told
            };
            let id = self.view(&scroll.view, inside);
            self.put_in_line(&scroll.view, id);
            id
        });
        self.columns = outer;
        let content = self.add(Layout::default(), content.into_iter().collect());
        let layout = Layout {
            kind: Kind::Column,
            width: FULL,
            height: if has_height { FULL } else { Length::Auto },
            min_height: if has_height { Length::Auto } else { ZERO },
            padding: self.edges(view),
            is_cut: true,
            bar_beside: self.ways.bar,
            ..Layout::default()
        };
        let area = self.add(layout, vec![content]);
        self.web.boxes.insert(view.id, area);
        if !has_height && !told.is_scrolled {
            self.columns.push(Pending {
                scroll: area,
                below: Vec::new(),
            });
        }
        self.add(
            Layout {
                width: FULL,
                height: FULL,
                ..Layout::default()
            },
            vec![area],
        )
    }

    fn scroll_across(&mut self, view: &'a View, scroll: &'a ScrollLayout, told: Told) -> usize {
        let has_height = told.height != Dimension::Auto;
        let is_across = std::mem::replace(&mut self.is_across, true);
        let content = self.shown(&scroll.view).then(|| match &scroll.view.kind {
            ViewKind::LinearLayout(it) if it.direction == Direction::Horizontal => {
                self.strip(&scroll.view, it, told)
            }
            _ => {
                // The box around it is as wide as its content.
                let inside = Told {
                    width: Dimension::Auto,
                    stated_width: Dimension::Auto,
                    is_scroll_content: true,
                    is_linear_item: false,
                    is_scripted_part: false,
                    is_container_item: false,
                    ..told
                };
                self.view(&scroll.view, inside)
            }
        });
        self.is_across = is_across;
        let layout = Layout {
            kind: Kind::Row,
            height: FULL,
            min_width: Length::MaxContent,
            ..Layout::default()
        };
        let content = self.add(layout, content.into_iter().collect());
        let layout = Layout {
            kind: Kind::Row,
            width: FULL,
            height: if has_height { FULL } else { Length::Auto },
            min_height: if has_height { Length::Auto } else { ZERO },
            padding: self.edges(view),
            is_cut: true,
            bar_below: self.ways.bar,
            ..Layout::default()
        };
        let area = self.add(layout, vec![content]);
        self.web.boxes.insert(view.id, area);
        self.add(
            Layout {
                width: FULL,
                height: FULL,
                ..Layout::default()
            },
            vec![area],
        )
    }

    /// A row that is as long as its items, to be scrolled along.
    fn strip(&mut self, view: &'a View, linear: &'a LinearLayout, told: Told) -> usize {
        let items = self.items_of(view, linear);
        let widths = self.along(&items, Direction::Horizontal);
        let gap = within_reach(linear.spacing.max(0.));
        let mut boxes = Vec::new();
        for item in &items {
            let height = item.size.height;
            let width = match item.size.width {
                Dimension::Percent(100.) => self.width_of(item.size, &item.view),
                width => width,
            };
            let mut layout = Layout {
                kind: Kind::Column,
                width: length(width),
                height: length(height),
                min_width: ZERO,
                min_height: ZERO,
                max_width: FULL,
                max_height: FULL,
                shrink: 0.,
                align_items: Align::Center,
                justify: Align::Center,
                align_self: Some(Align::Stretch),
                ..Layout::default()
            };
            self.margin(&mut layout, item.margin, width, height);
            let inside = Told {
                width,
                height,
                stated_width: width,
                stated_height: height,
                has_wide_parent: false,
                is_width_around_known: false,
                has_high_parent: told.height != Dimension::Auto,
                is_scrolled: false,
                is_scroll_content: false,
                is_linear_item: true,
                is_in_linear: true,
                is_in_block: false,
                is_scripted_part: false,
                is_container_item: false,
            };
            let content = self.view(&item.view, inside);
            boxes.push(self.add(layout, vec![content]));
        }
        let layout = Layout {
            kind: Kind::Row,
            width: Length::MaxContent,
            height: FULL,
            min_width: FULL,
            min_height: ZERO,
            max_height: FULL,
            align_self: Some(Align::Center),
            gap,
            padding: self.edges(view),
            ..Layout::default()
        };
        let parts = items.iter().map(|item| part(item.size.width));
        let parts = boxes.iter().copied().zip(parts).collect();
        let id = self.add(layout, boxes);
        if widths.is_open() {
            self.web.scripts.push(Script::Parts {
                around: id,
                axis: Direction::Horizontal,
                items: parts,
                gap,
            });
        }
        self.web.boxes.insert(view.id, id);
        id
    }

    fn container(&mut self, view: &'a View, container: &'a Container, told: Told) -> usize {
        let items: Vec<Item> = container
            .items
            .iter()
            .filter(|item| self.shown(&item.view))
            .map(|item| Item {
                size: item.size,
                margin: item.margin,
                position: item.position,
                view: &item.view,
            })
            .collect();
        // Nothing says how wide or high a container is whose items are all parts of it.
        let is_long = |axis| {
            items.iter().any(|item| match side(&item.size, axis) {
                Dimension::Percent(part) => part == 100.,
                _ => !self.is_of_parts(&item.size, item.view, axis),
            })
        };
        let has_width = is_long(Direction::Horizontal);
        let has_height = told.height != Dimension::Auto || is_long(Direction::Vertical);
        let first_grid = self.grids.len();
        let around = Told {
            is_container_item: true,
            ..told
        };
        let cells = items.iter().map(|item| {
            let mut item = *item;
            if is_part(item.size.height) && !has_height {
                item.size.height = Dimension::Auto;
            }
            self.cell(item, around, has_width)
        });
        let cells = cells.collect();
        let layout = Layout {
            padding: self.edges(view),
            ..stack(told.height != Dimension::Auto)
        };
        let id = self.add(layout, cells);
        self.web.boxes.insert(view.id, id);
        if told.width != Dimension::Auto {
            self.know_width(id, first_grid);
        }
        id
    }

    /// The box around an item of a container, or of a grid.
    fn cell(&mut self, item: Item<'a>, around: Told, has_width: bool) -> usize {
        let height = item.size.height;
        let width = self.width_of(item.size, item.view);
        let is_free = around.stated_width == Dimension::Auto;
        let is_whole = matches!(width, Dimension::Percent(part) if part == 100.);
        let is_grid = width == Dimension::Auto && !self.is_across && holds_grid(item.view);
        let is_unknown = is_free || around.width == Dimension::Auto;
        let set = if is_part(width) && is_unknown && !has_width {
            Dimension::Auto
        } else {
            width
        };
        let is_filled =
            width == Dimension::Auto && !is_free && self.fills(item.view, Direction::Horizontal);
        let is_high = height == Dimension::Auto
            && around.height != Dimension::Auto
            && self.fills(item.view, Direction::Vertical);
        // The web centres such a picture in the whole height of the box around it.
        let is_picture_in_height =
            height == Dimension::Auto && around.height != Dimension::Auto && is_picture(item.view);
        let mut layout = Layout {
            kind: Kind::Row,
            width: if is_filled || is_grid {
                FULL
            } else {
                length(set)
            },
            height: if is_high || is_picture_in_height {
                FULL
            } else {
                length(height)
            },
            min_width: ZERO,
            min_height: ZERO,
            max_height: if matches!(height, Dimension::Points(_)) {
                Length::Auto
            } else {
                FULL
            },
            align_items: Align::Center,
            justify: Align::Center,
            align_self: Some(down(item.position.vertical)),
            justify_self: across(item.position.horizontal),
            ..Layout::default()
        };
        let across = if is_grid {
            Dimension::Percent(100.)
        } else {
            set
        };
        self.margin(&mut layout, item.margin, across, height);
        let told = Told {
            width: if is_whole && (is_free || around.width == Dimension::Auto) {
                Dimension::Auto
            } else {
                set
            },
            height: match height {
                _ if is_high => Dimension::Percent(100.),
                Dimension::Percent(100.) if around.height == Dimension::Auto => Dimension::Auto,
                _ => height,
            },
            stated_width: width,
            stated_height: height,
            has_wide_parent: !is_free,
            is_width_around_known: around.width != Dimension::Auto,
            has_high_parent: around.height != Dimension::Auto,
            is_scrolled: around.is_scrolled && height == Dimension::Auto,
            is_scroll_content: false,
            is_linear_item: false,
            is_in_linear: around.is_in_linear,
            is_in_block: false,
            is_scripted_part: false,
            is_container_item: around.is_container_item,
        };
        let content = self.view(item.view, told);
        self.add(layout, vec![content])
    }

    fn linear(&mut self, view: &'a View, linear: &'a LinearLayout, told: Told) -> usize {
        let is_column = linear.direction == Direction::Vertical;
        let items = self.items_of(view, linear);
        let widths = self.along(&items, Direction::Horizontal);
        let heights = self.along(&items, Direction::Vertical);
        let has_width = told.width != Dimension::Auto;
        let has_height = told.height != Dimension::Auto;
        let fills = told.stated_width == Dimension::Auto
            && told.has_wide_parent
            && !is_column
            && widths.is_full();
        let is_scripted = !has_width && !is_column && !fills && widths.is_open();
        let is_high_scripted = !has_height && is_column && heights.is_open();
        let gap = within_reach(linear.spacing.max(0.));
        // A column without lengths of its own is no flex box, so that nothing in it shrinks. The
        // items that do not show count as well.
        let is_block = is_column
            && !has_width
            && !has_height
            && told.is_in_linear
            && gap == 0.
            && (linear.items.iter()).all(|item| item.size.width == Dimension::Auto);
        let mut layout = Layout {
            kind: match (is_block, is_column) {
                (true, _) => Kind::Block,
                (_, true) => Kind::Column,
                (_, false) => Kind::Row,
            },
            align_items: Align::Center,
            gap,
            padding: self.edges(view),
            ..Layout::default()
        };
        if has_width || fills {
            layout.width = FULL;
        }
        if has_width {
            layout.align_self = Some(Align::Center);
        } else {
            layout.max_width = FULL;
        }
        if has_height {
            layout.height = FULL;
        } else if !told.is_scrolled {
            layout.max_height = FULL;
        }
        let around = Around {
            is_column,
            told,
            is_wide: has_width || fills,
            is_full: (has_width || fills) && widths.is_full(),
            is_high_full: has_height && heights.is_full(),
            is_scripted,
            is_high_scripted,
            is_block,
            is_all_free: items
                .iter()
                .all(|item| item.size.width == Dimension::Auto && !holds_grid(&item.view)),
        };
        let mut boxes = Vec::new();
        let first_grid = self.grids.len();
        let outer = std::mem::take(&mut self.columns);
        let mut pending = Vec::new();
        for item in &items {
            let id = self.linear_item(item, &around);
            for mut scroll in std::mem::take(&mut self.columns) {
                if is_column {
                    scroll.below.push(Below {
                        column: usize::MAX,
                        after: id,
                    });
                }
                pending.push(scroll);
            }
            boxes.push(id);
        }
        let id = self.add(layout, boxes.clone());
        self.web.boxes.insert(view.id, id);
        if has_width {
            self.know_width(id, first_grid);
        }
        for scroll in &mut pending {
            for below in &mut scroll.below {
                if below.column == usize::MAX {
                    below.column = id;
                }
            }
        }
        self.columns = outer;
        self.columns.extend(pending);
        let parts = |axis: fn(&Size) -> Dimension| {
            let items = items.iter().zip(&boxes);
            items
                .map(|(item, id)| (*id, part(axis(&item.size))))
                .collect()
        };
        if is_scripted {
            self.web.scripts.push(Script::Parts {
                around: id,
                axis: Direction::Horizontal,
                items: parts(|size| size.width),
                gap,
            });
        }
        if is_high_scripted {
            self.web.scripts.push(Script::Parts {
                around: id,
                axis: Direction::Vertical,
                items: parts(|size| size.height),
                gap,
            });
        }
        if is_column && !around.is_wide && widths.has_rest {
            let mut parts = Vec::new();
            let mut rest = Vec::new();
            for (item, own) in items.iter().zip(&boxes) {
                match part(item.size.width) {
                    Some(1.) => {}
                    Some(part) => parts.push((*own, part)),
                    None => rest.push(*own),
                }
            }
            if !parts.is_empty() {
                self.web.scripts.push(Script::PartsOfColumn {
                    column: id,
                    parts,
                    rest,
                });
            }
        }
        if is_column && !told.is_scrolled && !is_block {
            // The browser tells the height of a field there, squeezed as it is.
            let is_free = !told.is_in_linear || is_known(told.stated_height);
            let keeps = items.iter().zip(&boxes).map(|(item, own)| Keep {
                item: *own,
                least: self.least_of(item.size, &item.view, is_free),
                margin: within_reach(item.margin.top + item.margin.bottom),
                is_auto: item.size.height == Dimension::Auto,
            });
            let items = keeps.collect();
            self.web.scripts.push(Script::Least {
                column: id,
                items,
                gap,
            });
        }
        id
    }

    fn linear_item(&mut self, item: &'a LinearItem, around: &Around) -> usize {
        let height = item.size.height;
        let width = self.width_of(item.size, &item.view);
        let is_free = width == Dimension::Auto;
        let has_wide_parent = around.told.stated_width != Dimension::Auto;
        let is_filled = is_free && has_wide_parent && self.fills(&item.view, Direction::Horizontal);
        let is_grid = is_free && !self.is_across && holds_grid(&item.view);
        let position = item.position.unwrap_or(CENTER);
        let has_high_parent = around.told.height != Dimension::Auto;
        let is_high = height == Dimension::Auto
            && has_high_parent
            && self.fills(&item.view, Direction::Vertical);
        let is_scrolled = around.told.is_scrolled;
        let mut layout = Layout {
            kind: Kind::Row,
            min_width: ZERO,
            min_height: ZERO,
            align_items: Align::Stretch,
            justify: Align::Center,
            align_self: Some(Align::Center),
            ..Layout::default()
        };
        if around.is_column {
            match width {
                Dimension::Auto => {
                    layout.max_width = FULL;
                    if is_grid || is_filled {
                        layout.width = FULL;
                    }
                }
                Dimension::Points(_) => layout.width = length(width),
                Dimension::Percent(part) => {
                    layout.max_width = FULL;
                    if around.is_wide {
                        layout.width = length(width);
                    } else if part == 100. {
                        layout.align_self = Some(Align::Stretch);
                    }
                }
            }
            match height {
                Dimension::Auto if is_high => {
                    layout.grow = 1.;
                    layout.basis = Length::Part(0.);
                }
                Dimension::Auto => {}
                Dimension::Points(_) => {
                    layout.shrink = 0.;
                    layout.basis = length(height);
                }
                Dimension::Percent(_) if around.is_high_scripted => {}
                Dimension::Percent(_) if around.is_high_full => {
                    layout.grow = 1.;
                    layout.basis = Length::Part(0.);
                }
                Dimension::Percent(_) => {
                    layout.shrink = SHRINKS_FIRST;
                    layout.basis = length(height);
                }
            }
            layout.max_height = FULL;
            if around.is_high_full && is_part(height) {
                layout.max_height = length(height);
            }
            let across = across(position.horizontal);
            if across != Align::Center {
                layout.align_self = Some(across);
            }
            if is_scrolled {
                layout.shrink = 0.;
                layout.max_height = Length::Auto;
            }
        } else {
            layout.max_width = FULL;
            if (is_free && (is_filled || is_grid)) && !(is_filled && around.is_all_free) {
                layout.min_width = Length::Auto;
            }
            if is_filled || is_grid && around.is_full {
                layout.grow = 1.;
                layout.basis = Length::Part(0.);
            } else if is_grid {
                layout.shrink = SHRINKS_FIRST;
                layout.basis = FULL;
            } else {
                match width {
                    Dimension::Auto if around.is_all_free => {
                        layout.grow = 1.;
                        layout.basis = Length::Part(0.);
                        layout.max_width = Length::MaxContent;
                    }
                    Dimension::Auto => layout.min_width = Length::Auto,
                    Dimension::Points(_) => {
                        layout.shrink = 0.;
                        layout.basis = length(width);
                    }
                    Dimension::Percent(_) if around.is_full => {
                        layout.grow = 1.;
                        layout.basis = Length::Part(0.);
                        layout.max_width = length(width);
                    }
                    Dimension::Percent(_) => {
                        layout.shrink = SHRINKS_FIRST;
                        layout.basis = length(width);
                    }
                }
            }
            if height == Dimension::Auto {
                if is_high {
                    layout.height = FULL;
                }
                if !is_scrolled {
                    layout.max_height = FULL;
                }
            } else {
                layout.height = length(height);
                if is_part(height) {
                    layout.max_height = FULL;
                }
            }
            let along = down(position.vertical);
            if along != Align::Center {
                layout.align_self = Some(along);
            }
            if is_part(height) && !has_high_parent {
                layout.align_self = Some(Align::Stretch);
                layout.height = Length::Auto;
            }
        }
        let across = if is_grid {
            Dimension::Percent(100.)
        } else {
            width
        };
        self.margin(&mut layout, item.margin, across, height);
        let is_untold =
            is_part(width) && around.told.width == Dimension::Auto && !around.is_scripted;
        let told = Told {
            width: if is_untold { Dimension::Auto } else { width },
            height: match height {
                _ if is_high => Dimension::Percent(100.),
                Dimension::Percent(_)
                    if around.told.stated_height == Dimension::Auto
                        || !has_high_parent
                        || is_scrolled =>
                {
                    Dimension::Auto
                }
                _ => height,
            },
            stated_width: width,
            stated_height: height,
            has_wide_parent,
            is_width_around_known: around.told.width != Dimension::Auto,
            has_high_parent,
            is_scrolled: is_scrolled && height == Dimension::Auto,
            is_scroll_content: false,
            is_linear_item: true,
            is_in_linear: true,
            is_in_block: around.is_block,
            is_scripted_part: around.is_scripted && is_part(width),
            is_container_item: false,
        };
        let content = self.view(&item.view, told);
        self.add(layout, vec![content])
    }

    fn grid(&mut self, view: &'a View, grid: &'a Grid, told: Told) -> usize {
        let config = self.state.grid_config(view.id).unwrap_or(&grid.config);
        let GridColumns::Fixed { count } = config.columns else {
            return self.leaf(view, told);
        };
        let count = count.clamp(1, 100) as usize;
        let gap = within_reach(config.column_spacing.least());
        let row_gap = within_reach(config.row_spacing.least());
        let order = self.state.item_order(view.id);
        let items = order.into_iter().filter_map(|index| grid.items.get(index));
        let items: Vec<_> = items.filter(|item| self.shown(&item.view)).collect();
        let inside = Told {
            stated_width: Dimension::Percent(100.),
            width: match self.is_across {
                true => Dimension::Auto,
                false => Dimension::Percent(100.),
            },
            height: Dimension::Percent(100.),
            stated_height: Dimension::Percent(100.),
            is_scroll_content: false,
            is_linear_item: false,
            is_scripted_part: false,
            is_container_item: false,
            ..told
        };
        let grids = std::mem::take(&mut self.grids);
        let mut cells = Vec::new();
        let mut stated = Vec::new();
        for item in items {
            let mut own = Item::of(item);
            let is_whole = own.size.width == Dimension::Percent(100.);
            if self.is_across && is_part(own.size.width) && !is_whole {
                own.size.width = Dimension::Auto;
            }
            let own = self.cell(own, inside, true);
            if let Dimension::Points(width) = item.size.width {
                stated.push((own, within_reach(width)));
            }
            let own = self.add(stack(true), vec![own]);
            self.know_width(own, 0);
            let layout = Layout {
                kind: Kind::Row,
                min_width: ZERO,
                ..Layout::default()
            };
            let cell = self.add(layout, vec![own]);
            self.web.cells.insert(item.view.id, cell);
            cells.push(cell);
        }
        let (kind, width) = match self.is_across {
            true => (Kind::Columns(count), Length::MaxContent),
            false => (Kind::Grid(count), FULL),
        };
        let layout = Layout {
            kind,
            width,
            height: if told.height == Dimension::Auto {
                Length::Auto
            } else {
                FULL
            },
            padding: self.edges(view),
            gap,
            row_gap,
            ..Layout::default()
        };
        let id = self.add(layout, cells);
        self.web.boxes.insert(view.id, id);
        self.grids = grids;
        if self.is_across {
            return id;
        }
        self.web.scripts.push(Script::Cells {
            grid: id,
            count,
            items: stated,
        });
        let is_free = matches!(
            told.stated_width,
            Dimension::Auto | Dimension::Percent(100.)
        ) || told.width == Dimension::Auto;
        if is_free && (!told.is_width_around_known || told.is_scroll_content) {
            self.grids.push(id);
        }
        id
    }

    /// The height that a view keeps in a column that is too low. The boxes in it are there already.
    fn least(&self, view: &'a View, is_free: bool) -> Least {
        let edges = 2. * self.border(view);
        let least = match &view.kind {
            ViewKind::Button(it) if matches!(it.content, ButtonContent::Label { .. }) => {
                Least::Points(2. * PADDING)
            }
            ViewKind::TextInput(_) => self.content_of(view),
            ViewKind::Grid(_) if edges > 0. => Least::Points(0.),
            ViewKind::Container(it) => {
                let items = it.items.iter().filter(|item| self.shown(&item.view));
                let leasts = items.map(|item| match item.view.kind {
                    ViewKind::Grid(_) => self.content_in(item.size, &item.view),
                    _ => self.within(item.margin, self.least_of(item.size, &item.view, false)),
                });
                Least::Most(leasts.collect())
            }
            ViewKind::LinearLayout(it) if it.direction == Direction::Horizontal => {
                let items = self.items_of(view, it).into_iter();
                let leasts = items.map(|item| {
                    self.within(item.margin, self.least_of(item.size, &item.view, is_free))
                });
                Least::Most(leasts.collect())
            }
            ViewKind::LinearLayout(it) => {
                let items = self.items_of(view, it);
                let is_free = is_free && items.len() == 1;
                let items = items.into_iter().map(|item| {
                    let content = match item.size.height {
                        Dimension::Auto => self.content_of(&item.view),
                        _ => Least::Any,
                    };
                    let margin = within_reach(item.margin.top + item.margin.bottom);
                    match item.size.height {
                        Dimension::Points(_) if is_free => (Least::Any, content, margin),
                        _ => (
                            self.least_of(item.size, &item.view, is_free),
                            content,
                            margin,
                        ),
                    }
                });
                Least::Sum {
                    items: items.collect(),
                    gap: within_reach(it.spacing.max(0.)),
                }
            }
            _ => match within(view) {
                Some(content) => {
                    let is_button = is_button(view);
                    self.least(content, is_free && !is_button)
                }
                None => Least::Any,
            },
        };
        Least::Within(Box::new(least), edges)
    }

    /// What a view adds above others that keep their height: its words, without the padding of a
    /// button.
    fn content_of(&self, view: &'a View) -> Least {
        let less = match &view.kind {
            ViewKind::Button(it) => match &it.content {
                ButtonContent::Label { .. } => 2. * PADDING,
                ButtonContent::Layout { view, .. } => return self.content_of(view),
                _ => return Least::Any,
            },
            ViewKind::TextInput(it)
                if it.input_type != TextInputType::TextMultiline && self.is_told_no_width(view) =>
            {
                return Least::Points(10.);
            }
            ViewKind::Container(it) => {
                let items = it.items.iter().filter(|item| self.shown(&item.view));
                let items = items
                    .map(|item| self.within(item.margin, self.content_in(item.size, &item.view)));
                return Least::Within(
                    Box::new(Least::Most(items.collect())),
                    2. * self.border(view),
                );
            }
            ViewKind::LinearLayout(it) => {
                let items = self.items_of(view, it).into_iter();
                let items = items
                    .map(|item| self.within(item.margin, self.content_in(item.size, &item.view)));
                let items = items.collect::<Vec<_>>();
                let all = match it.direction {
                    Direction::Horizontal => Least::Most(items),
                    Direction::Vertical => Least::Sum {
                        items: items.into_iter().map(|it| (it, Least::Any, 0.)).collect(),
                        gap: within_reach(it.spacing.max(0.)),
                    },
                };
                return Least::Within(Box::new(all), 2. * self.border(view));
            }
            ViewKind::ScrollLayout(_)
            | ViewKind::Media(_)
            | ViewKind::IconView(_)
            | ViewKind::Empty => return Least::Any,
            _ => 0.,
        };
        let id = self.web.boxes.get(&view.id);
        id.map_or(Least::Any, |id| Least::Content { id: *id, less })
    }

    fn is_told_no_width(&self, view: &View) -> bool {
        let leaf = self
            .web
            .boxes
            .get(&view.id)
            .and_then(|id| self.web.leaves.get(id));
        leaf.is_some_and(|leaf| leaf.told.width == Dimension::Auto)
    }

    fn content_in(&self, size: Size, view: &'a View) -> Least {
        match size.height {
            Dimension::Points(height) => Least::Points(within_reach(height)),
            Dimension::Percent(_) => Least::Any,
            Dimension::Auto => self.content_of(view),
        }
    }

    fn within(&self, margin: Margin, least: Least) -> Least {
        Least::Within(Box::new(least), within_reach(margin.top + margin.bottom))
    }

    fn least_of(&self, size: Size, view: &'a View, is_free: bool) -> Least {
        match size.height {
            Dimension::Points(height) => Least::Points(within_reach(height)),
            Dimension::Percent(_) => Least::Any,
            Dimension::Auto
                if is_free
                    && matches!(&view.kind, ViewKind::TextInput(it) if it.input_type != TextInputType::TextMultiline) =>
            {
                Least::Points(10.)
            }
            Dimension::Auto => self.least(view, is_free && size.width == Dimension::Auto),
        }
    }
}

/// What a linear layout says to its items.
struct Around {
    is_column: bool,
    told: Told,
    is_wide: bool,
    is_full: bool,
    is_high_full: bool,
    is_scripted: bool,
    is_high_scripted: bool,
    is_block: bool,
    is_all_free: bool,
}

impl Told {
    /// The room beside and above the words of a label button.
    pub fn word_padding(self) -> (f32, f32) {
        let is_open = |size| match size {
            Dimension::Auto => true,
            Dimension::Percent(_) => !self.is_linear_item,
            Dimension::Points(_) => false,
        };
        let room = |is_open| if is_open { PADDING } else { 0. };
        (
            room(is_open(self.width) || self.is_scroll_content),
            room(is_open(self.height)),
        )
    }
}

/// The web draws a switch that is no toggle in a square, as an icon.
fn is_switch_in_a_square(view: &View) -> bool {
    let style = match &view.kind {
        ViewKind::Checkbox(it) => &it.style,
        ViewKind::RadioInput(it) => &it.style,
        _ => return false,
    };
    matches!(style, ToggleStyle::Switch { .. })
}

fn is_picture(view: &View) -> bool {
    matches!(&view.kind, ViewKind::Media(it) if it.media_type == MediaType::Image)
}

fn stack(has_height: bool) -> Layout {
    Layout {
        kind: Kind::Stack,
        width: FULL,
        height: if has_height { FULL } else { Length::Auto },
        ..Layout::default()
    }
}

fn down(position: VerticalPosition) -> Align {
    match position {
        VerticalPosition::Top => Align::Start,
        VerticalPosition::Center => Align::Center,
        VerticalPosition::Bottom => Align::End,
    }
}

/// Whether the cells of a grid just follow each other.
pub fn is_plain(state: &SceneState, node: NodeId, grid: &Grid) -> bool {
    let config = state.grid_config(node).unwrap_or(&grid.config);
    matches!(config.columns, GridColumns::Fixed { .. })
        && matches!(config.column_spacing, GridSpacing::Fixed { .. })
        && matches!(config.row_spacing, GridSpacing::Fixed { .. })
        && config
            .partial_row_position
            .is_none_or(|it| it == HorizontalPosition::Start)
        && config.content_position.is_none()
        && config.cell_aspect_ratio.is_none()
        && grid.header.is_none()
        && grid.footer.is_none()
        && !(grid.items.iter()).any(|item| matches!(item.size.height, Dimension::Percent(_)))
        && (0..grid.items.len()).all(|index| {
            let config = state.item_config(node, index);
            config.column_span.is_none_or(|it| it == 1) && config.column_start.is_none()
        })
}

/// Where a line starts is where the text does.
fn across(position: HorizontalPosition) -> Align {
    match position {
        HorizontalPosition::Start => Align::Start,
        HorizontalPosition::Center => Align::Center,
        HorizontalPosition::End => Align::End,
    }
}

fn is_known(side: Dimension) -> bool {
    matches!(side, Dimension::Points(_))
}
