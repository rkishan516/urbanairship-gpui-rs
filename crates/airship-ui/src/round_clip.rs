//! Round corners that cut what is painted inside them.
//!
//! GPUI cuts painting to rectangles only. An element in a [`RoundClip`] tells
//! what is painted inside it about its round outline. The boxes and images in
//! there then take the round corners over where they reach them, also while
//! they scroll or slide past.

use std::cell::{Cell, RefCell};
use std::f32::consts::FRAC_1_SQRT_2;
use std::panic::Location;
use std::rc::Rc;
use std::slice;
use std::sync::Arc;

use gpui::{
    A11ySubtreeBuilder, AnyElement, App, Background, Bounds, ContentMask, Corners,
    CornersRefinement, Edges, Element, ElementId, Fill, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement, Interactivity, LayoutId, ParentElement, Pixels, Point, Refineable,
    RenderImage, Size, StatefulInteractiveElement, Style, StyleRefinement, Styled, Window,
    accesskit::{Node, Role},
    point, px, size, transparent_black,
};

use crate::covers::{Collecting, Covers, Place};
use crate::focus_ring::{FocusRing, RingLayer, strips_around};
use crate::layers::listen_beyond;
use crate::painted::{Painting, Part, color_below};
use crate::round_box::{
    fit_radii, on_pixels, paint_box, paint_shadow_layers, radii_in_gpui, rows, suits_quad,
};

thread_local! {
    /// The outlines around what is painted now, the outermost first.
    static OUTLINES: RefCell<Vec<RoundedRect>> = const { RefCell::new(Vec::new()) };
}

/// A box with round corners, in the coordinates of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RoundedRect {
    pub bounds: Bounds<Pixels>,
    pub radii: Corners<Pixels>,
}

/// What the outlines around a box leave of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cut {
    /// The part of the box that is inside the bounds of them all.
    pub visible: Bounds<Pixels>,
    /// A box that has the exact shape if it is seen through `visible`.
    pub shape: Option<RoundedRect>,
    /// Whether an outline takes more of the box than its own corners do.
    pub is_cut: bool,
}

impl RoundedRect {
    pub fn new(bounds: Bounds<Pixels>, radii: Corners<Pixels>) -> Self {
        let radii = fit_radii(radii, bounds.size);
        Self { bounds, radii }
    }

    /// The outline of what a border of these widths leaves.
    pub fn inside(&self, border: Edges<Pixels>) -> Self {
        let bounds = self.bounds.extend(border.map(|width| -*width));
        Self::new(bounds, self.radii.map(|radius| *radius - border.max()))
    }

    /// What its round corners leave free of its bounds.
    pub fn beside_corners(&self, scale: f32) -> impl Iterator<Item = Bounds<Pixels>> + use<> {
        let bounds = self.bounds;
        let rows = rows(bounds, self.radii, bounds, scale).into_iter();
        let sides = rows.flat_map(move |row| {
            let left = point(bounds.left(), row.top());
            let right = point(bounds.right(), row.bottom());
            [
                Bounds::from_corners(left, row.bottom_left()),
                Bounds::from_corners(row.top_right(), right),
            ]
        });
        sides.filter(|side| !side.is_empty())
    }

    fn contains(&self, point: Point<Pixels>) -> bool {
        self.contains_part_of(point, px(0.))
    }

    /// Whether it contains `point` and a part of the pixel of this size right and below of it. A
    /// browser presses with the whole pixel.
    fn contains_part_of(&self, point: Point<Pixels>, pixel: Pixels) -> bool {
        let Bounds { origin, size } = self.bounds;
        let (left, top) = (point.x - origin.x, point.y - origin.y);
        let (right, bottom) = (size.width - left, size.height - top);
        let (left, top) = (left + pixel, top + pixel);
        let is_in = |radius: Pixels, across: Pixels, down: Pixels| {
            let across = f32::from(radius - across).max(0.);
            let down = f32::from(radius - down).max(0.);
            across.hypot(down) <= f32::from(radius)
        };
        self.bounds.contains(&point)
            && is_in(self.radii.top_left, left, top)
            && is_in(self.radii.top_right, right, top)
            && is_in(self.radii.bottom_left, left, bottom)
            && is_in(self.radii.bottom_right, right, bottom)
    }

    /// Whether the round corners of `other`, a box inside this one, keep to those of this one.
    fn covers_corners_of(&self, other: &RoundedRect) -> bool {
        // The arc of a corner passes its corner at this part of the radius.
        let near = |radius: Pixels| radius * (1. - FRAC_1_SQRT_2) + CLOSE;
        let (bounds, radii) = (other.bounds, other.radii);
        [
            (bounds.origin, radii.top_left, 1., 1.),
            (bounds.top_right(), radii.top_right, -1., 1.),
            (bounds.bottom_right(), radii.bottom_right, -1., -1.),
            (bounds.bottom_left(), radii.bottom_left, 1., -1.),
        ]
        .into_iter()
        .all(|(corner, radius, across, down)| {
            self.contains(corner + point(near(radius) * across, near(radius) * down))
        })
    }

    pub fn is_square(&self) -> bool {
        self.radii == Corners::default()
    }

    /// What is left of this box inside `outlines`, or nothing.
    pub fn cut_by(self, outlines: &[RoundedRect]) -> Option<Cut> {
        let inside = |part: Bounds<Pixels>, outline: &RoundedRect| part.intersect(&outline.bounds);
        let visible = outlines.iter().fold(self.bounds, inside);
        if visible.is_empty() {
            return None;
        }
        let mut shapes = vec![self];
        for outline in outlines {
            if !shapes.contains(outline) && !self.is_inside_corners_of(outline, visible) {
                shapes.push(*outline);
            }
        }
        let is_cut = shapes.len() > 1;
        shapes.retain(|shape| shape.rounding_of(visible) != Corners::default());
        let single = (shapes.len() == 1).then(|| shapes[0]);
        Some(Cut {
            visible,
            shape: Self::meeting(visible, &shapes).or(single),
            is_cut,
        })
    }

