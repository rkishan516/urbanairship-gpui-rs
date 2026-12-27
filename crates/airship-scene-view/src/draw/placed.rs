//! Lays a scene out as a browser does.
//!
//! GPUI's own layout differs from a browser's where sizes follow from content and are parts of
//! each other at once. So [`WebTree`] says where each view goes, and GPUI only says how large
//! words, pictures and fields want to be. A view is a layout of its own in GPUI, which gets its
//! place when it is prepainted.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;

use airship_layout::model::{
    ButtonContent, ButtonImage, Dimension, GridItem, NodeId, View, ViewKind,
};
use airship_ui::{Layer, ScrollbarWidth};
use gpui::{
    AnyElement, App, AvailableSpace, Axis, Bounds, ContentMask, Context, Display, Edges, Element,
    ElementId, GlobalElementId, Hitbox, InspectorElementId, IntoElement, LayoutId, Length, Pixels,
    Point, Position, Size, Style, WeakEntity, Window, point, px, relative, size,
};

use super::choice::line_of_page;
use super::css::{Measure, Place, Sides, Wish, is_too_long};
use super::panel_room::{self, PanelRoom, PanelScroll};
use super::rows::mask_of;
use super::web_tree::{Leaf, Told, Ways, WebTree};
use crate::scene_view::SceneView;
use crate::style::{Extent, Fill, Slot};

/// What the layout of a scene keeps from frame to frame, and while it is drawn.
#[derive(Default)]
pub(crate) struct GridWidths {
    /// How wide each grid was drawn last.
    grids: HashMap<NodeId, Drawn>,
    /// The same for each view with a layout of its own.
    rooms: HashMap<NodeId, Drawn>,
    scene: SceneWidth,
    /// Where the panel of the scene is, and how wide the line around it, until its layout takes it.
    panel: Option<(PanelRoom, Pixels)>,
    current: Option<Current>,
}

/// How wide a scene is before GPUI lays it out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SceneWidth {
    /// This wide, or as wide as its content if that is less.
    Known(f32),
    /// As wide as its host makes it, in a window of this width.
    OfHost(f32),
}

impl Default for SceneWidth {
    fn default() -> Self {
        Self::OfHost(0.)
    }
}

impl SceneWidth {
    fn points(self) -> f32 {
        match self {
            Self::Known(width) | Self::OfHost(width) => width,
        }
    }
}

/// How wide a view became, and how wide the scene was then.
#[derive(Clone, Copy, PartialEq)]
struct Drawn {
    width: f32,
    scene: f32,
}

impl Drawn {
    /// Most views end at a fixed distance from the edge of the scene.
    fn width_in(self, scene: SceneWidth) -> f32 {
        (self.width + scene.points() - self.scene).max(0.)
    }
}

/// The layout that views are drawn for.
#[derive(Clone)]
struct Current {
    plan: Rc<Plan>,
    /// The box that the next view lies in.
    around: usize,
}

impl GridWidths {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self, scene: SceneWidth, panel: PanelRoom, border: Pixels) {
        self.scene = scene;
        self.panel = Some((panel, border));
    }

    pub fn get(&self, node: NodeId) -> Option<f32> {
        Some(self.grids.get(&node)?.width_in(self.scene))
    }

    /// Whether the grid was drawn this wide in a scene of this width.
    pub fn is_drawn(&self, node: NodeId, width: f32) -> bool {
        self.grids.get(&node).is_some_and(|drawn| {
            drawn.scene == self.scene.points() && (drawn.width - width).abs() < 0.5
        })
    }

    pub fn insert(&mut self, node: NodeId, width: f32) {
        let scene = self.scene.points();
        self.grids.insert(node, Drawn { width, scene });
    }

    fn room(&self, node: NodeId) -> f32 {
        match (self.scene, self.rooms.get(&node)) {
            (SceneWidth::Known(width), _) if self.current.is_none() => width,
            (scene, Some(drawn)) => drawn.width_in(scene),
            (scene, None) => scene.points(),
        }
    }

    /// Whether the view was not known to be this wide.
    fn insert_room(&mut self, node: NodeId, width: f32) -> bool {
        let scene = self.scene.points();
        let drawn = Drawn { width, scene };
        self.rooms.insert(node, drawn) != Some(drawn)
    }
}

/// The layout of a view that GPUI measures.
struct Measured {
    id: LayoutId,
    /// How large the layout became. GPUI itself only tells whole pixels.
    size: Rc<Cell<Size<f32>>>,
}

