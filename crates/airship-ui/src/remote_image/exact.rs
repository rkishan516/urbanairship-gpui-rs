//! Where the box of an image is. GPUI tells the device pixels that it paints for a box, but the
//! place of an image in it follows from the exact size and place that the layout gives it.

use std::{cell::Cell, panic::Location, rc::Rc};

use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Point, Position, Size, Style, Window, point, px,
};

use crate::rich_text::Anchor;

/// More than the last digits of a place that is calculated, and less than a browser tells apart.
const INEXACT: f32 = 0.01;

#[derive(Clone, Copy, Debug)]
pub(super) struct Area {
    /// The origin is right to an eighth of a device pixel.
    pub exact: Bounds<Pixels>,
    pub painted: Bounds<Pixels>,
}

impl Area {
    /// The whole pixels for an image that belongs at `placed`. A browser rounds each edge of it,
    /// half a pixel to the right or down, and stretches the image to them.
    pub fn pixels(self, placed: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
        let Self { exact, painted } = self;
        let edge = |at: Pixels, of_box: Pixels, painted: Pixels| {
            if (at - of_box).abs().as_f32() < INEXACT {
                painted
            } else {
                px((at.as_f32() * scale + 0.5 + INEXACT).floor() / scale)
            }
        };
        let corner = |at: Point<Pixels>, of_box: Point<Pixels>, painted: Point<Pixels>| {
            point(
                edge(at.x, of_box.x, painted.x),
                edge(at.y, of_box.y, painted.y),
            )
        };
        Bounds::from_corners(
            corner(placed.origin, exact.origin, painted.origin),
            corner(
                placed.bottom_right(),
                exact.bottom_right(),
                painted.bottom_right(),
            ),
        )
    }
}

type Paint = Box<dyn FnOnce(Area, &mut Window)>;

/// A canvas over the whole element around it.
pub(super) struct ExactCanvas {
    prepaint: Option<Paint>,
    paint: Option<Paint>,
}

pub(super) fn exact_canvas(
    prepaint: impl FnOnce(Area, &mut Window) + 'static,
    paint: impl FnOnce(Area, &mut Window) + 'static,
) -> ExactCanvas {
    ExactCanvas {
        prepaint: Some(Box::new(prepaint)),
        paint: Some(Box::new(paint)),
    }
}

pub(super) struct Requested {
    size: Rc<Cell<Size<Pixels>>>,
    anchor: Anchor,
}