    /// What this outline leaves of a square box at `placed`, if that is one box.
    pub fn around(&self, placed: Bounds<Pixels>) -> Option<Self> {
        let square = Self::new(placed.intersect(&self.bounds), Corners::default());
        let cut = square.cut_by(slice::from_ref(self))?;
        cut.shape.filter(|shape| shape.bounds == cut.visible)
    }

    /// Whether this box keeps to the round corners of `outline` in `visible` by itself.
    fn is_inside_corners_of(&self, outline: &RoundedRect, visible: Bounds<Pixels>) -> bool {
        let needed = clockwise(outline.rounding_of(visible));
        let near = clockwise(self.distance_to(visible));
        let own = clockwise(self.radii);
        (0..4).all(|at| needed[at] == px(0.) || near[at] < CLOSE && own[at] + CLOSE >= needed[at])
    }

    /// The box `visible` with the corners of `shapes`, if each is a corner of one of them.
    fn meeting(visible: Bounds<Pixels>, shapes: &[RoundedRect]) -> Option<Self> {
        let mut radii = [px(0.); 4];
        let mut is_corner = [true; 4];
        for shape in shapes {
            let needed = clockwise(shape.rounding_of(visible));
            let near = clockwise(shape.distance_to(visible));
            for at in 0..4 {
                if needed[at] > radii[at] {
                    radii[at] = needed[at];
                    is_corner[at] = near[at] < CLOSE;
                }
            }
        }
        let [top_left, top_right, bottom_right, bottom_left] = radii;
        let radii = Corners {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        };
        let shape = Self::new(visible, radii);
        let has_room = (0..4).all(|at| clockwise(shape.radii)[at] + CLOSE > clockwise(radii)[at]);
        (has_room && is_corner == [true; 4]).then_some(shape)
    }

    /// Whether all of `part` lies in this box, of which `seen` is in sight, but for the corners that
    /// one of `cutting` takes off both.
    pub fn covers(
        &self,
        part: Bounds<Pixels>,
        seen: Bounds<Pixels>,
        cutting: &[RoundedRect],
    ) -> bool {
        let needed = clockwise(self.rounding_of(part));
        let taken = |at: usize| {
            let mut radii = cutting.iter().map(|it| clockwise(it.rounding_of(part))[at]);
            radii.any(|radius| radius + CLOSE >= needed[at])
        };
        part.is_contained_within(&seen.dilate(CLOSE))
            && (0..4).all(|at| needed[at] == px(0.) || taken(at))
    }

    /// How far each corner of `part` is from the same corner of this box.
    fn distance_to(&self, part: Bounds<Pixels>) -> Corners<Pixels> {
        let near = part.origin - self.bounds.origin;
        let far = self.bounds.bottom_right() - part.bottom_right();
        Corners {
            top_left: near.x.max(near.y),
            top_right: far.x.max(near.y),
            bottom_right: far.x.max(far.y),
            bottom_left: near.x.max(far.y),
        }
    }

    /// How round each corner of `part` has to be to stay inside this outline.
    fn rounding_of(&self, part: Bounds<Pixels>) -> Corners<Pixels> {
        let near = part.origin - self.bounds.origin;
        let far = self.bounds.bottom_right() - part.bottom_right();
        Corners {
            top_left: rounding(self.radii.top_left, near.x, near.y),
            top_right: rounding(self.radii.top_right, far.x, near.y),
            bottom_right: rounding(self.radii.bottom_right, far.x, far.y),
            bottom_left: rounding(self.radii.bottom_left, near.x, far.y),
        }
    }
}

/// Two corners that are no further apart are in the same place.
const CLOSE: Pixels = px(0.01);

/// From the top left on.
fn clockwise(corners: Corners<Pixels>) -> [Pixels; 4] {
    [
        corners.top_left,
        corners.top_right,
        corners.bottom_right,
        corners.bottom_left,
    ]
}

/// The smallest radius that keeps a corner inside a round corner of `radius`
/// that starts `across` and `down` from it. A circle of that radius in the
/// inner corner touches the circle of the outer one from inside.
fn rounding(radius: Pixels, across: Pixels, down: Pixels) -> Pixels {
    let radius = f32::from(radius);
    let across = f32::from(across).max(0.);
    let down = f32::from(down).max(0.);
    if across >= radius || down >= radius {
        return px(0.);
    }
    px((radius - across - down - (2. * across * down).sqrt()).max(0.))
}

/// Calls `paint` for each part to paint of a picture that lies at `placed` in `frame`, inside the
/// outlines around what is painted now. GPUI can give each part to a picture. A corner of the
/// picture is round where it reaches a round corner, so not where it is smaller than its frame.
pub(crate) fn paint_parts(
    frame: RoundedRect,
    placed: Bounds<Pixels>,
    window: &mut Window,
    paint: &mut dyn FnMut(RoundedRect, &mut Window),
) {
    let mut around = outlines();
    around.push(frame);
    let square = |bounds| RoundedRect::new(bounds, Corners::default());
    let Some(cut) = square(placed.intersect(&frame.bounds)).cut_by(&around) else {
        return;
    };
    if let Some(shape) = cut.shape
        && shape.bounds == cut.visible
        && suits_quad(shape.radii, shape.bounds.size)
    {
        return paint(shape, window);
    }
    paint_inside(&around, cut.visible, window, &mut |window| {
        let part = window.content_mask().bounds.intersect(&cut.visible);
        paint(square(part), window);
    });
}