/// Puts `content` in a layout that says exactly how large it becomes.
fn request_measured(content: LayoutId, window: &mut Window, cx: &mut App) -> Measured {
    let known = Rc::new(Cell::new(Size::default()));
    let zero = Length::Definite(px(0.).into());
    let probe = Style {
        position: Position::Absolute,
        inset: Edges::all(zero),
        ..Style::default()
    };
    let whole = known.clone();
    let probe = window.request_measured_layout(probe, move |_, room, _, _| {
        if let AvailableSpace::Definite(width) = room.width
            && let AvailableSpace::Definite(height) = room.height
        {
            whole.set(Size::new(width.into(), height.into()));
        }
        Size::default()
    });
    let around = Style {
        display: Display::Block,
        size: size(Length::Auto, relative(1.).into()),
        ..Style::default()
    };
    let id = window.request_layout(around, [content, probe], cx);
    Measured { id, size: known }
}

/// The first row of the words in a view.
#[derive(Debug, Clone, Copy)]
pub(super) struct FirstRow {
    /// How high the rows are together, which are in the middle of the view. Absent is as high as
    /// the view wants to be.
    pub height: Option<f32>,
    /// How far below the top of the row its letters stand.
    pub base: f32,
}

/// Where the views of one layout go.
struct Plan {
    web: RefCell<WebTree>,
    root: usize,
    boxes: HashMap<NodeId, usize>,
    cells: HashMap<NodeId, usize>,
    leaves: HashMap<usize, Leaf>,
    outers: HashMap<usize, usize>,
    /// How high the box around each button with words is, once that has its place.
    outer_heights: RefCell<HashMap<usize, Rc<Cell<Option<Pixels>>>>>,
    /// The room around what GPUI measures that the layout adds.
    paddings: HashMap<usize, Sides>,
    measured: RefCell<HashMap<NodeId, Rc<Measured>>>,
    /// What GPUI said about the leaves in this frame.
    leasts: RefCell<HashMap<usize, f32>>,
    /// The sizes of the leaves whose rows do not break.
    mosts: RefCell<HashMap<usize, Size<f32>>>,
    heights: RefCell<HashMap<(usize, u32), f32>>,
    in_one_row: RefCell<HashSet<NodeId>>,
    has_lines: bool,
    /// Where the letters of the leaves stand, if that counts.
    rows: RefCell<HashMap<NodeId, FirstRow>>,
    /// The room above and below what the letters of the page stand on.
    line: Cell<(f32, f32)>,
    places: RefCell<Vec<Place>>,
    /// Where the boxes are in the window.
    origins: RefCell<HashMap<usize, Point<Pixels>>>,
    /// The width that the places are for, the height if it is not that of the content, and how
    /// high the layout can be.
    room: Cell<Option<(f32, Option<f32>, f32)>>,
}

impl Plan {
    fn new(mut web: WebTree) -> Self {
        let leaves = web.leaves.keys();
        let paddings = leaves.map(|id| (*id, web.tree.layout(*id).padding));
        Self {
            paddings: paddings.collect(),
            root: web.root,
            boxes: std::mem::take(&mut web.boxes),
            cells: std::mem::take(&mut web.cells),
            leaves: std::mem::take(&mut web.leaves),
            outers: std::mem::take(&mut web.outers),
            outer_heights: RefCell::default(),
            measured: RefCell::default(),
            leasts: RefCell::default(),
            mosts: RefCell::default(),
            heights: RefCell::default(),
            in_one_row: RefCell::default(),
            has_lines: web.has_lines,
            web: RefCell::new(web),
            rows: RefCell::default(),
            line: Cell::default(),
            places: RefCell::default(),
            origins: RefCell::default(),
            room: Cell::default(),
        }
    }

    /// `high` is how high the layout can be, unless the window says it.
    fn solve(
        &self,
        (width, height): (f32, Option<f32>),
        high: Option<f32>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let around = window.viewport_size().height.into();
        let high = high.unwrap_or(around);
        let room = Some((width, height, high));
        if self.room.replace(room) == room {
            return;
        }
        let mut gauge = self.gauge(window, cx);
        let places = (self.web.borrow_mut()).solve((width, height), (high, around), &mut gauge);
        *self.places.borrow_mut() = places;
    }

    fn gauge<'a>(&'a self, window: &'a mut Window, cx: &'a mut App) -> Gauge<'a> {
        Gauge {
            plan: self,
            window,
            cx,
        }
    }

    fn place(&self, id: usize) -> Place {
        self.places.borrow().get(id).copied().unwrap_or_default()
    }

    /// Whether the content of a scroll layout is longer than the layout.
    fn scrolls(&self, id: usize, axis: Axis) -> Option<bool> {
        let web = self.web.borrow();
        let content = self.place(*web.tree.children(id).first()?);
        let (area, padding) = (self.place(id), web.tree.layout(id).padding);
        Some(match axis {
            Axis::Horizontal => is_too_long(content.width, area.width - padding.across()),
            Axis::Vertical => is_too_long(content.height, area.height - padding.down()),
        })
    }

    /// The bounds of a box in the window, from where the one around it is.
    fn bounds(&self, id: usize, around: usize) -> Bounds<Pixels> {
        let (place, outer) = (self.place(id), self.place(around));
        let origin = self.origins.borrow().get(&around).copied();
        let away = point(px(place.x - outer.x), px(place.y - outer.y));
        Bounds::new(origin.unwrap_or_default() + away, extent(place))
    }
}

