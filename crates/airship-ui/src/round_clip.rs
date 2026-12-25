//! Round corners that cut what is painted inside them.
//!
//! GPUI cuts painting to rectangles only. An element in a [`RoundClip`] tells
//! what is painted inside it about its round outline. The boxes and images in
//! there then take the round corners over where they reach them, also while
//! they scroll or slide past.

use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    A11ySubtreeBuilder, AnyElement, App, Bounds, ContentMask, Corners, CornersRefinement, Edges,
    Element, ElementId, Fill, GlobalElementId, InspectorElementId, InteractiveElement,
    Interactivity, LayoutId, ParentElement, Pixels, Point, Refineable, RenderImage, Size,
    StatefulInteractiveElement, Style, StyleRefinement, Styled, Window,
    accesskit::{Node, Role},
    px,
};

use crate::focus_ring::{FocusRing, strips_around};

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
    /// How round the corners of that part have to be.
    pub radii: Corners<Pixels>,
    /// The outline that does all of the rounding, if it is a single one. Seen
    /// through `visible` it is the exact shape. `radii` cut a little more where
    /// a corner of the part is not a corner of the outline.
    pub outline: Option<RoundedRect>,
}

impl RoundedRect {
    pub fn new(bounds: Bounds<Pixels>, radii: Corners<Pixels>) -> Self {
        let radii = radii.clamp_radii_for_quad_size(bounds.size);
        Self { bounds, radii }
    }

    fn contains(&self, point: Point<Pixels>) -> bool {
        let Bounds { origin, size } = self.bounds;
        let (left, top) = (point.x - origin.x, point.y - origin.y);
        let (right, bottom) = (size.width - left, size.height - top);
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
        let mut radii = Corners::<Pixels>::default();
        let mut outline = None;
        let mut is_single = true;
        for shape in outlines.iter().chain([&self]) {
            let needed = shape.rounding_of(visible);
            if needed == Corners::default() {
                continue;
            }
            radii = Corners {
                top_left: radii.top_left.max(needed.top_left),
                top_right: radii.top_right.max(needed.top_right),
                bottom_right: radii.bottom_right.max(needed.bottom_right),
                bottom_left: radii.bottom_left.max(needed.bottom_left),
            };
            is_single &= outline.is_none_or(|other| other == *shape);
            outline = Some(*shape);
        }
        Some(Cut {
            visible,
            radii,
            outline: outline.filter(|_| is_single),
        })
    }