/// Calls `paint`, which paints in `bounds`, once for each part that the round corners of
/// `outlines` leave of it, behind a mask.
pub(crate) fn paint_inside(
    outlines: &[RoundedRect],
    bounds: Bounds<Pixels>,
    window: &mut Window,
    paint: &mut dyn FnMut(&mut Window),
) {
    let Some((outline, others)) = outlines.split_first() else {
        return paint(window);
    };
    let visible = bounds.intersect(&outline.bounds);
    let visible = visible.intersect(&window.content_mask().bounds);
    if visible.is_empty() || outline.rounding_of(visible) == Corners::default() {
        return paint_inside(others, bounds, window, paint);
    }
    let scale = window.scale_factor();
    let rows = rows(outline.bounds, outline.radii, visible, scale);
    for row in rows.into_iter().filter(|row| row.intersects(&visible)) {
        // GPUI rounds the edges of a mask outwards, also the last digits of a whole pixel.
        let bounds = row.inset(px(0.01));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_inside(others, row, window, paint);
        });
    }
}

/// The outlines around what is painted now, the outermost first.
pub(crate) fn outlines() -> Vec<RoundedRect> {
    OUTLINES.with_borrow(Clone::clone)
}

/// Paints `image` as large as `bounds`, cut by the [`round_clip`] elements around
/// it. It is for a canvas in one of them, because GPUI cuts to rectangles only.
pub fn paint_picture(image: Arc<RenderImage>, bounds: Bounds<Pixels>, window: &mut Window) {
    let frame = RoundedRect::new(bounds, Corners::default());
    paint_parts(frame, bounds, window, &mut |part, window| {
        // Fails if the graphics card takes no texture of this size.
        window
            .paint_image(part.bounds, bounds, part.radii, image.clone(), 0, false)
            .ok();
    });
}

/// Calls `paint`, which paints in `bounds`, for each part that the [`round_clip`] elements around
/// it leave of them.
#[doc(hidden)]
pub fn paint_cut(bounds: Bounds<Pixels>, window: &mut Window, paint: &mut dyn FnMut(&mut Window)) {
    paint_inside(&outlines(), bounds, window, paint);
}

/// Ends when it is dropped, so also when painting panics.
struct Inside;

impl Inside {
    fn enter(outline: RoundedRect) -> Self {
        OUTLINES.with_borrow_mut(|outlines| outlines.push(outline));
        Self
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        OUTLINES.with_borrow_mut(|outlines| outlines.pop());
    }
}

/// An element whose round corners cut what is painted inside it, and that is
/// cut by the round corners of those around it. Made by [`round_clip`].
///
/// It lays out, paints and speaks like the element. Its background, border and
/// shadow get the round corners that it shares with an outline around it, and
/// are cut where it lies across the edge of one. Text is never cut.
pub struct RoundClip<E> {
    element: E,
    ring: Option<Ring>,
    ring_layer: Option<RingLayer>,
    figure: Option<Figure>,
    reach: Reach,
    is_pressed: bool,
    /// The corners of what the element holds, if its own do not cut that.
    uncut: Option<Corners<Pixels>>,
    has_reach_of_shape: bool,
    fade: Option<Fade>,
    /// The colour painted over the element, which fades it.
    veil: Option<Hsla>,
    outer: Option<OuterBox>,
    changes_fill: bool,
    holds_boxes: bool,
    /// Set if the element or one around it fades.
    place: Option<Place>,
}

/// How a [`RoundClip`] is faded with all that it holds.
#[derive(Clone, Copy)]
pub(crate) struct Fade {
    pub opacity: f32,
    /// The colour that the element lies on, if the caller knows it.
    pub below: Option<Hsla>,
}

/// A box below a [`RoundClip`] and its border, from the top of it on.
#[derive(Clone)]
pub(crate) struct OuterBox {
    pub fill: Hsla,
    /// None if it is as high as the element.
    pub height: Rc<Cell<Option<Pixels>>>,
}

/// The square that a toggle draws from the upper corner of its inside. Round corners of the toggle
/// do not cut it, it covers the border, and it can stick out of the toggle.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Figure {
    /// As wide as the inside of the toggle.
    Filling,
    /// As wide as this in every size of the toggle.
    Fixed { side: Pixels, is_at_right: bool },
}

impl Figure {
    fn within(self, inside: Bounds<Pixels>) -> Bounds<Pixels> {
        let (side, left) = match self {
            Self::Filling => (inside.size.width, inside.left()),
            Self::Fixed {
                side,
                is_at_right: true,
            } => (side, inside.right() - side),
            Self::Fixed { side, .. } => (side, inside.left()),
        };
        Bounds::new(point(left, inside.top()), size(side, side))
    }
}

/// Where a painted element can be pressed: not in the corners that are cut off, neither its own
/// nor those of the outlines around it.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct Reach(Rc<RefCell<Shapes>>);

#[derive(Default)]
struct Shapes {
    pixel: Pixels,
    /// What the boxes around leave in sight.
    mask: Bounds<Pixels>,
    around: Vec<RoundedRect>,
    /// The element itself, and what sticks out of its corners.
    own: Vec<RoundedRect>,
}

impl Reach {
    pub fn contains(&self, point: Point<Pixels>) -> bool {
        let shapes = self.0.borrow();
        let is_in = |shape: &RoundedRect| shape.contains_part_of(point, shapes.pixel);
        shapes.mask.contains(&point)
            && shapes.around.iter().all(is_in)
            && shapes.own.iter().any(is_in)
    }

    /// Whether the element can be pressed there although the place is outside of its bounds.
    pub(crate) fn is_beyond(&self, point: Point<Pixels>) -> bool {
        let is_outside = |own: &RoundedRect| !own.bounds.contains(&point);
        self.contains(point) && self.0.borrow().own.first().is_some_and(is_outside)
    }

    fn note(&self, own: RoundedRect, content: Option<RoundedRect>, window: &Window) {
        self.0.replace(Shapes {
            pixel: px(1. / window.scale_factor()),
            mask: window.content_mask().bounds,
            around: outlines(),
            own: [own].into_iter().chain(content).collect(),
        });
    }
}

/// The mark of the keyboard focus on a [`RoundClip`].
#[derive(Clone, Copy)]
struct Ring {
    look: FocusRing,
    /// Leaves out what is inside the border, also at its round corners. A layer below the content
    /// has that part.
    is_outside: bool,
}