fn extent(place: Place) -> Size<Pixels> {
    size(px(place.width), px(place.height))
}

/// The width that a browser gives to a drawing without a size.
const DRAWING: f32 = 300.;

/// Measures the leaves of a layout with GPUI.
struct Gauge<'a> {
    plan: &'a Plan,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Gauge<'_> {
    fn measure(&mut self, leaf: usize, width: AvailableSpace) -> Size<f32> {
        let told = self.plan.leaves.get(&leaf).map(|it| it.told);
        // What draws itself can be wider the higher it is, as the dots of a pager.
        let height = match told {
            Some(Told {
                height: Dimension::Points(height),
                is_in_block: false,
                ..
            }) => AvailableSpace::Definite(px(height as f32)),
            _ => AvailableSpace::MaxContent,
        };
        self.measure_in(leaf, size(width, height))
    }

    fn measure_in(&mut self, leaf: usize, room: Size<AvailableSpace>) -> Size<f32> {
        let node = self.plan.leaves.get(&leaf).map(|it| it.node);
        let measured = node.and_then(|it| self.plan.measured.borrow().get(&it).cloned());
        let Some(measured) = measured else {
            return Size::default();
        };
        self.window.compute_layout(measured.id, room, self.cx);
        measured.size.get()
    }
}

impl Gauge<'_> {
    /// How large a leaf is without its padding when nothing breaks its rows.
    fn most(&mut self, leaf: usize) -> Size<f32> {
        if let Some(known) = self.plan.mosts.borrow().get(&leaf) {
            return *known;
        }
        let padding = self.plan.paddings[&leaf];
        let whole = self.measure(leaf, AvailableSpace::MaxContent);
        let most = size(
            (whole.width - padding.across()).max(0.),
            (whole.height - padding.down()).max(0.),
        );
        self.plan.mosts.borrow_mut().insert(leaf, most);
        most
    }
}

impl Measure for Gauge<'_> {
    fn wish(&mut self, leaf: usize, wish: Wish) -> f32 {
        let known = self.plan.leaves.get(&leaf);
        if known.is_some_and(|it| it.drawing.is_some()) {
            return match wish {
                Wish::Least => 0.,
                Wish::Most => DRAWING,
            };
        }
        if wish == Wish::Most {
            return self.most(leaf).width;
        }
        if let Some(least) = self.plan.leasts.borrow().get(&leaf) {
            return *least;
        }
        let is_field = known.is_some_and(|it| it.is_field);
        let has_one_row = known.is_some_and(|it| self.plan.in_one_row.borrow().contains(&it.node));
        let least = match (is_field, has_one_row) {
            (true, _) => 0.,
            (_, true) => self.most(leaf).width,
            _ => {
                let width = self.measure(leaf, AvailableSpace::MinContent).width;
                let edges = self.plan.paddings[&leaf].across();
                (width - edges).max(0.).min(self.most(leaf).width)
            }
        };
        self.plan.leasts.borrow_mut().insert(leaf, least);
        least
    }

    fn height(&mut self, leaf: usize, width: f32) -> f32 {
        let key = (leaf, width.to_bits());
        if let Some(known) = self.plan.heights.borrow().get(&key) {
            return *known;
        }
        if let Some(shape) = self.plan.leaves.get(&leaf).and_then(|it| it.drawing) {
            return width * shape.min(1.);
        }
        let padding = self.plan.paddings[&leaf];
        let room = AvailableSpace::Definite(px(width + padding.across()));
        let is_words = self.plan.leaves.get(&leaf).is_some_and(|it| it.is_words);
        let most = self.plan.mosts.borrow().get(&leaf).copied();
        let height = match most.filter(|most| is_words && most.width <= width) {
            Some(most) => most.height,
            None => (self.measure(leaf, room).height - padding.down()).max(0.),
        };
        self.plan.heights.borrow_mut().insert(key, height);
        height
    }

    fn baseline(&mut self, leaf: usize, width: f32, height: f32) -> Option<f32> {
        let node = self.plan.leaves.get(&leaf)?.node;
        let row = *self.plan.rows.borrow().get(&node)?;
        let rows = row.height.unwrap_or_else(|| {
            let padding = self.plan.paddings[&leaf];
            let width = AvailableSpace::Definite(px(width + padding.across()));
            let room = size(width, AvailableSpace::MaxContent);
            self.measure_in(leaf, room).height - padding.down()
        });
        Some((height - rows) / 2. + row.base)
    }

    fn line(&mut self) -> (f32, f32) {
        self.plan.line.get()
    }
}

