//! The numbers of a score, which the Web SDK shows as squares in the middle of
//! their line.

use airship_layout::model::ScoreWrapping;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Length, Pixels, Point, Size, Style, Window, point, px, relative,
    size,
};

/// The side of a square is this many times the size of its text.
const SIDE_BY_FONT: f32 = 2.4;
const LEAST_SIDE: f32 = 44.;
/// Squares that wrap can be larger.
const LARGEST_SIDE_ON_ONE_LINE: f32 = 66.;
/// The width that a square asks for on one line, however large it turns out. It is the one
/// that a browser gives to a picture without a size.
const WISH_ON_ONE_LINE: f32 = 300.;

/// Lays its items out as squares. Flexbox cannot do that, because the side of a
/// square follows from the width and the height of the whole.
pub(super) struct Squares {
    pub items: Vec<AnyElement>,
    pub arrangement: Arrangement,
    /// Whether the height is given, instead of following from the squares.
    pub has_height: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Arrangement {
    pub count: usize,
    pub font_size: f32,
    pub gap: f32,
    /// Absent keeps all squares on one line, where they shrink until they fit.
    pub wrapping: Option<ScoreWrapping>,
    pub is_rtl: bool,
}

/// `room` is infinite where nothing limits the squares.
impl Arrangement {
    /// The side of a square, and the most of them that a line holds.
    fn fit(&self, room: Size<f32>) -> (f32, usize) {
        let side = (self.font_size * SIDE_BY_FONT).max(LEAST_SIDE);
        let Some(wrapping) = self.wrapping else {
            let share = (room.width + self.gap) / self.count as f32 - self.gap;
            let most = LARGEST_SIDE_ON_ONE_LINE.min(share).min(room.height);
            return (side.min(most).max(0.), self.count.max(1));
        };
        let fitting = ((room.width + self.gap) / (side + self.gap)) as usize;
        let per_line = match wrapping.max_items_per_line {
            None | Some(0) => fitting,
            Some(most) => fitting.min(most as usize),
        };
        (side, per_line.max(1))
    }

    fn line_gap(&self) -> f32 {
        let spacing = self.wrapping.map_or(0., |it| it.line_spacing);
        spacing.max(0.) as f32
    }

    /// The size that the squares would like to have together.
    fn size(&self, room: Size<f32>) -> Size<f32> {
        let (side, per_line) = self.fit(room);
        let lines = self.count.div_ceil(per_line) as f32;
        let wish = match self.wrapping {
            Some(_) => side,
            None => WISH_ON_ONE_LINE,
        };
        // On the web a line break stands between two gaps.
        let gaps = self.count as f32 + lines - 2.;
        let width = self.count as f32 * wish + gaps * self.gap;
        size(
            width.clamp(0., room.width.max(0.)),
            (lines * (side + self.line_gap()) - self.line_gap()).max(0.),
        )
    }

    fn places(self, room: Size<f32>) -> impl Iterator<Item = Point<f32>> {
        let (side, per_line) = self.fit(room);
        let top = if self.wrapping.is_some() && room.height.is_finite() {
            (room.height - self.size(room).height) / 2.
        } else {
            0.
        };
        (0..self.count).map(move |index| {
            let (line, place) = (index / per_line, index % per_line);
            let on_line = per_line.min(self.count - line * per_line);
            let from_left = if self.is_rtl {
                on_line - 1 - place
            } else {
                place
            };
            let width = on_line as f32 * (side + self.gap) - self.gap;
            point(
                (room.width - width) / 2. + from_left as f32 * (side + self.gap),
                top + line as f32 * (side + self.line_gap()),
            )
        })
    }
}

impl Element for Squares {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        if self.has_height {
            style.size.height = Length::from(relative(1.));
        }
        let arrangement = self.arrangement;
        let layout = window.request_measured_layout(style, move |known, available, _, _| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(width) => width,
                AvailableSpace::MinContent => px(0.),
                AvailableSpace::MaxContent => px(f32::INFINITY),
            });
            let height = known.height.unwrap_or(px(f32::INFINITY));
            let content = arrangement.size(size(width.into(), height.into()));
            size(
                known.width.unwrap_or(px(content.width)),
                known.height.unwrap_or(px(content.height)),
            )
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let height = if self.has_height {
            bounds.size.height.into()
        } else {
            f32::INFINITY
        };
        let room = size(bounds.size.width.into(), height);
        let (side, _) = self.arrangement.fit(room);
        let square = size(px(side), px(side)).map(AvailableSpace::Definite);
        for (item, place) in self.items.iter_mut().zip(self.arrangement.places(room)) {
            let origin = bounds.origin + place.map(px);
            item.prepaint_as_root(origin, square, window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for item in &mut self.items {
            item.paint(window, cx);
        }
    }
}