/// `element` inside the round corners around it, and with its own cutting what
/// it holds.
pub fn round_clip<E: Element + Styled>(element: E) -> RoundClip<E> {
    RoundClip {
        element,
        ring: None,
        ring_layer: None,
        figure: None,
        reach: Reach::default(),
        is_pressed: false,
        uncut: None,
        has_reach_of_shape: false,
        fade: None,
        veil: None,
        outer: None,
        changes_fill: false,
        holds_boxes: false,
        place: None,
    }
}

impl<E: Element + Styled> RoundClip<E> {
    /// Draws `ring` over the element and what it holds. The element does not cut it, but a box
    /// around it does.
    pub fn focus_ring(mut self, ring: Option<FocusRing>) -> Self {
        let is_outside = false;
        self.ring = ring.map(|look| Ring { look, is_outside });
        self
    }

    /// Leaves the part of the ring inside the border to `layer`, which is among the children.
    pub(crate) fn ring_layer(mut self, layer: Option<RingLayer>) -> Self {
        self.ring_layer = layer;
        self
    }

    /// What the element draws and can be pressed on, also outside of its bounds. The ring goes
    /// around both.
    pub(crate) fn figure(mut self, figure: Option<Figure>) -> Self {
        self.figure = figure;
        self
    }

    /// Keeps `reach` up to date. The element is pressed on its border too.
    pub(crate) fn reach(mut self, reach: Reach) -> Self {
        self.reach = reach;
        self.is_pressed = true;
        self
    }

    /// The round corners of the element do not cut what it holds, which covers them and the round
    /// border there. `corners` are those of the content itself.
    #[doc(hidden)]
    pub fn uncut_content(mut self, corners: Option<Corners<Pixels>>) -> Self {
        self.uncut = corners;
        self
    }

    /// The element is pressed in its round shape only, also if its content covers the corners.
    pub(crate) fn reach_of_shape(mut self, has_reach_of_shape: bool) -> Self {
        self.has_reach_of_shape = has_reach_of_shape;
        self
    }

    /// Fades the element with all that it holds and its ring as one picture where it lies on a plain
    /// colour, else each part of it for itself.
    pub(crate) fn fade(mut self, fade: Option<Fade>) -> Self {
        self.fade = fade;
        self
    }

    /// Paints `outer` below the element.
    pub(crate) fn on_box(mut self, outer: Option<OuterBox>) -> Self {
        self.outer = outer;
        self
    }

    /// The element paints nothing but its own look and other [`round_clip`] elements, so that these
    /// tell what lies below a box in front of it.
    #[doc(hidden)]
    pub fn holds_boxes(mut self, holds_boxes: bool) -> Self {
        self.holds_boxes = holds_boxes;
        self
    }

    /// The element gets another background from its state while it is painted. That one goes on
    /// below a border through which it shows, and so does the first, which it replaces.
    pub(crate) fn changes_fill(mut self, changes_fill: bool) -> Self {
        self.changes_fill = changes_fill;
        self
    }

    /// Draws the part of `ring` that a [`focus_ring_layer`](crate::focus_ring_layer) in the
    /// element cannot show.
    #[doc(hidden)]
    pub fn focus_ring_outside(mut self, ring: Option<FocusRing>) -> Self {
        let is_outside = true;
        self.ring = ring.map(|look| Ring { look, is_outside });
        self
    }

    /// The figure of an element with these `bounds`.
    fn figure_in(&mut self, bounds: Bounds<Pixels>, window: &Window) -> Option<Bounds<Pixels>> {
        let figure = self.figure?;
        let widths = border_widths(self.element.style(), window);
        Some(figure.within(bounds.extend(widths.map(|width| -*width))))
    }

    /// What the element holds, if that covers its round corners or its border.
    fn content_over(&mut self, own: RoundedRect, window: &Window) -> Option<RoundedRect> {
        let widths = border_widths(self.element.style(), window);
        let inside = own.bounds.extend(widths.map(|width| -*width));
        let figure = self.figure_in(own.bounds, window);
        let covers_border = figure.is_some_and(|figure| figure.union(&inside) != inside);
        let radii = self.uncut.filter(|_| !own.is_square() || covers_border)?;
        Some(RoundedRect::new(figure.unwrap_or(inside), radii))
    }

    /// GPUI fades each thing for itself, so that words nearly vanish in their box. A veil in the
    /// colour below fades them all together.
    fn prepare_fade(&mut self, area: RoundedRect, window: &Window) {
        let Some(Fade { opacity, below }) = self.fade else {
            return;
        };
        let below = below.or_else(|| color_below(area, window));
        let style = self.element.style();
        style.opacity = Some(if below.is_some() { 1. } else { opacity });
        if let Some(below) = below {
            for shadow in style.box_shadow.iter_mut().flatten() {
                shadow.color = shadow.color.opacity(opacity);
            }
            self.veil = Some(below.opacity(1. - opacity));
        } else if let Some(place) = &self.place {
            place.fade_apart();
        }
    }

    fn is_apart(&self) -> bool {
        self.place.as_ref().is_some_and(Place::is_apart)
    }

    /// Calls `paint`, which paints in `area` below what the element holds. An element that fades
    /// for itself leaves out what is hidden there.
    fn paint_below_content(
        &self,
        area: Bounds<Pixels>,
        window: &mut Window,
        paint: &mut dyn FnMut(&mut Window),
    ) {
        match &self.place {
            Some(place) if place.is_apart() => place.paint_free(area, window, paint),
            _ => paint(window),
        }
    }