impl Element for ExactCanvas {
    type RequestLayoutState = Requested;
    type PrepaintState = Area;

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
    ) -> (LayoutId, Requested) {
        let mut whole = Style {
            position: Position::Absolute,
            size: Size::full(),
            ..Default::default()
        };
        whole.inset.left = px(0.).into();
        whole.inset.top = px(0.).into();
        let size = Rc::new(Cell::default());
        let found = size.clone();
        // The layout engine asks it with the exact size, and GPUI rounds the answer only.
        let measured = window.request_measured_layout(whole.clone(), move |_, available, _, _| {
            if let Size {
                width: AvailableSpace::Definite(width),
                height: AvailableSpace::Definite(height),
            } = available
            {
                found.set(gpui::size(width, height));
            }
            Size::default()
        });
        let anchor = Anchor::request(Point::default(), window, cx);
        let layout = window.request_layout(whole, [measured, anchor.pixel], cx);
        (layout, Requested { size, anchor })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        painted: Bounds<Pixels>,
        requested: &mut Requested,
        window: &mut Window,
        _: &mut App,
    ) -> Area {
        let origin = requested.anchor.origin(painted, window);
        let area = Area {
            exact: Bounds::new(origin, requested.size.get()),
            painted,
        };
        if let Some(prepaint) = self.prepaint.take() {
            prepaint(area, window);
        }
        area
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Requested,
        area: &mut Area,
        window: &mut Window,
        _: &mut App,
    ) {
        if let Some(paint) = self.paint.take() {
            paint(*area, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Empty, ParentElement, Styled, TestAppContext, div, relative, size};

    use super::*;
    use crate::remote_image::ImageFit;

    fn bounds([x, y, width, height]: [f32; 4]) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    /// Left, top, right and bottom of `image` in `area`, whole or not.
    fn edges(fit: ImageFit, image: (f32, f32), area: Area) -> [f32; 4] {
        let placed = fit.place(area.exact, size(px(image.0), px(image.1)));
        let drawn = area.pixels(placed, 1.);
        let (near, far) = (drawn.origin, drawn.bottom_right());
        [near.x, near.y, far.x, far.y].map(Pixels::as_f32)
    }

    #[test]
    fn an_image_is_drawn_on_the_pixels_that_edge_takes() {
        let crop = |x, y| ImageFit::Crop { x, y };
        let (contain, cover) = (ImageFit::Contain, ImageFit::Cover);
        for (fit, image, area, measured) in [
            (contain, (30., 30.), [4., 4., 45., 30.], [12., 4., 42., 34.]),
            (
                contain,
                (100., 100.),
                [4., 4., 30., 41.],
                [4., 10., 34., 40.],
            ),
            (contain, (64., 48.), [4., 4., 45., 30.], [7., 4., 47., 34.]),
            (contain, (90., 38.), [4., 4., 45., 30.], [4., 10., 49., 29.]),
            (contain, (100., 70.), [4., 4., 45., 30.], [5., 4., 48., 34.]),
            (contain, (31., 77.), [4., 4., 40., 40.], [16., 4., 32., 44.]),
            (
                contain,
                (30., 30.),
                [7.5, 4.5, 45., 41.],
                [10., 5., 51., 46.],
            ),
            (
                contain,
                (100., 70.),
                [13.5, 8.5, 33., 33.],
                [14., 13., 47., 37.],
            ),
            (
                contain,
                (624., 100.),
                [95.1, 30., 289.8, 46.44],
                [95., 30., 385., 76.],
            ),
            (cover, (30., 30.), [4., 4., 45., 30.], [4., -3., 49., 42.]),
            (cover, (64., 48.), [4., 4., 31., 40.], [-7., 4., 46., 44.]),
            (
                cover,
                (70., 100.),
                [13.5, 8.5, 33., 33.],
                [14., 1., 47., 49.],
            ),
            (
                crop(0., 0.),
                (64., 48.),
                [4., 4., 31., 40.],
                [4., 4., 57., 44.],
            ),
            (
                crop(1., 1.),
                (64., 48.),
                [4., 4., 31., 40.],
                [-18., 4., 35., 44.],
            ),
            (
                crop(0.5, 0.5),
                (48., 64.),
                [4., 4., 45., 31.],
                [4., -10., 49., 50.],
            ),
        ] {
            let exact = bounds(area);
            let nearest = |at: Pixels| px((at.as_f32() + 0.5).floor());
            let (near, far) = (exact.origin, exact.bottom_right());
            let painted = Bounds::from_corners(near.map(nearest), far.map(nearest));
            let found = edges(fit, image, Area { exact, painted });
            assert_eq!(found, measured, "{fit:?} of {image:?} in {area:?}");
        }
    }

    #[test]
    fn an_image_ends_where_its_box_is_painted() {
        // GPUI rounds half a pixel to the left and up.
        let area = Area {
            exact: bounds([13.5, 8.5, 33., 33.]),
            painted: bounds([13., 8., 33., 33.]),
        };
        let found = edges(ImageFit::Contain, (100., 70.), area);
        assert_eq!(found, [13., 13., 46., 37.]);
    }

    #[gpui::test]
    fn a_canvas_knows_its_box_before_it_is_rounded(cx: &mut TestAppContext) {
        let seen = Rc::new(Cell::new(None));
        let told = seen.clone();
        let logo = div().relative().w(relative(0.7)).h(px(20.)).flex_none();
        let logo = logo.child(exact_canvas(|_, _| {}, move |area, _| told.set(Some(area))));
        let (_, cx) = cx.add_window_view(|_, _| Empty);
        cx.draw(Point::default(), size(px(414.), px(50.)), |_, _| {
            div().w(px(414.)).flex().justify_center().child(logo)
        });
        let Some(Area { exact, painted }) = seen.get() else {
            panic!("nothing is painted");
        };
        assert_eq!(painted, bounds([62., 0., 290., 20.]));
        assert!(
            (exact.size.width - px(289.8)).abs() < px(0.001),
            "{exact:?}"
        );
        // From 62.1 on, and a window of a test has two pixels for each logical one.
        assert_eq!(exact.origin, point(px(62.125), px(0.)));
    }
}