type DrawView = fn(
    &mut SceneView,
    &Arc<View>,
    Slot,
    &mut Window,
    &mut Context<SceneView>,
) -> Option<AnyElement>;

impl SceneView {
    /// Draws a view where the layout around it puts it. One that has no part in a layout begins
    /// its own.
    pub(super) fn draw_placed(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = self.grid_widths.current.clone();
        let place = current.and_then(|it| Some((*it.plan.boxes.get(&view.id)?, it)));
        let Some((id, Current { plan, around })) = place else {
            return self.draw_laid_out(view, slot, window, cx);
        };
        let told = plan.leaves.get(&id).filter(|leaf| leaf.node == view.id);
        let slot = placed(view, slot, told.map(|leaf| leaf.told));
        if told.is_some_and(|leaf| self.has_one_row(view, slot, leaf.told)) {
            plan.in_one_row.borrow_mut().insert(view.id);
        }
        if plan.has_lines
            && told.is_some()
            && let Some(row) = self.first_row(view, window, cx)
        {
            plan.rows.borrow_mut().insert(view.id, row);
        }
        self.lie_in(id);
        let content = self.draw_kind(view, slot, window, cx);
        self.lie_in(around);
        if told.is_some()
            && let Some(shape) = self.shape_of_picture(view, cx)
        {
            (plan.web.borrow_mut().tree).change(id, |own| own.width_of_height = Some(shape));
        }
        let mut content = content?;
        // A controller is the same box as its view.
        if let Some(inner) = content.downcast_mut::<At>().filter(|it| it.id == id) {
            inner.around = around;
            return Some(content);
        }
        Some(
            At {
                measured: told.is_some().then_some(view.id),
                plan,
                id,
                around,
                sheet: None,
                outermost: None,
                layer: None,
                content,
            }
            .into_any_element(),
        )
    }

    fn first_row(&self, view: &View, window: &Window, cx: &mut Context<Self>) -> Option<FirstRow> {
        match &view.kind {
            ViewKind::Label(label) => Some(self.row_of_label(view.id, label, window, cx)),
            ViewKind::Button(it) => match &it.content {
                ButtonContent::Label { label } => match &label.kind {
                    ViewKind::Label(words) => Some(self.row_of_label(label.id, words, window, cx)),
                    _ => None,
                },
                _ => None,
            },
            ViewKind::TextInput(input) => self.row_of_field(input, window),
            _ => None,
        }
    }

    /// How wide the image of `view` is for each pixel of its height, once it is there.
    fn shape_of_picture(&self, view: &View, cx: &App) -> Option<f32> {
        let is_shown = match &view.kind {
            ViewKind::Media(_) => true,
            ViewKind::Button(_) => {
                matches!(self.state.button_image(view.id), Some(ButtonImage::Url(_)))
            }
            _ => false,
        };
        let image = self.images.get(&(view.id, 0)).filter(|_| is_shown)?;
        let size = image.natural_size(cx)?;
        (size.height > px(0.)).then(|| size.width / size.height)
    }

    /// Whether the text in `view` has room for only one row, in which the web breaks no words.
    fn has_one_row(&self, view: &View, slot: Slot, told: Told) -> bool {
        let (label, node) = match &view.kind {
            ViewKind::Label(label) => (label, view.id),
            ViewKind::Button(_) if !matches!(told.height, Dimension::Points(_)) => return false,
            ViewKind::Button(it) => match &it.content {
                ButtonContent::Label { label } => match &label.kind {
                    ViewKind::Label(words) => (words, label.id),
                    _ => return false,
                },
                _ => return false,
            },
            _ => return false,
        };
        // The Web SDK works out the width of a part beside others while its words still break.
        if told.is_in_block || told.is_scripted_part || told.height == Dimension::Auto {
            return false;
        }
        let content = self.state.label(node, label);
        let two_rows = 2. * self.row_height(content.appearance) as f32;
        slot.points_high.is_some_and(|height| height < two_rows)
    }

    /// How high the box around the button that is drawn now becomes.
    pub(super) fn height_around_button(&self) -> Rc<Cell<Option<Pixels>>> {
        let Some(Current { plan, around }) = &self.grid_widths.current else {
            return Rc::default();
        };
        (plan.outer_heights.borrow_mut().entry(*around))
            .or_default()
            .clone()
    }