    /// Notes where the element is among what a box that fades holds, itself or one around it. What
    /// it holds is laid out until the result is dropped.
    fn take_place(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) -> (Option<Collecting>, Option<Inside>) {
        let collecting = self.fade.map(|_| Covers::default().collect());
        self.place = Place::next();
        if self.place.is_none() {
            return (None, None);
        }
        let own = RoundedRect::new(bounds, radii_of(self.element.style(), bounds.size, window));
        if collecting.is_none()
            && self.is_opaque(window)
            && let Some(place) = &mut self.place
        {
            place.hides(own, window);
        }
        let cuts = !own.is_square() && self.content_over(own, window).is_none();
        let inside = own.inside(border_widths(self.element.style(), window));
        (collecting, cuts.then(|| Inside::enter(inside)))
    }

    /// How far the shadows of an element with these `bounds` go.
    fn shaded(&mut self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let shadows = self.element.style().box_shadow.iter().flatten();
        let shadows = shadows.filter(|shadow| !shadow.inset);
        shadows.fold(bounds, |shaded, shadow| {
            let reach = shadow.spread_radius + 3. * shadow.blur_radius;
            shaded.union(&(bounds + shadow.offset).dilate(reach))
        })
    }

    /// What an element with this outline paints before what it holds.
    fn look(&mut self, own: RoundedRect, window: &Window) -> Option<Part> {
        let reach = self.shaded(own.bounds);
        let style = self.element.style();
        let opacity = style.opacity.unwrap_or(1.);
        let widths = border_widths(style, window);
        let color = match &style.background {
            Some(fill) => fill.color().and_then(|fill| fill.as_solid()),
            None => Some(transparent_black()),
        };
        let Some(color) = color else {
            return Part::unknown(reach, window);
        };
        if self.outer.is_some() && color.a < 1. {
            return Part::unknown(reach, window);
        }
        if color.is_transparent() && widths == Edges::default() && reach == own.bounds {
            return None;
        }
        Part::plain(reach, own.inside(widths), color.opacity(opacity), window)
    }

    /// What paints the ring once the element is painted. That can change the style.
    fn prepare_ring(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) -> Option<impl FnOnce(&mut Window) + use<E>> {
        let Ring { look, is_outside } = self.ring?;
        let layer = self.ring_layer.as_ref();
        let is_outside = is_outside || layer.is_some();
        let style = self.element.style();
        let radii = radii_of(style, bounds.size, window);
        let veiled = self.veil.map_or(1., |color| 1. - color.a);
        let opacity = style.opacity.unwrap_or(1.) * veiled;
        let border = border_widths(style, window);
        let has_border = border != Edges::default();
        let inner = bounds.extend(border.map(|width| -*width));
        if let Some(layer) = layer {
            let inside = RoundedRect::new(bounds, radii).inside(border);
            layer.show(move |window| {
                let mask = ContentMask {
                    bounds: inside.bounds.inset(px(0.01)),
                };
                window.with_content_mask(Some(mask), |window| {
                    paint_inside(&[inside], inside.bounds, window, &mut |window| {
                        look.paint(bounds, radii, has_border, 1., window);
                    });
                });
            });
        }
        let figure = self.figure_in(bounds, window);
        let figure = figure.filter(|figure| figure.union(&bounds) != bounds);
        Some(move |window: &mut Window| {
            if let Some(figure) = figure {
                return look.paint_around(&[bounds, figure], window);
            }
            if !is_outside {
                return look.paint(bounds, radii, has_border, opacity, window);
            }
            let mut parts = strips_around(inner, bounds.dilate(look.reach())).to_vec();
            if has_border {
                let inside = RoundedRect::new(bounds, radii).inside(border);
                parts.extend(inside.beside_corners(window.scale_factor()));
            }
            for part in parts {
                // GPUI rounds the edges of a mask outwards, also the last digits of a whole pixel.
                let mask = ContentMask {
                    bounds: part.inset(px(0.01)),
                };
                window.with_content_mask(Some(mask), |window| {
                    look.paint(bounds, radii, has_border, opacity, window);
                });
            }
        })
    }

    /// Gives the element the corners that are left of it, and paints here what GPUI cannot make
    /// so. Returns the border that is still to paint. With `is_below`, all of the look goes below
    /// the element.
    fn cut_to_outlines(
        &mut self,
        own: RoundedRect,
        is_below: bool,
        window: &mut Window,
    ) -> Option<Border> {
        let bounds = own.bounds;
        let around = outlines();
        let Some(cut) = own.cut_by(&around) else {
            // GPUI would not see that, because its masks do not know the borders painted here.
            let style = self.element.style();
            style.background = None;
            style.border_color = None;
            return None;
        };
        self.paint_shadows_of(own, &around, window);
        self.paint_outer(own, &around, window);
        self.fill_inside_faint_border(own, &around, window);
        let mut outlines = around;
        if !cut.is_cut {
            if !is_below && suits_quad(own.radii, bounds.size) {
                return None;
            }
            outlines.clear();
        }
        let style = self.element.style();
        let widths = border_widths(style, window);
        let color = style.border_color.filter(|color| !color.is_transparent());
        let color = color.filter(|_| widths != Edges::default());
        if color.is_none()
            && !is_below
            && let Some(shape) = cut.shape
            && shape.bounds == bounds
            && suits_quad(shape.radii, bounds.size)
        {
            style.corner_radii = CornersRefinement {
                top_left: Some(shape.radii.top_left.into()),
                top_right: Some(shape.radii.top_right.into()),
                bottom_right: Some(shape.radii.bottom_right.into()),
                bottom_left: Some(shape.radii.bottom_left.into()),
            };
            return None;
        }
        let opacity = style.opacity.unwrap_or(1.);
        style.border_color = None;
        if let Some(Fill::Color(fill)) = style.background.take() {
            paint_fill(own, cut, &outlines, fill.opacity(opacity), window);
        }
        color.map(|color| Border {
            around: own,
            cut: cut.is_cut.then_some(cut),
            outlines,
            widths,
            color: color.opacity(opacity),
        })
    }

