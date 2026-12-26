//! Sizes boxes by the rules of CSS, as far as the Web SDK uses them for a scene.
//!
//! GPUI's own layout departs from them where a box is as wide as its content: it lets a row of
//! automatic width be wider than its room, has no `max-content` limit, and measures the rows of a
//! grid before it knows how wide the cells are.

use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Length {
    /// For a limit: none.
    #[default]
    Auto,
    Points(f32),
    /// Of the box around, where 1 is all of it.
    Part(f32),
    MaxContent,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Align {
    #[default]
    Stretch,
    Start,
    Center,
    End,
}

impl Align {
    /// How far from the start something is that leaves this much room.
    fn offset(self, room: f32) -> f32 {
        match self {
            Self::Stretch | Self::Start => 0.,
            Self::Center => room / 2.,
            Self::End => room,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Kind {
    /// Below each other, each as wide as the box.
    #[default]
    Block,
    Row,
    Column,
    /// All in the same cell, which is as large as the box.
    Stack,
    /// In cells of this many columns, row by row.
    Grid(usize),
    /// The same, but each column is as wide as what is in it.
    Columns(usize),
    /// Something that measures itself.
    Leaf,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sides {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Sides {
    pub fn all(width: f32) -> Self {
        Self {
            top: width,
            right: width,
            bottom: width,
            left: width,
        }
    }
    pub fn across(self) -> f32 {
        self.left + self.right
    }
    pub fn down(self) -> f32 {
        self.top + self.bottom
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub kind: Kind,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub margin: Sides,
    /// The padding and the border.
    pub padding: Sides,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Length,
    pub gap: f32,
    /// Between the rows of a grid.
    pub row_gap: f32,
    /// Where the children go across the direction of the box.
    pub align_items: Align,
    /// Where they go along it.
    pub justify: Align,
    pub align_self: Option<Align>,
    /// Across, in a stack.
    pub justify_self: Align,
    /// Whether a block has the box in a line of its own, as a browser does with a button.
    pub is_in_line: bool,
    /// Whether what does not fit is cut, so that the box can be smaller than its content.
    pub is_cut: bool,
    /// Whether the content does not say how high the box around becomes.
    pub is_unheard: bool,
    /// How wide the content is for each pixel of its height, when that is known.
    pub width_of_height: Option<f32>,
    /// The room that a bar at the side takes when the content is too high.
    pub bar_beside: f32,
    /// The room that a bar below takes when the content is too wide.
    pub bar_below: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            kind: Kind::Block,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            margin: Sides::default(),
            padding: Sides::default(),
            grow: 0.,
            shrink: 1.,
            basis: Length::Auto,
            gap: 0.,
            row_gap: 0.,
            align_items: Align::Stretch,
            justify: Align::Start,
            align_self: None,
            justify_self: Align::Stretch,
            is_in_line: false,
            is_cut: false,
            is_unheard: false,
            width_of_height: None,
            bar_beside: 0.,
            bar_below: 0.,
        }
    }
}

/// How a content breaks that is asked for its width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wish {
    /// Wherever it can.
    Least,
    /// Nowhere.
    Most,
}

/// What measures the leaves of a tree.
pub trait Measure {
    fn wish(&mut self, leaf: usize, wish: Wish) -> f32;
    fn height(&mut self, leaf: usize, width: f32) -> f32;
    /// How far below its top a leaf of this size has the first line that its letters stand on.
    fn baseline(&mut self, _leaf: usize, _width: f32, _height: f32) -> Option<f32> {
        None
    }
    /// The room that a line of a block keeps above and below what its letters stand on, even
    /// without a letter.
    fn line(&mut self) -> (f32, f32) {
        (0., 0.)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// How a box is laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Room {
    width: f32,
    /// Absent follows from the content.
    height: Option<f32>,
    /// Whether `height` counts for the parts of it that the children take.
    is_sure: bool,
    /// The limits of a height that follows from the content.
    least: f32,
    most: f32,
}

#[derive(Debug, Default)]
struct Flow {
    height: f32,
    children: Vec<(usize, f32, f32, f32, Room)>,
}

/// What is known of a box. It follows from the box and from what is in it, and from nothing else.
#[derive(Default)]
struct Known {
    least: Option<f32>,
    most: Option<f32>,
    flows: Vec<(Room, Rc<Flow>)>,
    /// Whether the bar at the side shows.
    has_bar: bool,
}

struct Node {
    layout: Layout,
    children: Vec<usize>,
}

#[derive(Default)]
struct Memo {
    known: Vec<Known>,
    /// The box around each.
    around: Vec<Option<usize>>,
    /// The boxes with a bar that nothing has counted with yet.
    new_bars: Vec<usize>,
}

impl Memo {
    /// Forgets what follows from the box.
    fn forget(&mut self, id: usize) {
        let mut next = Some(id);
        while let Some(id) = next {
            let known = &mut self.known[id];
            (known.least, known.most) = (None, None);
            known.flows.clear();
            next = self.around[id];
        }
    }

    /// Takes all bars away.
    fn begin(&mut self) {
        self.new_bars.clear();
        for id in 0..self.known.len() {
            if std::mem::take(&mut self.known[id].has_bar) {
                self.forget(id);
            }
        }
    }
}

/// Whether a browser gives content of this length a scroll bar in an area of this length. Both
/// count in whole pixels there.
pub fn is_too_long(content: f32, area: f32) -> bool {
    content > area + 0.01 && content.round() > area.round()
}

/// Boxes in boxes.
#[derive(Default)]
pub struct Tree {
    boxes: Vec<Node>,
    memo: Memo,
    /// Whether lines start at the right. Boxes are laid out as if they did not, and mirrored in
    /// the box around them.
    pub is_rtl: bool,
}

impl Tree {
    /// Adds a box around `children`, which the tree has already.
    pub fn add(&mut self, layout: Layout, children: Vec<usize>) -> usize {
        let id = self.boxes.len();
        for &child in &children {
            self.memo.around[child] = Some(id);
        }
        self.memo.known.push(Known::default());
        self.memo.around.push(None);
        self.boxes.push(Node { layout, children });
        id
    }

    pub fn layout(&self, id: usize) -> &Layout {
        &self.boxes[id].layout
    }

    pub fn children(&self, id: usize) -> &[usize] {
        &self.boxes[id].children
    }

    /// Changes a layout, and says whether that made a difference.
    pub fn change(&mut self, id: usize, change: impl FnOnce(&mut Layout)) -> bool {
        let layout = &mut self.boxes[id].layout;
        let old = *layout;
        change(layout);
        let is_new = *layout != old;
        if is_new {
            self.memo.forget(id);
        }
        is_new
    }

    /// Where each box is when `root` is as large as this. Boxes that are not in `root` are at 0.
    pub fn solve(
        &mut self,
        root: usize,
        width: f32,
        height: Option<f32>,
        measure: &mut dyn Measure,
    ) -> Vec<Place> {
        let room = Room {
            width,
            height,
            is_sure: height.is_some(),
            least: 0.,
            most: f32::INFINITY,
        };
        let mut places = vec![Place::default(); self.boxes.len()];
        let mut solver = Solver::new(self, measure);
        // A bar that shows makes its box wider, which is known only after a first try.
        let height = loop {
            let height = solver.flow(root, room).height;
            if solver.memo.new_bars.is_empty() {
                break height;
            }
            for id in std::mem::take(&mut solver.memo.new_bars) {
                solver.memo.forget(id);
            }
        };
        places[root] = Place {
            x: 0.,
            y: 0.,
            width,
            height,
        };
        solver.place(root, room, &mut places);
        places
    }

    /// How high `id` is at this width if nothing limits it.
    pub fn height(&mut self, id: usize, width: f32, measure: &mut dyn Measure) -> f32 {
        let room = Room {
            width,
            height: None,
            is_sure: false,
            least: 0.,
            most: f32::INFINITY,
        };
        Solver::new(self, measure).flow(id, room).height
    }

    /// How wide `id` wants to be, with its margins.
    pub fn wish(&mut self, id: usize, wish: Wish, measure: &mut dyn Measure) -> f32 {
        Solver::new(self, measure).wish_outside(id, wish)
    }
}

struct Solver<'a> {
    boxes: &'a [Node],
    is_rtl: bool,
    memo: &'a mut Memo,
    measure: &'a mut dyn Measure,
}

/// An item of a row or column on its way to its length along it.
struct Item {
    id: usize,
    margin: f32,
    basis: f32,
    /// The padding, which does not shrink.
    padding: f32,
    least: f32,
    most: f32,
    grow: f32,
    shrink: f32,
    length: f32,
    is_done: bool,
}

/// The room between two boxes of a block whose margins meet.
fn met(below: f32, above: f32) -> f32 {
    below.max(above).max(0.) + below.min(above).min(0.)
}

/// Shares `room` between the items by their factors to grow and to shrink.
fn share(items: &mut [Item], room: f32) {
    let wished: f32 = items.iter().map(|it| it.length + it.margin).sum();
    let grows = wished < room;
    for item in &mut *items {
        let factor = if grows { item.grow } else { item.shrink };
        item.is_done = factor == 0.
            || (grows && item.basis > item.length)
            || (!grows && item.basis < item.length);
    }
    let left = |items: &[Item]| {
        let taken = items
            .iter()
            .map(|it| it.margin + if it.is_done { it.length } else { it.basis });
        room - taken.sum::<f32>()
    };
    let at_first = left(items);
    while items.iter().any(|it| !it.is_done) {
        let open = || items.iter().filter(|it| !it.is_done);
        let mut free = left(items);
        let factors: f32 = open()
            .map(|it| if grows { it.grow } else { it.shrink })
            .sum();
        if factors < 1. && (at_first * factors).abs() < free.abs() {
            free = at_first * factors;
        }
        let weights: f32 = open().map(|it| it.shrink * (it.basis - it.padding)).sum();
        let mut off = 0.;
        let mut wanted = Vec::new();
        for item in items.iter() {
            let length = if item.is_done || free == 0. {
                item.basis
            } else if grows {
                item.basis + free * item.grow / factors
            } else if weights > 0. {
                item.basis + free * item.shrink * (item.basis - item.padding) / weights
            } else {
                item.basis
            };
            let limited = length.min(item.most).max(item.least).max(item.padding);
            if !item.is_done {
                off += limited - length;
            }
            wanted.push((length, limited));
        }
        for (item, (length, limited)) in items.iter_mut().zip(wanted) {
            if item.is_done {
                continue;
            }
            item.length = limited;
            // Written so that lengths that are no numbers come to an end as well.
            let is_off = off.abs() >= 1e-3;
            item.is_done =
                !is_off || (off > 0. && limited > length) || (off < 0. && limited < length);
        }
    }
}

impl<'a> Solver<'a> {
    fn new(tree: &'a mut Tree, measure: &'a mut dyn Measure) -> Self {
        tree.memo.begin();
        Self {
            boxes: &tree.boxes,
            is_rtl: tree.is_rtl,
            memo: &mut tree.memo,
            measure,
        }
    }

    fn layout(&self, id: usize) -> &Layout {
        &self.boxes[id].layout
    }

    fn place(&mut self, id: usize, room: Room, places: &mut [Place]) {
        let flow = self.flow(id, room);
        let around = places[id];
        for &(child, x, y, height, room) in &flow.children {
            let x = match self.is_rtl {
                true => around.width - x - room.width,
                false => x,
            };
            places[child] = Place {
                x: around.x + x,
                y: around.y + y,
                width: room.width,
                height,
            };
            self.place(child, room, places);
        }
    }

    fn width_of_height(&self, id: usize) -> Option<f32> {
        let only = match self.boxes[id].children[..] {
            [child] if self.layout(child).height == Length::Part(1.) => Some(child),
            _ => None,
        };
        let own = self.layout(id).width_of_height;
        own.or_else(|| self.width_of_height(only?))
    }

    /// The width that `id` wants for its content, with its padding.
    fn wish(&mut self, id: usize, wish: Wish) -> f32 {
        let known = &self.memo.known[id];
        let known = match wish {
            Wish::Least => known.least,
            Wish::Most => known.most,
        };
        if let Some(width) = known {
            return width;
        }
        let width = self.wish_of_content(id, wish);
        let known = &mut self.memo.known[id];
        match wish {
            Wish::Least => known.least = Some(width),
            Wish::Most => known.most = Some(width),
        }
        width
    }

    fn wish_of_content(&mut self, id: usize, wish: Wish) -> f32 {
        let boxes = self.boxes;
        let Node { layout, children } = &boxes[id];
        if let Length::Points(height) = layout.height
            && let Some(part) = self.width_of_height(id)
        {
            return part * height;
        }
        let width = match layout.kind {
            Kind::Leaf => self.measure.wish(id, wish),
            Kind::Row => {
                let mut sum = layout.gap * children.len().saturating_sub(1) as f32;
                for child in children {
                    sum += self.wish_in_row(*child, wish);
                }
                sum
            }
            Kind::Grid(columns) if wish == Wish::Least => layout.gap * (2 * columns - 1) as f32,
            Kind::Grid(columns) => {
                let mut widest = 0f32;
                for child in children {
                    widest = widest.max(self.wish_outside(*child, wish));
                }
                (widest + layout.gap) * columns as f32 - layout.gap
            }
            Kind::Columns(columns) => {
                let gaps = layout.gap * columns.saturating_sub(1) as f32;
                self.columns_of(id, columns).iter().sum::<f32>() + gaps
            }
            Kind::Block | Kind::Column | Kind::Stack => {
                let mut widest = 0f32;
                for child in children {
                    widest = widest.max(match (layout.kind, wish) {
                        (Kind::Stack, Wish::Least) => self.least_in_stack(*child),
                        _ => self.wish_outside(*child, wish),
                    });
                }
                widest
            }
        };
        let bar = match self.memo.known[id].has_bar {
            true => layout.bar_beside,
            false => 0.,
        };
        width + layout.padding.across() + bar
    }

    /// What `id` adds to the width of the box around it. A part of that box is no width there.
    fn wish_outside(&mut self, id: usize, wish: Wish) -> f32 {
        let boxes = self.boxes;
        let layout = &boxes[id].layout;
        let width = match layout.width {
            Length::Points(width) => width,
            Length::MaxContent => self.wish(id, Wish::Most),
            Length::Auto | Length::Part(_) => self.wish(id, wish),
        };
        let least = match layout.min_width {
            Length::Points(width) => width,
            Length::MaxContent => match layout.width {
                Length::Points(width) => width,
                _ => self.wish(id, Wish::Most),
            },
            _ => 0.,
        };
        let most = match layout.max_width {
            Length::Points(width) => width,
            _ => f32::INFINITY,
        };
        let least = least.max(layout.padding.across());
        width.min(most).max(least) + layout.margin.across()
    }

    /// The width that `id` needs in a stack. Its content is not asked if it may be 0 wide.
    fn least_in_stack(&mut self, id: usize) -> f32 {
        let boxes = self.boxes;
        let layout = &boxes[id].layout;
        let least = match (layout.width, layout.min_width) {
            (Length::Points(_), _) | (_, Length::Auto) => {
                return self.wish_outside(id, Wish::Least);
            }
            (_, Length::Points(least)) => least,
            _ => 0.,
        };
        least.max(layout.padding.across()) + layout.margin.across()
    }

    /// The same in a row, where the basis is the width if it is in points.
    fn wish_in_row(&mut self, id: usize, wish: Wish) -> f32 {
        let layout = self.layout(id);
        match layout.basis {
            Length::Points(basis) => basis.max(layout.padding.across()) + layout.margin.across(),
            _ => self.wish_outside(id, wish),
        }
    }

    fn width(&mut self, id: usize, length: Length, whole: f32) -> Option<f32> {
        match length {
            Length::Auto => None,
            Length::Points(width) => Some(width),
            Length::Part(part) => Some(part * whole),
            Length::MaxContent => Some(self.wish(id, Wish::Most)),
        }
    }

    /// The width of a child, which fills the box around it or is as wide as its content.
    fn width_in(&mut self, id: usize, whole: f32, fills: bool) -> f32 {
        let layout = *self.layout(id);
        let room = whole - layout.margin.across();
        let width = match self.width(id, layout.width, whole) {
            Some(width) => width,
            None if fills => room,
            None => {
                let most = self.wish(id, Wish::Most);
                match room < most {
                    true => room.max(self.wish(id, Wish::Least)).min(most),
                    false => most,
                }
            }
        };
        let most = self
            .width(id, layout.max_width, whole)
            .unwrap_or(f32::INFINITY);
        let least = self.width(id, layout.min_width, whole).unwrap_or(0.);
        width.min(most).max(least).max(layout.padding.across())
    }

    /// The room of a child in a box of this height, if parts of that height count.
    fn room_in(&self, id: usize, width: f32, whole: Option<f32>) -> Room {
        let layout = self.layout(id);
        let points = |length| match length {
            Length::Points(height) => Some(height),
            Length::Part(part) => whole.map(|whole| part * whole),
            Length::Auto | Length::MaxContent => None,
        };
        let least = points(layout.min_height)
            .unwrap_or(0.)
            .max(layout.padding.down());
        let most = points(layout.max_height)
            .unwrap_or(f32::INFINITY)
            .max(least);
        let height = points(layout.height).map(|height| height.clamp(least, most));
        Room {
            width,
            height,
            is_sure: height.is_some(),
            least,
            most,
        }
    }

    fn flow(&mut self, id: usize, room: Room) -> Rc<Flow> {
        let known = self.memo.known[id]
            .flows
            .iter()
            .find(|(known, _)| *known == room);
        if let Some((_, flow)) = known {
            return flow.clone();
        }
        let mut flow = self.flow_beside(id, room, 0.);
        if self.layout(id).bar_beside > 0. {
            let bottom = flow
                .children
                .iter()
                .map(|it| it.2 + it.3)
                .fold(0., f32::max);
            let padding = self.layout(id).padding;
            if is_too_long(bottom - padding.top, flow.height - padding.down()) {
                flow = self.flow_beside(id, room, self.layout(id).bar_beside);
                if !std::mem::replace(&mut self.memo.known[id].has_bar, true) {
                    self.memo.new_bars.push(id);
                }
            }
        }
        let flow = Rc::new(flow);
        self.memo.known[id].flows.push((room, flow.clone()));
        flow
    }

    fn flow_beside(&mut self, id: usize, room: Room, bar: f32) -> Flow {
        let layout = *self.layout(id);
        let inside = Room {
            width: (room.width - layout.padding.across() - bar).max(0.),
            height: room
                .height
                .map(|height| (height - layout.padding.down()).max(0.)),
            least: (room.least - layout.padding.down()).max(0.),
            most: (room.most - layout.padding.down()).max(0.),
            ..room
        };
        let edges = layout.padding.across();
        let is_too_wide = layout.bar_below > 0.
            && is_too_long(self.wish(id, Wish::Least) - edges, room.width - edges);
        let below = if is_too_wide { layout.bar_below } else { 0. };
        let inside = Room {
            height: inside.height.map(|height| (height - below).max(0.)),
            least: (inside.least - below).max(0.),
            most: (inside.most - below).max(0.),
            ..inside
        };
        let mut flow = match layout.kind {
            Kind::Leaf => {
                let height = inside.height.unwrap_or_else(|| match layout.is_unheard {
                    true => 0.,
                    false => self.measure.height(id, inside.width),
                });
                Flow {
                    height,
                    children: Vec::new(),
                }
            }
            Kind::Block => self.block(id, inside),
            Kind::Row => self.row(id, &layout, inside),
            Kind::Column => self.column(id, &layout, inside),
            Kind::Stack => self.stack(id, inside),
            Kind::Grid(columns) => {
                // On the web a cell is two columns with a gap between them.
                let gaps = layout.gap * (2 * columns - 1) as f32;
                let width = (inside.width - gaps).max(0.) / columns as f32 + layout.gap;
                self.grid(id, &vec![width; columns], &layout)
            }
            Kind::Columns(columns) => {
                let columns = self.columns_of(id, columns);
                self.grid(id, &columns, &layout)
            }
        };
        // Content without a height is nothing to scroll to.
        let below = if flow.height > 0. { below } else { 0. };
        flow.height = inside
            .height
            .unwrap_or(flow.height.min(inside.most).max(inside.least))
            + layout.padding.down()
            + below;
        for child in &mut flow.children {
            child.1 += layout.padding.left;
            child.2 += layout.padding.top;
        }
        flow
    }

    fn block(&mut self, id: usize, room: Room) -> Flow {
        let mut flow = Flow::default();
        let mut below = 0.;
        for &child in &self.boxes[id].children {
            let margin = self.layout(child).margin;
            let width = self.width_in(child, room.width, true);
            let inside = self.room_in(child, width, room.height.filter(|_| room.is_sure));
            let height = self.flow(child, inside).height;
            flow.height += met(below, margin.top);
            let (above, line) = match self.layout(child).is_in_line {
                true => {
                    let base = self.baseline(child, inside).unwrap_or(height);
                    let (above, below) = self.measure.line();
                    let above = above.max(base);
                    (above - base, above + below.max(height - base))
                }
                false => (0., height),
            };
            flow.children
                .push((child, margin.left, flow.height + above, height, inside));
            flow.height += line;
            below = margin.bottom;
        }
        flow.height += below;
        flow
    }

    /// How far below the top of a box its first letters stand. A box without any has none.
    fn baseline(&mut self, id: usize, room: Room) -> Option<f32> {
        let layout = *self.layout(id);
        let flow = self.flow(id, room);
        if layout.kind == Kind::Leaf {
            let width = room.width - layout.padding.across();
            let height = flow.height - layout.padding.down();
            let base = self.measure.baseline(id, width, height)?;
            return Some(layout.padding.top + base);
        }
        flow.children
            .iter()
            .find_map(|&(child, _, y, height, room)| {
                let base = self.baseline(child, room);
                // In a block only letters count, and a button. Else it is the first item, whatever it is.
                let is_line = layout.kind != Kind::Block || self.layout(child).is_in_line;
                Some(y + base.or_else(|| is_line.then_some(height))?)
            })
    }

    fn stack(&mut self, id: usize, room: Room) -> Flow {
        let children = self.boxes[id].children.as_slice();
        let mut wide = room.width;
        for &child in children {
            wide = wide.max(self.least_in_stack(child));
        }
        let widths: Vec<f32> = children
            .iter()
            .map(|&child| {
                let fills = self.layout(child).justify_self == Align::Stretch;
                self.width_in(child, wide, fills)
            })
            .collect();
        let high = room.height.unwrap_or_else(|| {
            let mut high = 0f32;
            for (&child, &width) in children.iter().zip(&widths) {
                let inside = self.room_in(child, width, None);
                high = high.max(self.flow(child, inside).height + self.layout(child).margin.down());
            }
            high
        });
        let mut flow = Flow {
            height: high,
            children: Vec::new(),
        };
        for (&child, &width) in children.iter().zip(&widths) {
            let layout = *self.layout(child);
            let mut inside = self.room_in(child, width, Some(high));
            let align = layout.align_self.unwrap_or(Align::Stretch);
            if align == Align::Stretch && layout.height == Length::Auto {
                let height = (high - layout.margin.down())
                    .min(inside.most)
                    .max(inside.least);
                inside.height = Some(height);
                inside.is_sure = true;
            }
            let height = self.flow(child, inside).height;
            let x = layout
                .justify_self
                .offset(wide - width - layout.margin.across());
            let y = align.offset(high - height - layout.margin.down());
            flow.children.push((
                child,
                x + layout.margin.left,
                y + layout.margin.top,
                height,
                inside,
            ));
        }
        flow
    }

    /// How wide the columns of a grid are for what is in them. The gap in a cell is always there.
    fn columns_of(&mut self, id: usize, columns: usize) -> Vec<f32> {
        let boxes = self.boxes;
        let mut widths = vec![boxes[id].layout.gap; columns];
        for (index, child) in boxes[id].children.iter().enumerate() {
            let width = self.wish_outside(*child, Wish::Most);
            let widest = &mut widths[index % columns];
            *widest = widest.max(width);
        }
        widths
    }

    fn grid(&mut self, id: usize, columns: &[f32], layout: &Layout) -> Flow {
        let mut flow = Flow::default();
        for (index, row) in self.boxes[id].children.chunks(columns.len()).enumerate() {
            if index > 0 {
                flow.height += layout.row_gap;
            }
            let mut high = 0f32;
            for (&child, &width) in row.iter().zip(columns) {
                let inside = self.room_in(child, width, None);
                high = high.max(self.flow(child, inside).height);
            }
            let mut x = 0.;
            for (&child, &width) in row.iter().zip(columns) {
                let mut inside = self.room_in(child, width, None);
                inside.height = Some(high);
                inside.is_sure = true;
                self.flow(child, inside);
                flow.children.push((child, x, flow.height, high, inside));
                x += width + layout.gap;
            }
            flow.height += high;
        }
        flow
    }

    fn row(&mut self, id: usize, layout: &Layout, room: Room) -> Flow {
        let children = self.boxes[id].children.as_slice();
        let whole = room.height.filter(|_| room.is_sure);
        let gaps = layout.gap * children.len().saturating_sub(1) as f32;
        let mut items = Vec::new();
        let mut asks_words = false;
        for &child in children {
            let own = *self.layout(child);
            let said = self.width(child, own.width, room.width);
            let basis = match own.basis {
                Length::Auto => said,
                basis => self.width(child, basis, room.width),
            };
            let basis = basis
                .unwrap_or_else(|| self.wish(child, Wish::Most))
                .max(own.padding.across());
            let most = self
                .width(child, own.max_width, room.width)
                .unwrap_or(f32::INFINITY);
            let least = self.width(child, own.min_width, room.width);
            // Words are asked only where it counts, as that means to break them.
            asks_words |= least.is_none() && !own.is_cut && own.basis != Length::Auto;
            asks_words |= basis > most;
            let least = least.unwrap_or(0.);
            items.push(Item {
                id: child,
                margin: own.margin.across(),
                basis,
                padding: own.padding.across(),
                least,
                most,
                grow: own.grow,
                shrink: own.shrink,
                length: basis.min(most).max(least),
                is_done: false,
            });
        }
        let taken: f32 = items.iter().map(|it| it.length + it.margin).sum();
        if asks_words || taken > room.width - gaps + 1e-3 {
            for item in &mut items {
                let own = *self.layout(item.id);
                if own.min_width != Length::Auto || own.is_cut {
                    continue;
                }
                let said = self.width(item.id, own.width, room.width);
                item.least = (self.wish(item.id, Wish::Least))
                    .min(said.unwrap_or(f32::INFINITY))
                    .min(item.most);
                item.length = item.length.max(item.least);
            }
        }
        share(&mut items, room.width - gaps);
        let mut high = 0f32;
        for item in &items {
            let inside = self.room_in(item.id, item.length, whole);
            high = high.max(self.flow(item.id, inside).height + self.layout(item.id).margin.down());
        }
        let line = room.height.unwrap_or(high.min(room.most).max(room.least));
        let taken: f32 = items.iter().map(|it| it.length + it.margin).sum();
        let mut x = layout.justify.offset(room.width - gaps - taken);
        let mut flow = Flow {
            height: line,
            children: Vec::new(),
        };
        for item in items {
            let own = *self.layout(item.id);
            let mut inside = self.room_in(item.id, item.length, whole);
            let align = own.align_self.unwrap_or(layout.align_items);
            if align == Align::Stretch && own.height == Length::Auto {
                let height = line - own.margin.down();
                inside.height = Some(height.min(inside.most).max(inside.least));
                inside.is_sure = true;
            }
            let height = self.flow(item.id, inside).height;
            let y = align.offset(line - height - own.margin.down());
            flow.children.push((
                item.id,
                x + own.margin.left,
                y + own.margin.top,
                height,
                inside,
            ));
            x += item.length + item.margin + layout.gap;
        }
        flow
    }

    fn column(&mut self, id: usize, layout: &Layout, room: Room) -> Flow {
        let children = self.boxes[id].children.as_slice();
        let whole = room.height.filter(|_| room.is_sure);
        let gaps = layout.gap * children.len().saturating_sub(1) as f32;
        let mut items = Vec::new();
        let mut rooms = Vec::new();
        for &child in children {
            let own = *self.layout(child);
            let align = own.align_self.unwrap_or(layout.align_items);
            let width = self.width_in(child, room.width, align == Align::Stretch);
            let inside = self.room_in(child, width, whole);
            let part = |length| match length {
                Length::Points(height) => Some(height),
                Length::Part(part) => whole.map(|whole| part * whole),
                Length::Auto | Length::MaxContent => None,
            };
            let said = part(own.height);
            let content = |solver: &mut Self| {
                let free = Room {
                    height: None,
                    is_sure: false,
                    least: 0.,
                    most: f32::INFINITY,
                    ..inside
                };
                solver.flow(child, free).height
            };
            let basis = part(own.basis)
                .or(said)
                .unwrap_or_else(|| content(self))
                .max(own.padding.down());
            let least = match part(own.min_height) {
                Some(least) => least,
                None if own.is_cut || own.min_height != Length::Auto => 0.,
                None => content(self)
                    .min(said.unwrap_or(f32::INFINITY))
                    .min(inside.most),
            };
            items.push(Item {
                id: child,
                margin: own.margin.down(),
                basis,
                padding: own.padding.down(),
                least,
                most: inside.most,
                grow: own.grow,
                shrink: own.shrink,
                length: basis.min(inside.most).max(least),
                is_done: false,
            });
            rooms.push((inside, align));
        }
        let taken =
            |items: &[Item]| items.iter().map(|it| it.length + it.margin).sum::<f32>() + gaps;
        let high = room
            .height
            .unwrap_or_else(|| taken(&items).min(room.most).max(room.least));
        share(&mut items, high - gaps);
        let mut y = layout.justify.offset(high - taken(&items));
        let mut flow = Flow {
            height: high,
            children: Vec::new(),
        };
        for (item, (mut inside, align)) in items.into_iter().zip(rooms) {
            let own = *self.layout(item.id);
            let is_said = !matches!(own.basis, Length::Auto | Length::Part(_));
            inside.height = Some(item.length);
            inside.is_sure = whole.is_some() || is_said;
            if inside.is_sure
                && own.width == Length::Auto
                && align != Align::Stretch
                && let Some(part) = self.width_of_height(item.id)
            {
                let room = room.width - own.margin.across();
                inside.width = room.min(part * item.length);
            }
            self.flow(item.id, inside);
            let x = align.offset(room.width - inside.width - own.margin.across());
            flow.children.push((
                item.id,
                x + own.margin.left,
                y + own.margin.top,
                item.length,
                inside,
            ));
            y += item.length + item.margin + layout.gap;
        }
        flow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many words of 40 by 10 each leaf has.
    struct Words(Vec<usize>);

    impl Measure for Words {
        fn wish(&mut self, leaf: usize, wish: Wish) -> f32 {
            match wish {
                Wish::Least => 40.,
                Wish::Most => 40. * self.0[leaf] as f32,
            }
        }
        fn height(&mut self, leaf: usize, width: f32) -> f32 {
            let in_row = (width / 40.).floor().max(1.);
            (self.0[leaf] as f32 / in_row).ceil() * 10.
        }
    }

    #[derive(Default)]
    struct Boxes {
        tree: Tree,
        words: Vec<usize>,
    }

    impl Boxes {
        fn words(&mut self, count: usize, layout: Layout) -> usize {
            self.words.push(count);
            let kind = Kind::Leaf;
            self.tree.add(Layout { kind, ..layout }, vec![])
        }
        fn around(&mut self, layout: Layout, children: Vec<usize>) -> usize {
            self.words.push(0);
            self.tree.add(layout, children)
        }
        /// The place of each box as x, y, width and height.
        fn solve(mut self, width: f32, height: Option<f32>) -> Vec<[f32; 4]> {
            let root = self.words.len() - 1;
            let places = self
                .tree
                .solve(root, width, height, &mut Words(self.words.clone()));
            let place = |it: Place| [it.x, it.y, it.width, it.height];
            places.into_iter().map(place).collect()
        }
    }

    fn wide(width: Length) -> Layout {
        Layout {
            width,
            ..Layout::default()
        }
    }

    fn of(kind: Kind) -> Layout {
        Layout {
            kind,
            ..Layout::default()
        }
    }

    #[test]
    fn items_of_a_row_shrink_by_their_size_but_not_below_their_words() {
        let mut boxes = Boxes::default();
        let first = boxes.words(5, Layout::default());
        let second = boxes.words(1, wide(Length::Points(100.)));
        boxes.around(of(Kind::Row), vec![first, second]);
        let places = boxes.solve(150., None);
        assert_eq!(places[0], [0., 0., 100., 30.]);
        assert_eq!(places[1], [100., 0., 50., 30.]);

        let mut boxes = Boxes::default();
        let first = boxes.words(5, Layout::default());
        let second = boxes.words(1, wide(Length::Points(100.)));
        boxes.around(of(Kind::Row), vec![first, second]);
        let places = boxes.solve(90., None);
        assert_eq!([places[0][2], places[1][2]], [50., 40.]);
    }

    /// GPUI lets this row be as wide as its longest line, whatever its room is.
    #[test]
    fn a_row_of_automatic_width_ends_with_its_room() {
        for (room, width, height) in [(300., 200., 10.), (120., 120., 20.)] {
            let mut boxes = Boxes::default();
            let words = boxes.words(5, wide(Length::Part(1.)));
            let row = boxes.around(of(Kind::Row), vec![words]);
            let column = Layout {
                align_items: Align::Start,
                ..of(Kind::Column)
            };
            boxes.around(column, vec![row]);
            let places = boxes.solve(room, None);
            assert_eq!(places[row], [0., 0., width, height]);
        }
    }

    #[test]
    fn a_part_of_an_unknown_height_is_automatic() {
        for (known, height) in [(None, 10.), (Some(80.), 40.)] {
            let mut boxes = Boxes::default();
            let half = Layout {
                height: Length::Part(0.5),
                ..Layout::default()
            };
            let words = boxes.words(1, half);
            boxes.around(of(Kind::Block), vec![words]);
            assert_eq!(boxes.solve(100., known)[words][3], height);
        }
    }

    #[test]
    fn a_bar_takes_room_only_where_the_content_is_too_high() {
        for (height, width) in [(20., 65.), (30., 80.)] {
            let mut boxes = Boxes::default();
            let words = boxes.words(6, Layout::default());
            let area = Layout {
                is_cut: true,
                bar_beside: 15.,
                ..of(Kind::Block)
            };
            boxes.around(area, vec![words]);
            assert_eq!(boxes.solve(80., Some(height))[words][2], width);
        }
    }

    #[test]
    fn rows_of_a_grid_are_as_high_as_the_words_in_their_columns() {
        let mut boxes = Boxes::default();
        let cells = [3, 1, 2].map(|count| boxes.words(count, Layout::default()));
        let grid = Layout {
            gap: 10.,
            row_gap: 5.,
            ..of(Kind::Grid(2))
        };
        boxes.around(grid, cells.to_vec());
        let places = boxes.solve(170., None);
        assert_eq!(places[0], [0., 0., 80., 20.]);
        assert_eq!(places[1], [90., 0., 80., 20.]);
        assert_eq!(places[2], [0., 25., 80., 10.]);
    }

    #[test]
    fn from_right_to_left_each_box_is_mirrored_in_the_one_around() {
        let mut boxes = Boxes::default();
        boxes.tree.is_rtl = true;
        let first = boxes.words(1, wide(Length::Points(40.)));
        let second = boxes.words(1, wide(Length::Points(60.)));
        boxes.around(of(Kind::Row), vec![first, second]);
        let places = boxes.solve(200., None);
        assert_eq!([places[0][0], places[1][0]], [160., 100.]);
    }
}
