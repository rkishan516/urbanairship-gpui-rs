//! The boxes among the paths that the window painted.
//!
//! A box whose sides lie between two pixels is painted as a path, and GPUI tells only the curves of
//! a path. A path that runs around a box with round corners, or around the line of one, is told by
//! its curves alone.

use gpui::{PaintedPath, PathCurve, PathPaint};

use crate::tree::{Corners, Rect};

/// How far the end of a curve may lie beside an outline, in pixels of the screen.
const NEAR: f64 = 0.06;
/// How much further the middle of a curve may lie outside of a round corner, as a share of its
/// radius. GPUI draws an eighth of a circle as one curve.
const BULGE: f64 = 0.004;

/// A box that was painted as a path, in pixels of the screen.
#[derive(Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: Corners,
    /// How wide the line is that the path fills. `None` when it fills the whole box.
    pub line: Option<f64>,
}

/// How a path was painted, and the box that it is, if it is one.
pub fn read(path: &PaintedPath) -> (PathPaint, Option<Shape>) {
    let (mut paints, mut listed) = (Vec::new(), Vec::new());
    path.append_to(&mut paints, &mut listed, &mut Vec::new());
    // Each tile of the path lists the curves that cross it.
    let mut curves: Vec<PathCurve> = Vec::new();
    for curve in listed {
        if !curves.contains(&curve) {
            curves.push(curve);
        }
    }
    (paints[0], shape_of(&curves))
}

/// The box whose outline all of these curves are on, or whose line they are the edges of.
fn shape_of(curves: &[PathCurve]) -> Option<Shape> {
    let ends: Vec<_> = curves
        .iter()
        .flat_map(|it| [at(it, 0.0), at(it, 1.0)])
        .collect();
    let rect = rect_around(&ends)?;
    let radius = radius_of(rect, &ends);
    let is_on = |rect: Rect, radius: Corners, it: &PathCurve| {
        let bulge = BULGE * radius.into_iter().fold(0.0, f64::max);
        [(0.0, 0.0), (0.5, bulge), (1.0, 0.0)]
            .into_iter()
            .all(|(part, more)| beyond(rect, radius, at(it, part)).abs() <= NEAR + more)
    };
    let (outer, inside): (Vec<_>, Vec<_>) = curves.iter().partition(|it| is_on(rect, radius, it));
    // Curves that lie on an outline can still leave a gap in it.
    let is_all_of = |curves: &[&PathCurve], rect: Rect, radius: Corners| {
        let area = curves.iter().map(|it| area_beside(it)).sum::<f64>().abs();
        (area - area_of(rect, radius)).abs() <= NEAR * (rect.w + rect.h) + BULGE * rect.area()
    };
    if !is_all_of(&outer, rect, radius) {
        return None;
    }
    if inside.is_empty() {
        return Some(Shape {
            rect,
            radius,
            line: None,
        });
    }
    let ends: Vec<_> = inside
        .iter()
        .flat_map(|it| [at(it, 0.0), at(it, 1.0)])
        .collect();
    let inner = rect_around(&ends)?;
    let line = inner.x - rect.x;
    let gaps = [
        inner.y - rect.y,
        rect.x + rect.w - inner.x - inner.w,
        rect.y + rect.h - inner.y - inner.h,
    ];
    let inner_radius = radius.map(|it| (it - line).max(0.0));
    let is_line = gaps.iter().all(|gap| (gap - line).abs() <= NEAR)
        && inside.iter().all(|it| is_on(inner, inner_radius, it))
        && is_all_of(&inside, inner, inner_radius);
    is_line.then_some(Shape {
        rect,
        radius,
        line: Some(line),
    })
}

/// The point of a curve after this part of it.
fn at(curve: &PathCurve, part: f64) -> [f64; 2] {
    let along =
        |p: f32, b: f32, a: f32| f64::from(p) + f64::from(b) * part + f64::from(a) * part * part;
    [
        along(curve.p0.x, curve.b.x, curve.a.x),
        along(curve.p0.y, curve.b.y, curve.a.y),
    ]
}

/// The area between a curve and the left edge of the screen. The curves around a shape add up to
/// the area of the shape, because those that go up count less than nothing.
fn area_beside(curve: &PathCurve) -> f64 {
    let [x, bx, ax] = [curve.p0.x, curve.b.x, curve.a.x].map(f64::from);
    let [by, ay] = [curve.b.y, curve.a.y].map(f64::from);
    let area = x * (by + ay) + bx * (by / 2.0 + 2.0 * ay / 3.0) + ax * (by / 3.0 + ay / 2.0);
    f64::from(curve.sign) * area
}

fn area_of(rect: Rect, radius: Corners) -> f64 {
    let cut: f64 = radius.iter().map(|it| it * it).sum();
    rect.area() - cut * (1.0 - std::f64::consts::FRAC_PI_4)
}

fn rect_around(points: &[[f64; 2]]) -> Option<Rect> {
    let ends = |at: usize| {
        points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), it| {
                (least.min(it[at]), most.max(it[at]))
            })
    };
    let ((left, right), (top, bottom)) = (ends(0), ends(1));
    (left < right && top < bottom).then_some(Rect {
        x: left,
        y: top,
        w: right - left,
        h: bottom - top,
    })
}

/// How round the corners are, from the ends of the straight sides on the left and on the right.
fn radius_of(rect: Rect, points: &[[f64; 2]]) -> Corners {
    let ends = |side: f64| {
        points
            .iter()
            .filter(|it| (it[0] - side).abs() < 0.001)
            .fold((rect.h, rect.h), |(above, below), it| {
                let from_top = it[1] - rect.y;
                (above.min(from_top), below.min(rect.h - from_top))
            })
    };
    let (left, right) = (ends(rect.x), ends(rect.x + rect.w));
    [left.0, right.0, right.1, left.1]
}