    /// Mixes the outer box into the colours of the element if both are of the same height.
    fn join_outer(&mut self, own: RoundedRect, window: &Window) {
        let Some(OuterBox { fill, height }) = &self.outer else {
            return;
        };
        let (fill, height) = (*fill, height.get());
        let pixel = px(1. / window.scale_factor());
        if height.is_some_and(|height| own.bounds.size.height - height >= pixel) {
            return;
        }
        self.outer = None;
        let style = self.element.style();
        let inner = style.background.as_ref().and_then(Fill::color);
        let inner = inner.and_then(|inner| inner.as_solid());
        style.background = Some(inner.map_or(fill, |inner| over(fill, inner)).into());
        if let Some(border) = &mut style.border_color {
            *border = over(fill, *border);
        }
    }

    /// The outer box lies below the element. Where the colours of the element hide it, it is left
    /// out: both fade on their own here, so it would show through, but as one picture in a browser.
    fn paint_outer(&mut self, own: RoundedRect, outlines: &[RoundedRect], window: &mut Window) {
        let Some(OuterBox { fill, height }) = self.outer.take() else {
            return;
        };
        let style = self.element.style();
        let opacity = style.opacity.unwrap_or(1.);
        let mut bounds = own.bounds;
        bounds.size.height = height.get().unwrap_or(bounds.size.height).max(px(0.));
        let radii = radii_of(style, bounds.size, window);
        let (bounds, _) = on_pixels(bounds, Edges::default(), window.scale_factor());
        let outer = RoundedRect::new(bounds, radii);
        let Some(cut) = outer.cut_by(outlines) else {
            return;
        };
        let fill = Background::from(fill.opacity(opacity));
        if !self.has_opaque_colors(window) {
            return paint_fill(outer, cut, outlines, fill, window);
        }
        for part in own.beside_corners(window.scale_factor()) {
            // GPUI rounds the edges of a mask outwards, also the last digits of a whole pixel.
            let bounds = part.inset(px(0.01));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                paint_fill(outer, cut, outlines, fill, window);
            });
        }
    }

    /// The outline of the inside if what is below the border shows through it.
    fn inside_faint_border(&mut self, own: RoundedRect, window: &Window) -> Option<RoundedRect> {
        let is_apart = self.is_apart();
        let style = self.element.style();
        let widths = border_widths(style, window);
        let opacity = style.opacity.unwrap_or(1.);
        let is_faint = |color: Hsla| is_apart || color.a * opacity < 1.;
        if widths == Edges::default() || !style.border_color.is_some_and(is_faint) {
            return None;
        }
        let (bounds, widths) = on_pixels(own.bounds, widths, window.scale_factor());
        Some(RoundedRect::new(bounds, own.radii).inside(widths))
    }

    /// Paints the background here if it would show through the border, over which GPUI paints it
    /// too, or through what the element holds. It then ends at the border, as in the Web SDK. Below
    /// an opaque border it goes on to the edge, so that nothing shows between the two.
    fn fill_inside_faint_border(
        &mut self,
        own: RoundedRect,
        outlines: &[RoundedRect],
        window: &mut Window,
    ) {
        if self.changes_fill {
            return;
        }
        let is_apart = self.is_apart();
        let inside = self.inside_faint_border(own, window);
        let Some(inside) = inside.or(is_apart.then_some(own)) else {
            return;
        };
        let style = self.element.style();
        let opacity = style.opacity.unwrap_or(1.);
        let Some(Fill::Color(fill)) = style.background.take() else {
            return;
        };
        if let Some(cut) = inside.cut_by(outlines) {
            self.paint_below_content(inside.bounds, window, &mut |window| {
                paint_fill(inside, cut, outlines, fill.opacity(opacity), window);
            });
        }
    }

    /// Whether nothing below the box shows through it.
    fn is_opaque(&mut self, window: &Window) -> bool {
        self.element.style().opacity.unwrap_or(1.) >= 1. && self.has_opaque_colors(window)
    }

    /// Whether nothing would show through its fill and border if it did not fade.
    fn has_opaque_colors(&mut self, window: &Window) -> bool {
        let style = self.element.style();
        let has_border = border_widths(style, window) != Edges::default();
        let border = style.border_color.filter(|_| has_border);
        let fill = style.background.as_ref().and_then(Fill::color);
        let fill = fill.and_then(|fill| fill.as_solid());
        fill.is_some_and(|fill| fill.a >= 1.) && border.is_none_or(|color| color.a >= 1.)
    }

    /// The element would paint them over a background that is painted here, and would not make
    /// them rounder by their spread. They show around the box only, as in CSS.
    fn paint_shadows_of(
        &mut self,
        own: RoundedRect,
        outlines: &[RoundedRect],
        window: &mut Window,
    ) {
        let reach = self.shaded(own.bounds);
        let is_opaque = self.is_opaque(window);
        let style = self.element.style();
        let opacity = style.opacity.unwrap_or(1.);
        let Some(shadows) = &mut style.box_shadow else {
            return;
        };
        let mut below: Vec<_> = shadows.extract_if(.., |shadow| !shadow.inset).collect();
        for shadow in &mut below {
            shadow.color = shadow.color.opacity(opacity);
        }
        if below.is_empty() {
            return;
        }
        let seen = reach.intersect(&window.content_mask().bounds);
        if seen.is_empty() {
            return;
        }
        let scale = window.scale_factor();
        let (bounds, _) = on_pixels(own.bounds, Edges::default(), scale);
        let own = RoundedRect::new(bounds, own.radii);
        let cutting = |outline: &&RoundedRect| {
            let part = seen.intersect(&outline.bounds);
            !part.is_empty() && outline.rounding_of(part) != Corners::default()
        };
        let cutting: Vec<_> = outlines.iter().filter(cutting).copied().collect();
        // The parts are the same for each row of pixels in a round corner of an outline.
        let parts: Vec<_> = if is_opaque {
            vec![seen]
        } else {
            let strips = strips_around(bounds, seen).into_iter();
            let parts = strips.chain(own.beside_corners(scale));
            parts
                .filter(|part| !part.intersect(&seen).is_empty())
                .collect()
        };
        for shadow in &below {
            let shows_around = !is_opaque;
            let Some(radii) = radii_in_gpui(shadow, bounds, own.radii, shows_around) else {
                let outlines = cutting.iter().map(|it| (it.bounds, it.radii));
                paint_shadow_layers(shadow, bounds, own.radii, shows_around, outlines, window);
                continue;
            };
            // One place in the order for all of the parts, which do not touch each other.
            window.paint_layer(|window| {
                paint_inside(&cutting, reach, window, &mut |window| {
                    let row = window.content_mask().bounds;
                    let parts = parts.iter().map(|part| part.intersect(&row));
                    for part in parts.filter(|part| !part.is_empty()) {
                        // GPUI rounds the edges of a mask outwards, also the last digits of a whole
                        // pixel.
                        let bounds = part.inset(px(0.01));
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            window.paint_drop_shadows(own.bounds, radii, slice::from_ref(shadow));
                        });
                    }
                });
            });
        }
    }
}

