//! Where the layout of a panel begins, with the part of a pixel that GPUI leaves out.

use std::cell::Cell;
use std::rc::Rc;

use airship_ui::ScrollState;
use gpui::{Along, Axis, Bounds, Edges, Pixels, Point, Size, Window, point, px};

/// The room that a panel is placed in.
///
/// A browser moves each edge to a whole pixel on its own, from where it exactly is. GPUI says only
/// at which whole pixel the panel begins. Counted from there, a row can land beside its pixel, so
/// this works out the rest from what is around the panel.
#[derive(Clone)]
pub(crate) struct PanelRoom {
    /// The window, or the element of the host. An element says where it is when it is prepainted.
    pub around: Rc<Cell<Bounds<Pixels>>>,
    /// What the panel keeps clear of the edges.
    pub margin: Edges<Pixels>,
    /// How the panel divides what it leaves free: 0 has it at the left or the top, 1 at the
    /// other end.
    pub part: Point<f32>,
    /// How far the panel is moved from its place for now.
    pub shift: Point<Pixels>,
    /// Which parts of the window or the element the panel takes. GPUI tells only whole pixels.
    pub share: Size<Option<f32>>,
    /// How long the panel is at least and at most.
    pub limits: Size<Limits>,
    /// Whether `around` is an element, which can be as high as the panel.
    pub is_element: bool,
    /// What moves the layout if it is higher than the panel can be.
    pub scroll: Option<PanelScroll>,
}

/// How a panel scrolls that is as high as its layout, up to a limit.
#[derive(Clone)]
pub(crate) struct PanelScroll {
    pub state: ScrollState,
    /// How wide the bar is, once there is one.
    pub bar: f32,
    /// Whether the bar is at the left.
    pub is_rtl: bool,
    /// Whether the layout is too high, which is known when it asks for its room.
    pub is_too_long: Rc<Cell<bool>>,
}

impl PanelScroll {
    /// How much narrower the bar makes the layout.
    pub fn taken(&self) -> f32 {
        match self.is_too_long.get() {
            true => self.bar,
            false => 0.,
        }
    }

    /// Where the layout would be drawn without the bar and at its start.
    pub fn unmoved(&self, mut bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let bar = px(self.taken());
        bounds.origin.y -= self.state.handle().offset().y;
        bounds.size.width += bar;
        if self.is_rtl {
            bounds.origin.x -= bar;
        }
        bounds
    }
}

/// Between which lengths one side of a panel is, with the line around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limits {
    pub least: f32,
    pub most: f32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            least: 0.,
            most: f32::INFINITY,
        }
    }
}

impl Limits {
    /// The nearest length that is allowed. As in CSS, the least one wins.
    pub fn hold(self, length: f32) -> f32 {
        length.min(self.most).max(self.least)
    }
}

/// What GPUI made of the panel, on the screen.
#[derive(Clone, Copy)]
pub(crate) struct Drawn {
    /// Without the line around the panel.
    pub bounds: Bounds<Pixels>,
    pub border: Pixels,
    pub scale: f32,
}

impl Drawn {
    /// GPUI makes the lengths of a style whole before the layout, and a half goes toward zero.
    fn whole(self, length: Pixels) -> f32 {
        let length = f32::from(length) * self.scale;
        (length.abs() - 0.5).ceil().copysign(length)
    }

    fn border(self) -> f32 {
        match f32::from(self.border) {
            0. => 0.,
            _ => self.whole(self.border).max(1.),
        }
    }
}

impl PanelRoom {
    /// The one of a panel over the window.
    pub fn in_window(margin: Edges<Pixels>, part: Point<f32>, window: &Window) -> Self {
        let around = Bounds::new(Point::default(), window.viewport_size());
        Self {
            around: Rc::new(Cell::new(around)),
            margin,
            part,
            shift: Point::default(),
            share: Size::default(),
            limits: Size::default(),
            is_element: false,
            scroll: None,
        }
    }

    /// How long the layout in the panel is, if that does not follow from the layout.
    pub fn length(&self, axis: Axis, drawn: Drawn) -> Option<f32> {
        let whole = f32::from(self.around.get().size.along(axis));
        let limits = self.limits.along(axis);
        // Without a share the layout says it, unless a limit does.
        let wanted = match self.share.along(axis) {
            Some(share) => [share * whole; 2],
            None => [f32::INFINITY, 0.],
        };
        let known = f32::from(drawn.bounds.size.along(axis));
        (wanted.into_iter())
            .map(|length| limits.hold(length) - 2. * drawn.border() / drawn.scale)
            .find(|length| (length - known).abs() * drawn.scale < 1.)
    }

    /// How high the layout in the panel can be before it is cut, or else what the window leaves.
    pub fn most_height(&self, border: Pixels, scale: f32) -> f32 {
        let drawn = Drawn {
            bounds: Bounds::default(),
            border,
            scale,
        };
        self.limits.height.hold(self.free_height()) - 2. * drawn.border() / scale
    }

    /// What the margins leave of the height around the panel.
    fn free_height(&self) -> f32 {
        let margins = self.margin.top + self.margin.bottom;
        f32::from(self.around.get().size.height - margins).max(0.)
    }

    /// Where the layout in the panel begins, if it is this large.
    pub fn origin(&self, exact: Size<f32>, drawn: Drawn) -> Point<Pixels> {
        let start = |axis| self.start(axis, exact.along(axis), drawn);
        point(start(Axis::Horizontal), start(Axis::Vertical))
    }

    fn start(&self, axis: Axis, length: f32, drawn: Drawn) -> Pixels {
        let around = self.around.get();
        let (near, far) = match axis {
            Axis::Horizontal => (self.margin.left, self.margin.right),
            Axis::Vertical => (self.margin.top, self.margin.bottom),
        };
        let pixels = |it: Pixels| f32::from(it) * drawn.scale;
        // Over the window the margins are percentages, which stay as they are.
        let clear = |margin| match self.is_element {
            true => drawn.whole(margin),
            false => pixels(margin),
        };
        // The layout can be lower than a panel that has a least height.
        let length = length + 2. * drawn.border() / drawn.scale;
        let length = self.limits.along(axis).hold(length) * drawn.scale;
        let room = pixels(around.size.along(axis)) - clear(near) - clear(far);
        let mut free = room - length;
        // An element that is as high as the panel is known in whole pixels only, and a panel over
        // the window is no larger than its room.
        if free.abs() < 1. && (self.is_element || free < 0.) {
            free = 0.;
        }
        let start = pixels(around.origin.along(axis))
            + clear(near)
            + free * self.part.along(axis)
            + drawn.whole(self.shift.along(axis))
            + drawn.border();
        // A panel that is too large for its element begins elsewhere, at a whole pixel.
        let known = pixels(drawn.bounds.origin.along(axis));
        let found = match (start - known).abs() < 0.51 {
            // Halfway between two pixels, GPUI takes the one before. The views in the panel are
            // moved by a bit of a pixel, which must not take them to the next one.
            true => start.min(known + 0.48),
            false => known,
        };
        px(found / drawn.scale)
    }
}