/// How far a point is from the outline of a box. Less than 0 is inside.
fn beyond(
    rect: Rect,
    [top_left, top_right, bottom_right, bottom_left]: Corners,
    at: [f64; 2],
) -> f64 {
    let (across, down) = (at[0] - rect.x - rect.w / 2.0, at[1] - rect.y - rect.h / 2.0);
    let radius = match (across < 0.0, down < 0.0) {
        (true, true) => top_left,
        (false, true) => top_right,
        (false, false) => bottom_right,
        (true, false) => bottom_left,
    };
    let across = across.abs() - rect.w / 2.0 + radius;
    let down = down.abs() - rect.h / 2.0 + radius;
    if across > 0.0 && down > 0.0 {
        across.hypot(down) - radius
    } else {
        across.max(down) - radius
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, ContentMask, Path, PathBuilder, Pixels, point, px, size};

    use super::*;

    fn bounds([x, y, w, h]: [f32; 4]) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    /// Clockwise around a box with corners of this radius.
    fn trace(path: &mut PathBuilder, [x, y, w, h]: [f32; 4], radius: f32) {
        let at = |x: f32, y: f32| point(px(x), px(y));
        let (right, bottom, r) = (x + w, y + h, radius);
        path.move_to(at(x, y + r));
        for (from, to) in [
            (at(x, y + r), at(x + r, y)),
            (at(right - r, y), at(right, y + r)),
            (at(right, bottom - r), at(right - r, bottom)),
            (at(x + r, bottom), at(x, bottom - r)),
        ] {
            path.line_to(from);
            if r > 0. {
                path.arc_to(at(r, r), px(0.), false, true, to);
            }
        }
        path.close();
    }

    fn told(path: Path, scale: f32) -> Option<Shape> {
        let mask = ContentMask {
            bounds: bounds([0., 0., 200., 200.]),
        };
        read(&PaintedPath::new(path, scale, mask, gpui::red().into())).1
    }

    fn outlines(outlines: &[([f32; 4], f32)], scale: f32) -> Option<Shape> {
        let mut path = PathBuilder::fill();
        for &(rect, radius) in outlines {
            trace(&mut path, rect, radius);
        }
        told(path.build().expect("a path"), scale)
    }

    fn assert_is(shape: Option<Shape>, rect: [f64; 4], radius: f64, line: Option<f64>) {
        let shape = shape.expect("a box");
        let Rect { x, y, w, h } = shape.rect;
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.05, "{shape:?}");
        [x, y, w, h]
            .into_iter()
            .zip(rect)
            .for_each(|(a, b)| near(a, b));
        shape.radius.into_iter().for_each(|it| near(it, radius));
        assert_eq!(shape.line.is_some(), line.is_some(), "{shape:?}");
        near(shape.line.unwrap_or(0.), line.unwrap_or(0.));
    }

    #[test]
    fn a_filled_box_is_told_by_its_curves() {
        for radius in [0., 4., 13.75] {
            let shape = outlines(&[([10.25, 20.5, 27.5, 30.], radius)], 1.);
            assert_is(shape, [10.25, 20.5, 27.5, 30.], f64::from(radius), None);
        }
    }

    #[test]
    fn a_circle_is_a_box_as_round_as_can_be() {
        for size in [5.5, 22.4, 39., 158.6] {
            let radius = size / 2.;
            let shape = outlines(&[([10.3, 20.6, size, size], radius)], 1.);
            let rect = [10.3, 20.6, f64::from(size), f64::from(size)];
            assert_is(shape, rect, f64::from(radius), None);

            let inner = [10.8, 21.1, size - 1., size - 1.];
            let circles = [([10.3, 20.6, size, size], radius), (inner, radius - 0.5)];
            assert_is(outlines(&circles, 1.), rect, f64::from(radius), Some(0.5));
        }
    }

    #[test]
    fn a_line_around_a_box_has_the_width_between_its_edges() {
        for (outer, inner) in [(6., 4.5), (1., 0.), (0., 0.)] {
            let shape = outlines(
                &[
                    ([10.25, 20.5, 30., 30.], outer),
                    ([11.75, 22., 27., 27.], inner),
                ],
                1.,
            );
            assert_is(shape, [10.25, 20.5, 30., 30.], f64::from(outer), Some(1.5));
        }
    }

    #[test]
    fn the_box_is_in_pixels_of_the_screen() {
        let shape = outlines(&[([10.25, 20.5, 27.5, 30.], 4.)], 2.);
        assert_is(shape, [20.5, 41., 55., 60.], 8., None);
    }

    #[test]
    fn a_path_of_another_form_is_no_box() {
        let mut mark = PathBuilder::fill();
        let corners = [(10., 20.), (30., 20.), (30., 40.), (20., 30.), (10., 40.)];
        mark.add_polygon(&corners.map(|(x, y)| point(px(x), px(y))), true);
        assert_eq!(told(mark.build().expect("a path"), 1.), None);

        // Two boxes beside each other, and a line that is wider on one side.
        for boxes in [
            [[10., 20., 10., 10.], [30., 20., 10., 10.]],
            [[10., 20., 30., 30.], [12., 21., 26., 28.]],
        ] {
            assert_eq!(outlines(&boxes.map(|it| (it, 0.)), 1.), None, "{boxes:?}");
        }
    }
}