    /// Says whether the scroll layout that is drawn now has too much content, once it has its place.
    pub(super) fn scrolls(&self, axis: Axis) -> impl Fn() -> Option<bool> + 'static {
        let current = self.grid_widths.current.clone();
        move || (current.as_ref()).and_then(|it| it.plan.scrolls(it.around, axis))
    }

    fn lie_in(&mut self, around: usize) {
        if let Some(current) = &mut self.grid_widths.current {
            current.around = around;
        }
    }

    fn ways(&self, window: &Window) -> Ways {
        Ways {
            scale: window.scale_factor(),
            is_rtl: self.is_rtl(),
            bar: self.bar_width(),
        }
    }

    pub(crate) fn bar_width(&self) -> f32 {
        match self.host_style.scrollbar_width {
            ScrollbarWidth::Auto => 15.,
            ScrollbarWidth::Thin => 10.,
            ScrollbarWidth::None => 0.,
        }
    }

    fn draw_laid_out(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let told = Told::root(dimension(slot.width), dimension(slot.height));
        let web = WebTree::new(&self.state, view, told, self.ways(window));
        self.draw_tree(web, view, (slot, slot), Self::draw_placed, window, cx)
    }

    /// Draws a cell of a grid whose rows GPUI lays out. `slot` is the one of the view in it.
    pub(super) fn draw_grid_cell(
        &mut self,
        item: &GridItem,
        slot: Slot,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let web = WebTree::of_cell(&self.state, item, width, self.ways(window));
        let room = Slot {
            width: Extent::Points(width),
            height: match slot.height {
                Extent::Part(_) => Extent::Part(1.),
                _ => Extent::Hug,
            },
            ..Slot::FILL
        };
        self.draw_tree(web, &item.view, (room, slot), Self::draw, window, cx)
    }

    /// Draws what is in a cell of a grid whose rows the layout around it knows.
    pub(super) fn draw_cut_cell(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let content = self.draw(view, slot, window, cx)?;
        let Current { plan, around } = self.grid_widths.current.clone()?;
        let cell = *plan.cells.get(&view.id)?;
        let cut = CutCell {
            plan,
            cell,
            around,
            content,
        };
        Some(cut.into_any_element())
    }

    /// Draws `view` in the layout that `web` makes for it, in `room`.
    fn draw_tree(
        &mut self,
        web: WebTree,
        view: &Arc<View>,
        (room, slot): (Slot, Slot),
        draw: DrawView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_scene = view.id == self.state.layout().view.id;
        let panel = self.grid_widths.panel.take().filter(|_| is_scene);
        let around = web.root;
        let plan = Rc::new(Plan::new(web));
        if plan.has_lines {
            plan.line.set(line_of_page(window));
        }
        let current = Current {
            plan: plan.clone(),
            around,
        };
        let outer = self.grid_widths.current.replace(current);
        let content = draw(self, view, slot, window, cx);
        self.grid_widths.current = outer;
        let width = match room.width {
            Extent::Points(width) => width,
            _ => self.grid_widths.room(view.id),
        };
        let mut content = content?;
        content.downcast_mut::<At>()?.outermost = Some(Box::new(Outermost {
            panel,
            slot: room,
            width,
            content_width: None,
            node: view.id,
            scene: cx.weak_entity(),
        }));
        Some(content)
    }

    /// Draws what a scroll layout moves. It takes the room of its box, wherever it lies.
    pub(super) fn draw_on_sheet(
        &mut self,
        area: NodeId,
        view: &Arc<View>,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Current { plan, around } = self.grid_widths.current.clone()?;
        let area = *plan.boxes.get(&area)?;
        let sheet = *plan.web.borrow().tree.children(area).first()?;
        self.lie_in(sheet);
        let mut content = self.draw(view, slot, window, cx);
        self.lie_in(around);
        content.as_mut()?.downcast_mut::<At>()?.sheet = Some(Sheet { area, id: sheet });
        content
    }
}

/// Makes `content` one of the layers that lie over each other.
pub(super) fn in_layer(mut content: AnyElement, layer: Layer) -> AnyElement {
    if let Some(at) = content.downcast_mut::<At>() {
        at.layer = Some(layer);
    }
    content
}

fn dimension(extent: Extent) -> Dimension {
    match extent {
        Extent::Points(points) => Dimension::Points(points.into()),
        Extent::Part(part) => Dimension::Percent(f64::from(part) * 100.),
        Extent::Hug => Dimension::Auto,
    }
}