/// The one colour that looks like `above` on `below`.
fn over(below: Hsla, above: Hsla) -> Hsla {
    if below.a >= 1. {
        return below.blend(above);
    }
    let alpha = above.a + below.a * (1. - above.a);
    if alpha <= 0. {
        return above;
    }
    let share = above.a / alpha;
    below.alpha(1.).blend(above.alpha(share)).alpha(alpha)
}

/// Fills what `outlines` leave of `own`, which is `cut`.
fn paint_fill(
    own: RoundedRect,
    cut: Cut,
    outlines: &[RoundedRect],
    fill: Background,
    window: &mut Window,
) {
    let paint = |shape: RoundedRect, window: &mut Window| {
        let (none, no_color) = (Edges::default(), transparent_black());
        paint_box(shape.bounds, shape.radii, fill, none, no_color, window);
    };
    if let Some(shape) = cut.shape
        && fill.as_solid().is_some()
    {
        let bounds = cut.visible;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint(shape, window);
        });
    } else {
        paint_inside(outlines, own.bounds, window, &mut |window| {
            paint(own, window);
        });
    }
}

/// Paints `color` once over `own` and over the `content` that covers its corners.
fn paint_veil(own: RoundedRect, content: Option<RoundedRect>, color: Hsla, window: &mut Window) {
    let outlines = outlines();
    let paint = |shape: RoundedRect, window: &mut Window| {
        if let Some(cut) = shape.cut_by(&outlines) {
            paint_fill(shape, cut, &outlines, color.into(), window);
        }
    };
    let Some(content) = content else {
        return paint(own, window);
    };
    for bounds in strips_around(content.bounds, own.bounds) {
        if !bounds.is_empty() {
            let bounds = bounds.inset(px(0.01));
            window.with_content_mask(Some(ContentMask { bounds }), |window| paint(own, window));
        }
    }
    let bounds = content.bounds.inset(px(0.01));
    let shape = if own.covers_corners_of(&content) {
        own
    } else {
        content
    };
    window.with_content_mask(Some(ContentMask { bounds }), |window| paint(shape, window));
}

/// A border that is not painted yet.
struct Border {
    around: RoundedRect,
    /// What `outlines` leave of the box, if they cut it.
    cut: Option<Cut>,
    /// Those that cut it.
    outlines: Vec<RoundedRect>,
    widths: Edges<Pixels>,
    color: Hsla,
}

impl Border {
    fn paint(&self, window: &mut Window) {
        let Some(cut) = self.cut.filter(|cut| cut.shape.is_some()) else {
            return self.paint_in_rows(window);
        };
        // The rows of pixels in a cut corner have no soft edge, but a fill has. So the parts beside
        // the inside are filled, and the rows are only for the round corners of the inside.
        let around = self.around;
        let (bounds, widths) = on_pixels(around.bounds, self.widths, window.scale_factor());
        let inside = RoundedRect::new(bounds, around.radii).inside(widths);
        if inside.bounds.is_empty() {
            return paint_fill(around, cut, &self.outlines, self.color.into(), window);
        }
        for part in strips_around(inside.bounds, bounds) {
            if !part.is_empty() {
                let bounds = part.inset(px(0.01));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    paint_fill(around, cut, &self.outlines, self.color.into(), window);
                });
            }
        }
        if !inside.is_square() {
            let bounds = inside.bounds.inset(px(0.01));
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                self.paint_in_rows(window);
            });
        }
    }

    fn paint_in_rows(&self, window: &mut Window) {
        let RoundedRect { bounds, radii } = self.around;
        let nothing = transparent_black();
        paint_inside(&self.outlines, bounds, window, &mut |window| {
            paint_box(bounds, radii, nothing, self.widths, self.color, window);
        });
    }
}

fn border_widths(style: &StyleRefinement, window: &Window) -> Edges<Pixels> {
    let mut whole = Style::default();
    whole.border_widths.refine(&style.border_widths);
    whole.border_widths.to_pixels(window.rem_size())
}

pub(crate) fn radii_of(
    style: &StyleRefinement,
    size: Size<Pixels>,
    window: &Window,
) -> Corners<Pixels> {
    let mut whole = Style::default();
    whole.corner_radii.refine(&style.corner_radii);
    let radii = whole.corner_radii.to_pixels(window.rem_size());
    fit_radii(radii, size)
}