    /// The part to paint of a picture that lies at `placed` in this frame, which
    /// is inside `outlines`. A corner of the picture is round where it reaches a
    /// round corner, so not where the picture is smaller than its frame.
    fn picture_in(self, placed: Bounds<Pixels>, outlines: &[RoundedRect]) -> Option<RoundedRect> {
        let picture = RoundedRect {
            bounds: placed.intersect(&self.bounds),
            radii: Corners::default(),
        };
        let around: Vec<_> = outlines.iter().copied().chain([self]).collect();
        let cut = picture.cut_by(&around)?;
        Some(RoundedRect {
            bounds: cut.visible,
            radii: cut.radii,
        })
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

impl Cut {
    /// What to paint through a mask of `visible`.
    pub fn shape(&self) -> RoundedRect {
        self.outline.unwrap_or(RoundedRect {
            bounds: self.visible,
            radii: self.radii,
        })
    }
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

/// What the outlines around what is painted now leave of `rect`.
fn cut(rect: RoundedRect) -> Option<Cut> {
    OUTLINES.with_borrow(|outlines| rect.cut_by(outlines))
}

/// The part to paint of a picture that lies at `placed` in `frame`, inside the
/// outlines around what is painted now.
pub(crate) fn picture(frame: RoundedRect, placed: Bounds<Pixels>) -> Option<RoundedRect> {
    OUTLINES.with_borrow(|outlines| frame.picture_in(placed, outlines))
}

/// Paints `image` as large as `bounds`, cut by the [`round_clip`] elements around
/// it. It is for a canvas in one of them, because GPUI cuts to rectangles only.
pub fn paint_picture(image: Arc<RenderImage>, bounds: Bounds<Pixels>, window: &mut Window) {
    let frame = RoundedRect::new(bounds, Corners::default());
    if let Some(part) = picture(frame, bounds) {
        // Fails if the graphics card takes no texture of this size.
        window
            .paint_image(part.bounds, bounds, part.radii, image, 0, false)
            .ok();
    }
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
/// shadow get the round corners that it shares with an outline around it. Where
/// it lies across the edge of one, only a plain colour as background is cut.
/// Text is never cut.
pub struct RoundClip<E> {
    element: E,
    ring: Option<Ring>,
    reach: Reach,
}

/// Where a painted element can be pressed: not in the corners that are cut off, neither its own
/// nor those of the outlines around it.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct Reach(Rc<RefCell<Vec<RoundedRect>>>);

impl Reach {
    pub fn contains(&self, point: Point<Pixels>) -> bool {
        self.0.borrow().iter().all(|shape| shape.contains(point))
    }

    fn note(&self, own: RoundedRect) {
        let mut shapes = OUTLINES.with_borrow(Clone::clone);
        shapes.push(own);
        self.0.replace(shapes);
    }
}

/// The mark of the keyboard focus on a [`RoundClip`].
#[derive(Clone, Copy)]
struct Ring {
    look: FocusRing,
    /// Leaves out what is inside the border. A layer below the content has that part.
    is_outside: bool,
}

/// `element` inside the round corners around it, and with its own cutting what
/// it holds.
pub fn round_clip<E: Element + Styled>(element: E) -> RoundClip<E> {
    RoundClip {
        element,
        ring: None,
        reach: Reach::default(),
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

    /// Keeps `reach` up to date.
    pub(crate) fn reach(mut self, reach: Reach) -> Self {
        self.reach = reach;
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

    /// What paints the ring once the element is painted. That can change the style.
    fn prepare_ring(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) -> Option<impl FnOnce(&mut Window) + use<E>> {
        let Ring { look, is_outside } = self.ring?;
        let style = self.element.style();
        let radii = radii_of(style, bounds.size, window);
        let opacity = style.opacity.unwrap_or(1.);
        let mut whole = Style::default();
        whole.border_widths.refine(&style.border_widths);
        let border = whole.border_widths.to_pixels(window.rem_size());
        let has_border = border != Edges::default();
        Some(move |window: &mut Window| {
            if !is_outside {
                return look.paint(bounds, radii, has_border, opacity, window);
            }
            let inner = bounds.extend(border.map(|width| -*width));
            for strip in strips_around(inner, bounds.dilate(look.reach())) {
                window.with_content_mask(Some(ContentMask { bounds: strip }), |window| {
                    look.paint(bounds, radii, has_border, opacity, window);
                });
            }
        })
    }

    /// Gives the element the corners that are left of it, and returns its outline
    /// for what is inside.
    fn cut_to_outlines(&mut self, bounds: Bounds<Pixels>, window: &mut Window) -> RoundedRect {
        let radii = radii_of(self.element.style(), bounds.size, window);
        let own = RoundedRect::new(bounds, radii);
        self.reach.note(own);
        let Some(cut) = cut(own) else {
            return own;
        };
        if cut.outline == Some(own) || cut.radii == Corners::default() {
            return own;
        }
        let style = self.element.style();
        // GPUI makes the corners of a narrow box less round.
        let fits = cut.radii.clamp_radii_for_quad_size(bounds.size) == cut.radii;
        let is_plain =
            matches!(&style.background, Some(Fill::Color(fill)) if fill.as_solid().is_some());
        if cut.visible == bounds && (fits || !is_plain) {
            style.corner_radii = CornersRefinement {
                top_left: Some(cut.radii.top_left.into()),
                top_right: Some(cut.radii.top_right.into()),
                bottom_right: Some(cut.radii.bottom_right.into()),
                bottom_left: Some(cut.radii.bottom_left.into()),
            };
            return RoundedRect::new(bounds, cut.radii);
        }
        let Some(Fill::Color(fill)) = style.background.clone() else {
            return own;
        };
        if fill.as_solid().is_none() {
            return own;
        }
        // The element would paint these over the background that is painted here.
        let mut shadows = style.box_shadow.take().unwrap_or_default();
        style.background = None;
        let opacity = style.opacity.unwrap_or(1.);
        let fill = fill.opacity(opacity);
        for shadow in &mut shadows {
            shadow.color = shadow.color.opacity(opacity);
        }
        let shape = cut.shape();
        window.paint_drop_shadows(bounds, own.radii, &shadows);
        let mask = ContentMask {
            bounds: cut.visible,
        };
        window.with_content_mask(Some(mask), |window| {
            window.paint_quad(gpui::fill(shape.bounds, fill).corner_radii(shape.radii));
        });
        window.paint_inset_shadows(bounds, own.radii, &shadows);
        own
    }
}

pub(crate) fn radii_of(
    style: &StyleRefinement,
    size: Size<Pixels>,
    window: &Window,
) -> Corners<Pixels> {
    let mut whole = Style::default();
    whole.corner_radii.refine(&style.corner_radii);
    let radii = whole.corner_radii.to_pixels(window.rem_size());
    radii.clamp_radii_for_quad_size(size)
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
        self.element
            .prepaint(id, inspector, bounds, layout, window, cx)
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
        let ring = self.prepare_ring(bounds, window);
        let outline = self.cut_to_outlines(bounds, window);
        let inside = (!outline.is_square()).then(|| Inside::enter(outline));
        self.element
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
        drop(inside);
        if let Some(paint_ring) = ring {
            paint_ring(window);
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

    fn radii(cut: &Cut) -> [f32; 4] {
        let radii = cut.radii;
        [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(f32::from)
    }

    /// A panel of 300 by 200 with corners of 20.
    fn panel() -> RoundedRect {
        rect(100., 100., 300., 200., 20.)
    }

    #[test]
    fn a_box_on_its_own_keeps_its_shape() {
        let card = rect(0., 0., 80., 40., 8.);
        let cut = card.cut_by(&[]).unwrap();
        assert_eq!(cut.outline, Some(card));
        assert_eq!(cut.shape(), card);
    }

    #[test]
    fn a_box_away_from_the_corners_stays_square() {
        let row = rect(100., 150., 300., 40., 0.);
        let cut = row.cut_by(&[panel()]).unwrap();
        assert_eq!(radii(&cut), [0.; 4]);
        assert_eq!(cut.visible, row.bounds);
    }

    #[test]
    fn a_box_at_the_top_takes_the_two_corners_there() {
        let photo = rect(100., 100., 300., 120., 0.);
        let cut = photo.cut_by(&[panel()]).unwrap();
        assert_eq!(radii(&cut), [20., 20., 0., 0.]);
        assert_eq!(cut.visible, photo.bounds);
    }

    #[test]
    fn a_box_that_scrolls_past_is_cut_to_the_outline() {
        let tall = rect(100., 40., 300., 600., 0.);
        let cut = tall.cut_by(&[panel()]).unwrap();
        assert_eq!(cut.visible, panel().bounds);
        assert_eq!(radii(&cut), [20.; 4]);
        assert_eq!(cut.shape(), panel(), "the exact shape");
    }

    #[test]
    fn a_strip_that_is_left_of_a_box_has_the_exact_shape() {
        let leaving = rect(100., 0., 300., 104., 0.);
        let cut = leaving.cut_by(&[panel()]).unwrap();
        assert_eq!(cut.visible.size, size(px(300.), px(4.)));
        assert_eq!(cut.shape(), panel(), "corners of 20 do not fit in 4");
    }

    #[test]
    fn a_box_out_of_sight_is_not_painted() {
        let gone = rect(100., 400., 300., 50., 0.);
        assert_eq!(gone.cut_by(&[panel()]), None);
    }

    #[test]
    fn a_corner_inside_the_arc_stays_square() {
        let padded = rect(108., 108., 100., 50., 0.);
        let cut = padded.cut_by(&[panel()]).unwrap();
        assert_eq!(radii(&cut), [0.; 4], "8 in and 8 down is inside the arc");
    }

    #[test]
    fn a_corner_beside_the_arc_is_cut_as_much_as_it_takes() {
        let beside = rect(108., 100., 100., 50., 0.);
        let cut = beside.cut_by(&[panel()]).unwrap();
        assert_eq!(radii(&cut), [12., 0., 0., 0.]);
        assert_eq!(cut.shape(), panel());
    }

    #[test]
    fn the_roundest_of_two_outlines_wins_where_they_meet() {
        let card = rect(100., 95., 300., 80., 12.);
        let cut = card.cut_by(&[panel()]).unwrap();
        assert_eq!(cut.outline, None, "both round the top");
        assert_eq!(radii(&cut), [20., 20., 12., 12.]);
        assert_eq!(cut.shape().bounds, cut.visible);
    }

    #[test]
    fn a_picture_that_fills_its_frame_has_the_corners_of_the_frame() {
        let frame = rect(100., 100., 300., 120., 20.);
        let cover = Bounds::new(point(px(60.), px(100.)), size(px(380.), px(120.)));
        let shown = frame.picture_in(cover, &[]).unwrap();
        assert_eq!(shown, frame);
    }

    #[test]
    fn a_picture_smaller_than_its_frame_keeps_its_square_corners() {
        let frame = rect(0., 0., 100., 100., 20.);
        let contained = Bounds::new(point(px(0.), px(37.5)), size(px(100.), px(25.)));
        let shown = frame.picture_in(contained, &[]).unwrap();
        assert_eq!(shown.bounds, contained);
        assert_eq!(shown.radii, Corners::default());
    }

    #[test]
    fn a_picture_that_scrolls_past_takes_the_corners_around_it() {
        let frame = rect(100., 40., 300., 120., 0.);
        let shown = frame.picture_in(frame.bounds, &[panel()]).unwrap();
        let top = Bounds::new(point(px(100.), px(100.)), size(px(300.), px(60.)));
        assert_eq!(shown.bounds, top);
        let radii = shown.radii;
        assert_eq!(radii.top_left, px(20.));
        assert_eq!(radii.top_right, px(20.));
        assert_eq!(radii.bottom_left, px(0.));
        assert_eq!(radii.bottom_right, px(0.));
    }

    #[test]
    fn corners_never_take_more_than_half_a_side() {
        let pill = rect(0., 0., 100., 20., 50.);
        assert_eq!(pill.radii, Corners::all(px(10.)));
    }
}