/// The slot of a view that fills its place. What GPUI measures knows which sides follow it.
fn placed(view: &View, mut slot: Slot, told: Option<Told>) -> Slot {
    slot.fill = Some(Fill::Whole);
    let Some(told) = told else { return slot };
    slot.fill = Some(Fill::Block);
    let has_words = matches!(&view.kind, ViewKind::Button(it)
        if matches!(it.content, ButtonContent::Label { .. }));
    let (hugs_width, hugs_height) = if has_words {
        let (across, down) = told.word_padding();
        (across > 0., down > 0.)
    } else if matches!(view.kind, ViewKind::Label(_)) {
        (false, told.height == Dimension::Auto || told.is_in_block)
    } else {
        (
            told.width == Dimension::Auto,
            told.height == Dimension::Auto && !matches!(told.stated_height, Dimension::Percent(_)),
        )
    };
    let side = |hugs, extent: Extent| match extent {
        _ if hugs => Extent::Hug,
        Extent::Hug => Extent::Part(1.),
        known => known,
    };
    slot.width = side(hugs_width, slot.width);
    slot.height = side(hugs_height, slot.height);
    slot
}

/// The style of a box that is as large as `plan` says, but takes no room from others.
fn request_box(plan: &Rc<Plan>, id: usize, position: Position, window: &mut Window) -> LayoutId {
    let mut style = Style {
        position,
        flex_shrink: 0.,
        ..Style::default()
    };
    if position == Position::Absolute {
        style.inset.top = Length::Definite(px(0.).into());
        style.inset.left = Length::Definite(px(0.).into());
    }
    let plan = plan.clone();
    window.request_measured_layout(style, move |_, _, _, _| extent(plan.place(id)))
}

/// Moves edges to whole pixels of the screen, each on its own, so that views side by side stay so.
/// An edge halfway between two goes right or down, as in a browser. GPUI moves it left or up.
fn snap(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    let scale = window.scale_factor();
    let whole = |it: Pixels| px((f32::from(it) * scale + 0.5).floor() / scale);
    let far = bounds.bottom_right();
    Bounds::from_corners(bounds.origin.map(whole), point(whole(far.x), whole(far.y)))
}