impl<E: Element + Styled> Element for RoundClip<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut Node) {
        self.element.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.element.a11y_synthetic_children(prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let _inside = self.take_place(bounds, window);
        // The pointer finds it in these bounds.
        let figure = self.figure_in(bounds, window);
        let area = figure.map_or(bounds, |figure| bounds.union(&figure));
        if !self.is_pressed {
            return self
                .element
                .prepaint(id, inspector, area, layout, window, cx);
        }
        // An element that cuts what it holds cuts its own hitbox too, inside a border with a colour.
        let border = self.element.style().border_color.take();
        let prepaint = self
            .element
            .prepaint(id, inspector, area, layout, window, cx);
        self.element.style().border_color = border;
        prepaint
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = self.element.style();
        let own = RoundedRect::new(bounds, radii_of(style, bounds.size, window));
        self.join_outer(own, window);
        let content = self.content_over(own, window);
        let area = content.map_or(own, |content| {
            RoundedRect::new(bounds.union(&content.bounds), Corners::default())
        });
        self.prepare_fade(area, window);
        let picture = if self.holds_boxes && self.ring.is_none() {
            None
        } else {
            let ring = self.ring.map_or(px(0.), |ring| ring.look.reach());
            Some(Part::unknown(self.shaded(area.bounds).dilate(ring), window))
        };
        let painting = Painting::enter(self.look(own, window));
        let ring = self.prepare_ring(bounds, window);
        let pressed = content.filter(|_| !self.has_reach_of_shape);
        self.reach.note(own, pressed, window);
        if self.figure.is_some() {
            listen_beyond(self.reach.clone(), window);
        }
        // An opaque border hides what lies below it, so that the seam between the two needs no cut.
        let cutting = self.inside_faint_border(own, window).unwrap_or(own);
        let border = self.cut_to_outlines(own, content.is_some(), window);
        if let Some(RoundedRect { bounds: area, .. }) = content {
            if let Some(border) = border {
                self.paint_below_content(bounds, window, &mut |window| border.paint(window));
            }
            let bounds_seen = ContentMask {
                bounds: bounds.union(&area),
            };
            window.with_content_mask(Some(bounds_seen), |window| {
                self.element
                    .paint(id, inspector, bounds, layout, prepaint, window, cx);
            });
        } else {
            let inside = (!own.is_square()).then(|| Inside::enter(cutting));
            self.element
                .paint(id, inspector, bounds, layout, prepaint, window, cx);
            drop(inside);
            if let Some(border) = border {
                border.paint(window);
            }
        }
        if let Some(veil) = self.veil {
            paint_veil(own, content, veil, window);
        }
        if let Some(paint_ring) = ring {
            paint_ring(window);
        }
        if let Some(picture) = picture {
            painting.becomes(picture);
        }
    }
}

impl<E: Styled> Styled for RoundClip<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E: InteractiveElement> InteractiveElement for RoundClip<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.element.interactivity()
    }
}

impl<E: StatefulInteractiveElement> StatefulInteractiveElement for RoundClip<E> {}

impl<E: ParentElement> ParentElement for RoundClip<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, size};

    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32, radius: f32) -> RoundedRect {
        let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
        RoundedRect::new(bounds, Corners::all(px(radius)))
    }

    /// A panel of 300 by 200 with corners of 20.
    fn panel() -> RoundedRect {
        rect(100., 100., 300., 200., 20.)
    }

    fn cut(card: RoundedRect, outlines: &[RoundedRect]) -> Cut {
        card.cut_by(outlines).expect("a part is in sight")
    }

    #[test]
    fn a_box_keeps_its_shape_away_from_the_corners() {
        let card = rect(0., 0., 80., 40., 8.);
        assert_eq!(cut(card, &[]).shape, Some(card), "on its own");
        for (name, card) in [
            ("between them", rect(100., 150., 300., 40., 0.)),
            ("inside the arc", rect(108., 108., 100., 50., 0.)),
        ] {
            let inside = cut(card, &[panel()]);
            assert_eq!((inside.shape, inside.is_cut), (Some(card), false), "{name}");
            assert_eq!(inside.visible, card.bounds, "{name}");
        }
    }

    #[test]
    fn a_box_inside_a_round_border_can_be_round_enough() {
        let content = |radius| rect(102., 102., 296., 196., radius);
        assert!(!cut(content(18.), &[panel()]).is_cut);
        assert!(cut(content(8.), &[panel()]).is_cut);
    }

    #[test]
    fn a_box_takes_the_corners_that_it_reaches() {
        let [top, whole] = [
            rect(100., 100., 300., 120., 0.),
            rect(100., 40., 300., 600., 0.),
        ];
        let shape = cut(top, &[panel()]).shape.expect("one box");
        assert_eq!(shape.bounds, top.bounds);
        assert_eq!(clockwise(shape.radii).map(f32::from), [20., 20., 0., 0.]);
        assert_eq!(cut(whole, &[panel()]).shape, Some(panel()));
    }

    #[test]
    fn a_box_beside_a_corner_has_the_shape_of_the_outline() {
        for (name, card) in [
            ("a strip is left", rect(100., 0., 300., 104., 0.)),
            ("beside the corner", rect(108., 100., 100., 50., 0.)),
        ] {
            let part = cut(card, &[panel()]);
            assert_eq!((part.shape, part.is_cut), (Some(panel()), true), "{name}");
            assert_eq!(part.visible, card.bounds.intersect(&panel().bounds));
        }
    }

    #[test]
    fn a_box_out_of_sight_is_not_painted() {
        let gone = rect(100., 400., 300., 50., 0.);
        assert_eq!(gone.cut_by(&[panel()]), None);
    }

    #[test]
    fn two_outlines_make_one_box_only_if_its_corners_are_theirs() {
        let above = cut(rect(100., 95., 300., 80., 12.), &[panel()]);
        let shape = above.shape.expect("one box");
        assert_eq!(shape.bounds, above.visible);
        assert_eq!(clockwise(shape.radii).map(f32::from), [20., 20., 12., 12.]);

        let beside = cut(rect(108., 100., 100., 50., 6.), &[panel()]);
        assert_eq!((beside.shape, beside.is_cut), (None, true));
        let strip = cut(rect(100., 0., 300., 110., 12.), &[panel()]);
        assert_eq!(strip.shape, None, "corners of 20 and 12 have no room in 10");
    }

    #[test]
    fn equal_corners_take_half_a_side_at_most() {
        let pill = rect(0., 0., 100., 20., 50.);
        assert_eq!(pill.radii, Corners::all(px(10.)));
    }
}