/// Puts `content` at `exact` in a layout for all of `whole`. GPUI rounds each length to whole pixels
/// of the screen, but not a part of another one.
fn request_inside(
    content: LayoutId,
    exact: Bounds<Pixels>,
    whole: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> LayoutId {
    // GPUI moves an edge halfway between two pixels left or up, and a browser right or down.
    const BIT: f32 = 1. / 256.;
    let part = |length: Pixels, of: Pixels| relative(f32::from(length) / f32::from(of).max(1.));
    let away = exact.origin - whole.origin + point(px(BIT), px(BIT));
    let mut inside = Style {
        position: Position::Absolute,
        size: size(
            part(exact.size.width, whole.size.width).into(),
            part(exact.size.height, whole.size.height).into(),
        ),
        ..Style::default()
    };
    inside.inset.left = part(away.x, whole.size.width).into();
    inside.inset.top = part(away.y, whole.size.height).into();
    let inside = window.request_layout(inside, [content], cx);
    let around = Style {
        size: size(relative(1.).into(), relative(1.).into()),
        ..Style::default()
    };
    window.request_layout(around, [inside], cx)
}

/// A view at its place in a [`Plan`].
struct At {
    plan: Rc<Plan>,
    id: usize,
    around: usize,
    /// The view, if GPUI says how large it wants to be.
    measured: Option<NodeId>,
    /// The box around it, if that is what a scroll layout moves.
    sheet: Option<Sheet>,
    /// What the outermost view of a layout knows besides.
    outermost: Option<Box<Outermost>>,
    layer: Option<Layer>,
    content: AnyElement,
}

/// What a scroll layout moves.
#[derive(Clone, Copy)]
struct Sheet {
    area: usize,
    id: usize,
}

/// Where a layer is. In a box, as the stack holds it for each view around the one that is drawn.
type InPlace = Option<Box<(Bounds<Pixels>, Option<Hitbox>)>>;

/// Apart from the drawing of the content, which would keep all of this on the stack.
impl At {
    fn request_box(
        &mut self,
        mut content: LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        if let Some(node) = self.measured {
            let measured = request_measured(content, window, cx);
            content = measured.id;
            (self.plan.measured.borrow_mut()).insert(node, Rc::new(measured));
        }
        let id = match (&mut self.outermost, self.sheet) {
            (Some(outermost), _) => outermost.request_room(&self.plan, window, cx),
            (None, Some(sheet)) => request_box(&self.plan, sheet.id, Position::Relative, window),
            (None, None) => request_box(&self.plan, self.id, Position::Absolute, window),
        };
        (id, content)
    }

    fn lie_down(
        &self,
        place: Bounds<Pixels>,
        content: LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> (Point<Pixels>, InPlace) {
        if let Some(outermost) = &self.outermost {
            outermost.lay_out(&self.plan, place, window, cx);
        }
        if let Some(sheet) = self.sheet {
            // GPUI counts from the whole pixel at which the scroll layout is drawn.
            let mut origins = self.plan.origins.borrow_mut();
            let area = origins.get(&sheet.area).copied().unwrap_or_default();
            let cut = area - snap(Bounds::new(area, Size::default()), window).origin;
            origins.insert(sheet.id, place.origin + cut);
        }
        let bounds = self.plan.bounds(self.id, self.around);
        (self.plan.origins.borrow_mut()).insert(self.id, bounds.origin);
        let exact = bounds;
        let bounds = snap(bounds, window);
        if let Some(height) = self.plan.outer_heights.borrow().get(&self.id) {
            let outer = self.plan.outers.get(&self.id);
            let outer = outer.map(|id| self.plan.bounds(*id, self.around));
            height.set(outer.map(|outer| snap(outer, window).size.height));
        }
        // Words keep the part of a pixel at which their box is, and all of its width.
        let content = match self.plan.leaves.contains_key(&self.id) && exact != bounds {
            true => request_inside(content, exact, bounds, window, cx),
            false => content,
        };
        window.compute_layout(content, bounds.size.map(AvailableSpace::Definite), cx);
        let layer = (self.layer.as_ref())
            .map(|layer| Box::new((bounds, layer.insert_hitbox(bounds, window))));
        (bounds.origin, layer)
    }
}

impl Element for At {
    type RequestLayoutState = LayoutId;
    type PrepaintState = InPlace;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let content = self.content.request_layout(window, cx);
        self.request_box(content, window, cx)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        place: Bounds<Pixels>,
        content: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (origin, layer) = self.lie_down(place, *content, window, cx);
        self.content.prepaint_at(origin, window, cx);
        layer
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        place: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let (Some(layer), Some(place)) = (&self.layer, place) {
            layer.listen(place.0, place.1.as_ref(), window);
        }
        self.content.paint(window, cx);
    }
}

/// The content of a cell, which shows nowhere outside of it.
struct CutCell {
    plan: Rc<Plan>,
    cell: usize,
    around: usize,
    content: AnyElement,
}

impl Element for CutCell {
    type RequestLayoutState = ();
    type PrepaintState = ContentMask<Pixels>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.content.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> ContentMask<Pixels> {
        let bounds = self.plan.bounds(self.cell, self.around);
        let mask = mask_of(bounds, window.scale_factor());
        window.with_content_mask(Some(mask), |window| self.content.prepaint(window, cx));
        mask
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        mask: &mut ContentMask<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(*mask), |window| self.content.paint(window, cx));
    }
}

/// The outermost view of a layout, as large as GPUI makes it.
struct Outermost {
    /// Where the panel is, if this is the layout of the scene.
    panel: Option<(PanelRoom, Pixels)>,
    slot: Slot,
    /// How wide it probably gets, for the height that follows from it.
    width: f32,
    /// How wide its content is, if that says how wide it gets.
    content_width: Option<f32>,
    node: NodeId,
    scene: WeakEntity<SceneView>,
}

impl Outermost {
    fn hugs_height(&self) -> bool {
        !self.slot.height.is_known()
    }

    fn scroll(&self) -> Option<&PanelScroll> {
        self.panel.as_ref()?.0.scroll.as_ref()
    }

    /// How high the layout can be over the window. In an element, only GPUI knows that.
    fn high(&self, scale: f32) -> Option<f32> {
        let (panel, border) = self.panel.as_ref()?;
        (!panel.is_element).then(|| panel.most_height(*border, scale))
    }

    /// Finds out whether a layout of this height scrolls, and how wide its bar is then.
    fn bar_beside(&self, height: f32, scale: f32) -> Option<f32> {
        let (panel, border) = self.panel.as_ref()?;
        let scroll = panel.scroll.as_ref()?;
        let is_too_long = is_too_long(height, panel.most_height(*border, scale));
        scroll.is_too_long.set(is_too_long);
        is_too_long.then_some(scroll.bar)
    }

    fn request_room(&mut self, plan: &Rc<Plan>, window: &mut Window, cx: &mut App) -> LayoutId {
        let mut wish = Size::default();
        let room = self.width;
        if !self.slot.width.is_known() {
            let mut gauge = plan.gauge(window, cx);
            let most = plan.web.borrow_mut().width(&mut gauge);
            self.width = self.width.min(most);
            self.content_width = Some(most);
            wish.width = px(most);
        }
        // A part of a height that nothing says is as high as the content.
        if !matches!(self.slot.height, Extent::Points(_)) {
            let high = self.high(window.scale_factor());
            plan.solve((self.width, None), high, window, cx);
            let height = plan.place(plan.root).height;
            if let Some(bar) = self.bar_beside(height, window.scale_factor()) {
                let most = self.content_width.unwrap_or(f32::INFINITY);
                self.width = (room - bar).max(0.).min(most);
                plan.solve((self.width, None), high, window, cx);
            }
            wish.height = px(plan.place(plan.root).height);
        }
        let mut element = self.slot.apply(gpui::div());
        let mut style = Style::default();
        gpui::Refineable::refine(&mut style, gpui::Styled::style(&mut element));
        // GPUI rounds lengths up to whole pixels, but not one that follows from another.
        let scale = window.scale_factor();
        let pixel = px(1. / scale);
        let count = (wish.width.as_f32() * scale + 0.01).floor();
        let rest = wish.width.as_f32() * scale - count;
        let whole = px((count - 0.5).max(0.) / scale);
        let mut words = Style {
            flex_grow: 1.,
            ..Style::default()
        };
        words.min_size.width = px(0.).into();
        let content = window.request_measured_layout(words, move |known, room, _, _| {
            let width = match room.width {
                AvailableSpace::Definite(most) => whole.min(most),
                AvailableSpace::MinContent => px(0.),
                AvailableSpace::MaxContent => whole,
            };
            size(known.width.unwrap_or(width), px(0.))
        });
        let mut parts = vec![content];
        if rest > 0.01 {
            let mut part = Style {
                aspect_ratio: Some(rest),
                align_self: Some(gpui::AlignSelf::Start),
                flex_shrink: 0.,
                ..Style::default()
            };
            part.size.height = pixel.into();
            part.margin.bottom = (-pixel).into();
            parts.push(window.request_layout(part, [], cx));
        }
        let row = Style {
            display: Display::Flex,
            ..Style::default()
        };
        let content = window.request_layout(row, parts, cx);
        let mut strut = Style::default();
        if wish.height > px(0.) {
            strut.size.width = pixel.into();
            strut.aspect_ratio = Some(pixel / wish.height);
        }
        let strut = window.request_layout(strut, [], cx);
        window.request_layout(style, [content, strut], cx)
    }

    fn lay_out(&self, plan: &Rc<Plan>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (mut width, mut height) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
        let scroll = self.scroll();
        let unmoved = scroll.map_or(bounds, |it| it.unmoved(bounds));
        let taken = scroll.map_or(0., PanelScroll::taken);
        let panel = self.panel.as_ref().map(|(panel, border)| {
            let drawn = panel_room::Drawn {
                bounds: unmoved,
                border: *border,
                scale: window.scale_factor(),
            };
            (panel, drawn)
        });
        if let Some((panel, drawn)) = panel {
            let whole = panel.length(Axis::Horizontal, drawn);
            width = whole.map_or(width, |whole| whole - taken);
            height = panel.length(Axis::Vertical, drawn).unwrap_or(height);
        }
        // The bounds are in whole pixels, in which the last word may not fit.
        let pixel = 1. / window.scale_factor();
        if let Some(exact) = self.content_width.filter(|it| (it - width).abs() < pixel) {
            width = exact;
        }
        let mut content = None;
        if self.hugs_height() {
            let high = self.high(window.scale_factor());
            plan.solve((width, None), high, window, cx);
            content = Some(plan.place(plan.root).height);
            if high.is_none() && content.is_some_and(|it| it > height + 0.5) {
                plan.solve((width, None), Some(height), window, cx);
            }
        } else {
            plan.solve((width, Some(height)), None, window, cx);
        }
        let follows_width = !matches!(self.slot.height, Extent::Points(_));
        if follows_width && (width - self.width).abs() > 0.5 {
            self.draw_again(width, window, cx);
        }
        let mut origin = bounds.origin;
        if let Some((panel, drawn)) = panel {
            let content = content.filter(|it| (it - height).abs() < pixel);
            let exact = size(width + taken, content.unwrap_or(height));
            origin = panel.origin(exact, drawn) + (bounds.origin - unmoved.origin);
        }
        plan.origins.borrow_mut().insert(plan.root, origin);
    }

    /// Draws once more when the height was for another width.
    fn draw_again(&self, width: f32, window: &mut Window, cx: &mut App) {
        let (scene, node) = (self.scene.clone(), self.node);
        window.defer(cx, move |_, cx| {
            scene
                .update(cx, |scene, cx| {
                    if scene.grid_widths.insert_room(node, width) {
                        cx.notify();
                    }
                })
                .ok();
        });
    }
}
