//! Boxes with corners as round as in CSS.
//!
//! A corner of GPUI's own boxes takes at most half of the short side. In CSS one corner can take
//! all of a side that its neighbours leave free.

use gpui::{
    Background, BorderStyle, Bounds, BoxShadow, Corners, Edges, Hsla, Path, PathBuilder, Pixels,
    Point, Size, Window, point, px, quad,
};

/// How round the corners of a box are if `radii` do not fit: all of them shrink by one factor.
#[doc(hidden)]
pub fn fit_radii(radii: Corners<Pixels>, size: Size<Pixels>) -> Corners<Pixels> {
    let radii = radii.map(|radius| (*radius).max(px(0.)));
    let share = |side: Pixels, one: Pixels, other: Pixels| match one + other {
        both if both > side => side.max(px(0.)) / both,
        _ => 1.,
    };
    let factor = share(size.width, radii.top_left, radii.top_right)
        .min(share(size.width, radii.bottom_left, radii.bottom_right))
        .min(share(size.height, radii.top_left, radii.bottom_left))
        .min(share(size.height, radii.top_right, radii.bottom_right));
    radii.map(|radius| *radius * factor)
}

/// Whether GPUI draws a box with these corners by itself.
pub(crate) fn suits_quad(radii: Corners<Pixels>, size: Size<Pixels>) -> bool {
    // Two equal corners that shrink need not come out as exactly half of the side.
    radii.max() <= size.width.min(size.height) / 2. + px(0.01)
}

/// Paints a box whose corners can be rounder than GPUI makes them.
#[doc(hidden)]
pub fn paint_box(
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    fill: impl Into<Background>,
    border: Edges<Pixels>,
    border_color: Hsla,
    window: &mut Window,
) {
    let radii = fit_radii(radii, bounds.size);
    let fill = fill.into();
    if suits_quad(radii, bounds.size) {
        let style = BorderStyle::Solid;
        return window.paint_quad(quad(bounds, radii, fill, border, border_color, style));
    }
    let (bounds, border) = on_pixels(bounds, border, window.scale_factor());
    paint_paths(bounds, radii, fill, border, border_color, window);
}

/// Like [`paint_box`], but a side that lies between two pixels is soft and is not moved to one of
/// them, as in an SVG.
#[doc(hidden)]
pub fn paint_shape_box(
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    fill: impl Into<Background>,
    border: Edges<Pixels>,
    border_color: Hsla,
    window: &mut Window,
) {
    if is_on_pixels(bounds, border, window.scale_factor()) {
        return paint_box(bounds, radii, fill, border, border_color, window);
    }
    let radii = fit_radii(radii, bounds.size);
    paint_paths(bounds, radii, fill.into(), border, border_color, window);
}

fn paint_paths(
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    fill: Background,
    border: Edges<Pixels>,
    border_color: Hsla,
    window: &mut Window,
) {
    if !fill.is_transparent()
        && let Some(path) = area(bounds, radii)
    {
        window.paint_path(path, fill);
    }
    if !border_color.is_transparent()
        && border != Edges::default()
        && let Some(path) = frame(bounds, radii, border)
    {
        window.paint_path(path, border_color);
    }
}

/// The corners with which GPUI draws `shadow` by itself, if it can. A sharp one that shows only
/// around a round box is better as a path, whose edge along the box is smooth. None at all is drawn
/// by nobody: [`paint_shadow_layers`] finds nothing to paint then.
pub(crate) fn radii_in_gpui(
    shadow: &BoxShadow,
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    shows_around: bool,
) -> Option<Corners<Pixels>> {
    let is_sharp = shadow.blur_radius <= px(0.);
    let (shape, round) = shape_of(shadow, bounds, radii)?;
    let is_path = shows_around && is_sharp && radii != Corners::default();
    (suits_quad(round, shape.size) && !is_path).then_some(round)
}

/// Paints `shadow` as paths, for what GPUI cannot make. The box can leave them out by itself, if it
/// shows only around that, and so can what is outside of `outlines`: that costs no path more.
pub(crate) fn paint_shadow_layers(
    shadow: &BoxShadow,
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    shows_around: bool,
    outlines: impl Iterator<Item = (Bounds<Pixels>, Corners<Pixels>)>,
    window: &mut Window,
) {
    let scale = window.scale_factor();
    let mask = window.content_mask().bounds;
    let Some((shape, round)) = shape_of(shadow, bounds, radii) else {
        return;
    };
    let hole = shows_around.then(|| corner_points(bounds, fit_radii(radii, bounds.size), scale));
    let outlines: Vec<_> = outlines
        .map(|(bounds, radii)| {
            let (bounds, _) = on_pixels(bounds, Edges::default(), scale);
            corner_points(bounds, radii, scale)
        })
        .collect();
    for (shape, round, color) in layers_of(shadow, shape, round, scale) {
        if shape.intersect(&mask).is_empty() {
            continue;
        }
        let whole = corner_points(shape, round, scale);
        let area = outlines.iter().fold(whole, |area, it| common(area, it));
        if area.len() > 2
            && let Some(path) = area_without(&area, hole.as_deref())
        {
            window.paint_path(path, color);
        }
    }
}

/// Where a shadow of a box is, and how round. One whose spread takes all of a side is not there, also
/// not its blur.
fn shape_of(
    shadow: &BoxShadow,
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
) -> Option<(Bounds<Pixels>, Corners<Pixels>)> {
    let shape = (bounds + shadow.offset).dilate(shadow.spread_radius);
    let round = radii.map(|radius| spread(*radius, shadow.spread_radius));
    (!shape.is_empty()).then(|| (shape, fit_radii(round, shape.size)))
}

/// The areas over each other that look like `shadow`, which has this `shape`.
fn layers_of(
    shadow: &BoxShadow,
    shape: Bounds<Pixels>,
    round: Corners<Pixels>,
    scale: f32,
) -> impl Iterator<Item = (Bounds<Pixels>, Corners<Pixels>, Hsla)> {
    let layers = soft_layers(shadow.color.a, shadow.blur_radius, scale);
    let color = shadow.color;
    let layers = layers.into_iter().map(move |(outset, alpha)| {
        let shape = shape.dilate(outset);
        let round = round.map(|radius| (*radius + outset).max(px(0.)));
        (shape, fit_radii(round, shape.size), color.alpha(alpha))
    });
    layers.take_while(|(shape, ..)| !shape.is_empty())
}

/// The radius of a corner of a shadow that is larger by `by`. In CSS a corner that is nearly
/// square stays so.
fn spread(radius: Pixels, by: Pixels) -> Pixels {
    let share = if by > px(0.) && radius < by {
        1. + (radius / by - 1.).powi(3)
    } else {
        1.
    };
    (radius + by * share).max(px(0.))
}

/// Shapes over each other that together look like the blurred edge of one with `alpha`: how much
/// larger each one is, and its own alpha. The largest comes first.
fn soft_layers(alpha: f32, sigma: Pixels, scale: f32) -> Vec<(Pixels, f32)> {
    let sigma = f32::from(sigma);
    if sigma <= 0. {
        return vec![(px(0.), alpha)];
    }
    let count = (4. * sigma * scale).ceil().clamp(1., 24.) as usize;
    let step = 4. * sigma / count as f32;
    let mut below = 0.;
    let layer = |at: usize| {
        let outset = 2. * sigma - step * at as f32;
        // Close to the share of a normal distribution that is further inside.
        let share = 1. / (1. + (1.7 * (outset - step / 2.) / sigma).exp());
        let together = if at + 1 == count {
            alpha
        } else {
            alpha * share
        };
        let own = if below < 1. {
            1. - (1. - together) / (1. - below)
        } else {
            0.
        };
        below = together;
        (px(outset), own)
    };
    (0..count).map(layer).collect()
}

/// Rows of pixels that together have the shape of the box, for what GPUI cannot make as round.
/// Those above and below `visible` are left out: a box can be higher than any screen.
pub(crate) fn rows(
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    visible: Bounds<Pixels>,
    scale: f32,
) -> Vec<Bounds<Pixels>> {
    let (bounds, _) = on_pixels(bounds, Edges::default(), scale);
    let radii = radii.map(|radius| f32::from(*radius) * scale);
    let height = (f32::from(bounds.size.height) * scale).round() as usize;
    // How far the arc is from the side in the middle of a row.
    let inset = |radius: f32, row: usize| {
        let rest = (radius - row as f32 - 0.5).max(0.);
        (radius - (radius * radius - rest * rest).sqrt()).round()
    };
    let sides = |row: usize| {
        let below = height - 1 - row;
        [
            inset(radii.top_left, row).max(inset(radii.bottom_left, below)),
            inset(radii.top_right, row).max(inset(radii.bottom_right, below)),
        ]
    };
    let row_at = |at: Pixels| f32::from(at - bounds.top()) * scale;
    let first = row_at(visible.top()).floor() as usize;
    let last = (row_at(visible.bottom()).ceil() as usize).min(height);
    let straight = {
        let above = radii.top_left.max(radii.top_right).ceil() as usize;
        let below = radii.bottom_left.max(radii.bottom_right).ceil() as usize;
        above..height.saturating_sub(below)
    };
    let mut rows = Vec::new();
    let mut start = first;
    let mut end = first;
    while end < last {
        end = if straight.contains(&end) {
            straight.end.min(last)
        } else {
            end + 1
        };
        if end < last && sides(end) == sides(start) {
            continue;
        }
        let [left, right] = sides(start).map(|inset| px(inset / scale));
        let top = bounds.top() + px(start as f32 / scale);
        let bottom = bounds.top() + px(end as f32 / scale);
        let part = Bounds::from_corners(
            point(bounds.left() + left, top),
            point(bounds.right() - right, bottom),
        );
        if !part.is_empty() {
            rows.push(part);
        }
        start = end;
    }
    rows
}

/// GPUI does this to a box, but not to a path.
pub(crate) fn on_pixels(
    bounds: Bounds<Pixels>,
    border: Edges<Pixels>,
    scale: f32,
) -> (Bounds<Pixels>, Edges<Pixels>) {
    let round = |at: Pixels| px((f32::from(at) * scale - 0.5).ceil() / scale);
    let corner = |at: Point<Pixels>| at.map(round);
    let bounds = Bounds::from_corners(corner(bounds.origin), corner(bounds.bottom_right()));
    let border = border.map(|width| match *width {
        width if width <= px(0.) => px(0.),
        width => round(width).max(px(1. / scale)),
    });
    (bounds, border)
}

fn is_on_pixels(bounds: Bounds<Pixels>, border: Edges<Pixels>, scale: f32) -> bool {
    let is_whole = |at: Pixels| {
        let at = f32::from(at) * scale;
        (at - at.round()).abs() < 0.01
    };
    let ends = [bounds.origin, bounds.bottom_right()];
    ends.iter().all(|at| is_whole(at.x) && is_whole(at.y))
        && [border.top, border.right, border.bottom, border.left]
            .into_iter()
            .all(is_whole)
}

fn area(bounds: Bounds<Pixels>, radii: Corners<Pixels>) -> Option<Path> {
    let mut path = PathBuilder::fill();
    trace(
        &mut path,
        bounds,
        radii.map(|radius| point(*radius, *radius)),
    );
    path.build().ok()
}

/// The part of the area in `outline` that is not in `hole`. Both go clockwise around a shape
/// without dents.
fn area_without(outline: &[Point<Pixels>], hole: Option<&[Point<Pixels>]>) -> Option<Path> {
    let mut path = PathBuilder::fill();
    let parts = match hole {
        Some(hole) => parts_without(outline, hole),
        None => vec![outline.to_vec()],
    };
    for part in parts {
        path.add_polygon(&part, true);
    }
    path.build().ok()
}

/// The outline of a box, clockwise, in lines that are close to its round corners.
fn corner_points(bounds: Bounds<Pixels>, radii: Corners<Pixels>, scale: f32) -> Vec<Point<Pixels>> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let corners = [
        (bounds.origin, radii.top_left, 1., 1., PI),
        (bounds.top_right(), radii.top_right, -1., 1., 3. * FRAC_PI_2),
        (bounds.bottom_right(), radii.bottom_right, -1., -1., 0.),
        (bounds.bottom_left(), radii.bottom_left, 1., -1., FRAC_PI_2),
    ];
    let mut points = Vec::new();
    for (corner, radius, across, down, start) in corners {
        if radius <= px(0.) {
            points.push(corner);
            continue;
        }
        let center = corner + point(radius * across, radius * down);
        // The arc is then at most a twentieth of a pixel away from its lines.
        let count = (2.5 * (f32::from(radius) * scale).sqrt()).ceil().max(1.);
        for step in 0..=count as usize {
            let angle = start + FRAC_PI_2 * step as f32 / count;
            points.push(center + point(radius * angle.cos(), radius * angle.sin()));
        }
    }
    without_short_lines(points)
}

/// Where two arcs meet, there would be a line that is too short to have a direction.
fn without_short_lines(mut points: Vec<Point<Pixels>>) -> Vec<Point<Pixels>> {
    points.dedup_by(|it, before| (*it - *before).magnitude() < 0.01);
    while points.len() > 1 && (points[0] - points[points.len() - 1]).magnitude() < 0.01 {
        points.pop();
    }
    points
}

/// The outline of what is in both shapes. They go clockwise and have no dents, and so does this one.
fn common(mut outline: Vec<Point<Pixels>>, shape: &[Point<Pixels>]) -> Vec<Point<Pixels>> {
    for (side, &start) in shape.iter().enumerate() {
        let depth = depth_beside(start, shape[(side + 1) % shape.len()]);
        let depths: Vec<_> = outline.iter().map(|it| depth(*it)).collect();
        if depths.iter().all(|depth| *depth >= 0.) {
            continue;
        }
        let mut kept = Vec::with_capacity(outline.len() + 1);
        for (at, &from) in outline.iter().enumerate() {
            let next = (at + 1) % outline.len();
            let (first, last) = (depths[at], depths[next]);
            if first >= 0. {
                kept.push(from);
            }
            if (first >= 0.) != (last >= 0.) {
                kept.push(from + (outline[next] - from) * (first / (first - last)));
            }
        }
        outline = kept;
    }
    without_short_lines(outline)
}

/// How far a point is on the inner side of the line from `start` to `end`, a side of a shape that
/// goes clockwise.
fn depth_beside(start: Point<Pixels>, end: Point<Pixels>) -> impl Fn(Point<Pixels>) -> f32 {
    let along = (end - start).map(f32::from);
    let length = along.x.hypot(along.y);
    move |it| {
        let it = (it - start).map(f32::from);
        (along.x * it.y - along.y * it.x) / length
    }
}

/// The outlines of what is in `outline` and not in `hole`: a few areas next to the hole, or all of
/// `outline` and the hole in it.
///
/// No two of the lines lie on each other. GPUI smooths each one by itself, so there would be a thin
/// line where nothing is to be seen.
fn parts_without(outline: &[Point<Pixels>], hole: &[Point<Pixels>]) -> Vec<Vec<Point<Pixels>>> {
    let lines = || (0..outline.len()).map(|at| (outline[at], outline[(at + 1) % outline.len()]));
    let inside: Vec<_> = lines().map(|(from, to)| inside(hole, from, to)).collect();
    if inside.iter().all(Option::is_none) {
        let is_around = hole
            .first()
            .is_some_and(|it| self::inside(outline, *it, *it).is_some());
        let mut parts = vec![outline.to_vec()];
        parts.extend(is_around.then(|| hole.to_vec()));
        return parts;
    }
    let mut parts = Vec::new();
    // What follows the first line that goes into the hole ends with that line.
    let Some(first) = inside
        .iter()
        .position(|it| it.is_some_and(|it| it.enters.is_some()))
    else {
        return parts;
    };
    let mut part = Vec::new();
    let mut left_by = None;
    let count = outline.len();
    for at in (first..=first + count).map(|at| at % count) {
        let from = outline[at];
        let along = outline[(at + 1) % count] - from;
        if left_by.is_some() {
            part.push(from);
        }
        let Some(within) = inside[at] else {
            continue;
        };
        if let (Some((share, side)), Some(left_by)) = (within.enters, left_by.take()) {
            part.push(from + along * share);
            // Back along the hole to where the line left it.
            let mut side = side;
            while side != left_by {
                part.push(hole[side]);
                side = (side + hole.len() - 1) % hole.len();
            }
            parts.push(std::mem::take(&mut part));
        }
        if let Some((share, side)) = within.leaves {
            part = vec![from + along * share];
            left_by = Some(side);
        }
    }
    parts
}

/// Which share of a line is in a shape.
#[derive(Clone, Copy)]
struct Inside {
    /// Where the line comes in, and through which side of the shape. `None` if it begins inside.
    enters: Option<(f32, usize)>,
    /// The same for where it goes out.
    leaves: Option<(f32, usize)>,
}

/// The part of the line that is in `shape` or on its edge. The shape goes clockwise and has no
/// dents.
fn inside(shape: &[Point<Pixels>], from: Point<Pixels>, to: Point<Pixels>) -> Option<Inside> {
    // Lines this close to each other are one.
    const NEAR: f32 = 0.01;
    let mut enters: Option<(f32, usize)> = None;
    let mut leaves: Option<(f32, usize)> = None;
    for (side, &start) in shape.iter().enumerate() {
        let depth = depth_beside(start, shape[(side + 1) % shape.len()]);
        let (first, last) = (depth(from) + NEAR, depth(to) + NEAR);
        let share = first / (first - last);
        match (first >= 0., last >= 0.) {
            (true, true) => {}
            (false, false) => return None,
            (false, true) if enters.is_none_or(|(most, _)| share > most) => {
                enters = Some((share, side));
            }
            (true, false) if leaves.is_none_or(|(least, _)| share < least) => {
                leaves = Some((share, side));
            }
            _ => {}
        }
    }
    let is_empty =
        matches!((enters, leaves), (Some((enters, _)), Some((leaves, _))) if enters >= leaves);
    (!is_empty).then_some(Inside { enters, leaves })
}

/// What is between the box and the box inside its border.
fn frame(bounds: Bounds<Pixels>, radii: Corners<Pixels>, border: Edges<Pixels>) -> Option<Path> {
    let mut path = PathBuilder::fill();
    trace(
        &mut path,
        bounds,
        radii.map(|radius| point(*radius, *radius)),
    );
    let start = bounds.origin + point(border.left, border.top);
    let end = bounds.bottom_right() - point(border.right, border.bottom);
    if start.x < end.x && start.y < end.y {
        let rest = |radius: Pixels, across: Pixels, down: Pixels| {
            point((radius - across).max(px(0.)), (radius - down).max(px(0.)))
        };
        let inner = Corners {
            top_left: rest(radii.top_left, border.left, border.top),
            top_right: rest(radii.top_right, border.right, border.top),
            bottom_right: rest(radii.bottom_right, border.right, border.bottom),
            bottom_left: rest(radii.bottom_left, border.left, border.bottom),
        };
        trace(&mut path, Bounds::from_corners(start, end), inner);
    }
    path.build().ok()
}

/// Adds the outline of a box, clockwise. Each corner is a quarter of an ellipse.
fn trace(path: &mut PathBuilder, bounds: Bounds<Pixels>, radii: Corners<Point<Pixels>>) {
    let across = |radius: Point<Pixels>| point(radius.x, px(0.));
    let down = |radius: Point<Pixels>| point(px(0.), radius.y);
    let start = bounds.origin + down(radii.top_left);
    let corners = [
        (
            radii.top_left,
            start,
            bounds.origin + across(radii.top_left),
        ),
        (
            radii.top_right,
            bounds.top_right() - across(radii.top_right),
            bounds.top_right() + down(radii.top_right),
        ),
        (
            radii.bottom_right,
            bounds.bottom_right() - down(radii.bottom_right),
            bounds.bottom_right() - across(radii.bottom_right),
        ),
        (
            radii.bottom_left,
            bounds.bottom_left() + across(radii.bottom_left),
            bounds.bottom_left() - down(radii.bottom_left),
        ),
    ];
    path.move_to(start);
    for (radius, from, to) in corners {
        path.line_to(from);
        if radius.x > px(0.) && radius.y > px(0.) {
            path.arc_to(radius, px(0.), false, true, to);
        }
    }
    path.close();
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    /// The radii clockwise from the top left.
    fn fitted(width: f32, height: f32, radii: [f32; 4]) -> [f32; 4] {
        let [top_left, top_right, bottom_right, bottom_left] = radii.map(px);
        let radii = Corners {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        };
        let radii = fit_radii(radii, size(px(width), px(height)));
        [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(|radius| (f32::from(radius) * 100.).round() / 100.)
    }

    #[test]
    fn corners_shrink_together_until_they_fit() {
        let cases = [
            (
                "they fit",
                (100., 100.),
                [10., 20., 30., 40.],
                [10., 20., 30., 40.],
            ),
            (
                "round at the top",
                (370., 46.),
                [40., 40., 0., 0.],
                [40., 40., 0., 0.],
            ),
            (
                "one corner",
                (100., 40.),
                [40., 0., 0., 0.],
                [40., 0., 0., 0.],
            ),
            ("a pill", (100., 20.), [50.; 4], [10.; 4]),
            (
                "the left side",
                (300., 46.),
                [40., 0., 0., 20.],
                [30.67, 0., 0., 15.33],
            ),
            (
                "one side for all",
                (60., 200.),
                [60., 60., 20., 0.],
                [30., 30., 10., 0.],
            ),
            (
                "opposite corners",
                (50., 50.),
                [50., 0., 50., 0.],
                [50., 0., 50., 0.],
            ),
            ("nothing", (0., 0.), [8.; 4], [0.; 4]),
            ("less than nothing", (10., 10.), [-4., 0., 0., 0.], [0.; 4]),
        ];
        for (name, (width, height), radii, expected) in cases {
            assert_eq!(fitted(width, height, radii), expected, "{name}");
        }
    }

    #[test]
    fn what_is_around_a_hole_has_no_line_in_it() {
        let shape = |left: f32, top: f32, width: f32, height: f32, radii: [f32; 4]| {
            let bounds = Bounds::new(point(px(left), px(top)), size(px(width), px(height)));
            let [top_left, top_right, bottom_right, bottom_left] = radii.map(px);
            let radii = Corners {
                top_left,
                top_right,
                bottom_right,
                bottom_left,
            };
            corner_points(bounds, fit_radii(radii, bounds.size), 1.)
        };
        let twice_the_area = |outline: &[Point<Pixels>]| -> f32 {
            let from = outline[0];
            let points: Vec<_> = outline
                .iter()
                .map(|it| (*it - from).map(f32::from))
                .collect();
            let sides = points.windows(2);
            sides.map(|it| it[0].x * it[1].y - it[0].y * it[1].x).sum()
        };
        let round = [24.; 4];
        let leaf = [190., 10., 10., 10.];
        // The hole, the shape, and how many areas are left with how many pixels.
        let hole = shape(414., 515., 60., 40., [0.; 4]);
        let pill = shape(414., 515., 60., 20., [40.; 4]);
        let ring = shape(300., 300., 80., 80., round);
        let large = shape(20., 20., 300., 200., leaf);
        let cases = [
            (
                "the same",
                &hole,
                shape(414., 515., 60., 40., [0.; 4]),
                0,
                0.,
            ),
            (
                "moved",
                &hole,
                shape(418., 519., 60., 40., [0.; 4]),
                1,
                384.,
            ),
            (
                "to one side",
                &hole,
                shape(418., 515., 60., 40., [0.; 4]),
                1,
                160.,
            ),
            (
                "larger",
                &hole,
                shape(411., 512., 66., 46., [0.; 4]),
                2,
                636.,
            ),
            (
                "wider",
                &hole,
                shape(410., 515., 68., 40., [0.; 4]),
                2,
                320.,
            ),
            (
                "a cross",
                &hole,
                shape(424., 505., 40., 60., [0.; 4]),
                2,
                800.,
            ),
            ("inside", &hole, shape(420., 520., 20., 20., [0.; 4]), 0, 0.),
            (
                "far away",
                &hole,
                shape(614., 515., 60., 40., [0.; 4]),
                1,
                2400.,
            ),
            (
                "the same pill",
                &pill,
                shape(414., 515., 60., 20., [40.; 4]),
                0,
                0.,
            ),
            (
                "a round one",
                &ring,
                shape(300., 300., 80., 80., round),
                0,
                0.,
            ),
            ("a leaf", &large, shape(20., 20., 300., 200., leaf), 0, 0.),
        ];
        for (name, hole, shape, count, pixels) in cases {
            let parts = parts_without(&shape, hole);
            assert_eq!(parts.len(), count, "{name}: {parts:?}");
            // The hole in an area goes the same way around as the area.
            let mut areas = parts.iter().map(|part| twice_the_area(part) / 2.);
            let first = areas.next().unwrap_or(0.);
            let area = areas.fold(first, |sum, area| match name {
                "larger" => sum - area,
                _ => sum + area,
            });
            assert!((area - pixels).abs() < 2., "{name}: {area} pixels");
        }

        // One that is moved leaves a crescent, no part of which is well inside the hole.
        for (hole, by) in [(&ring, 4.), (&large, 7.), (&pill, 2.)] {
            let moved: Vec<_> = hole.iter().map(|it| *it + point(px(by), px(by))).collect();
            let parts = parts_without(&moved, hole);
            assert_eq!(parts.len(), 1, "{parts:?}");
            for (at, from) in parts[0].iter().enumerate() {
                let to = parts[0][(at + 1) % parts[0].len()];
                let middle = *from + (to - *from) * 0.5;
                let is_inside = hole.iter().enumerate().all(|(at, start)| {
                    let along = (hole[(at + 1) % hole.len()] - *start).map(f32::from);
                    let it = (middle - *start).map(f32::from);
                    along.x * it.y - along.y * it.x > 0.1 * along.x.hypot(along.y)
                });
                assert!(!is_inside, "{middle:?} is a line in the hole of {hole:?}");
            }
        }
    }

    #[test]
    fn what_two_shapes_have_in_common_is_one_shape() {
        let shape = |left: f32, top: f32, width: f32, height: f32, radius: f32| {
            let bounds = Bounds::new(point(px(left), px(top)), size(px(width), px(height)));
            corner_points(bounds, Corners::all(px(radius)), 1.)
        };
        let area = |outline: &[Point<Pixels>]| -> f32 {
            let next = |at: usize| outline[(at + 1) % outline.len()].map(f32::from);
            let lines = outline.iter().enumerate();
            let twice =
                lines.map(|(at, it)| it.x.as_f32() * next(at).y - it.y.as_f32() * next(at).x);
            twice.sum::<f32>() / 2.
        };
        let panel = shape(100., 100., 200., 100., 40.);
        let whole = area(&panel);
        for (name, other, expected) in [
            ("all of it", shape(90., 90., 220., 120., 0.), whole),
            ("the same", panel.clone(), whole),
            ("its left half", shape(0., 0., 200., 300., 0.), whole / 2.),
            ("well inside", shape(140., 140., 20., 20., 0.), 400.),
            ("outside of an arc", shape(100., 100., 8., 8., 0.), 0.),
            ("far away", shape(400., 100., 20., 20., 0.), 0.),
        ] {
            let both = common(other.clone(), &panel);
            assert!((area(&both) - expected).abs() < 1., "{name}: {both:?}");
            let turned = common(panel.clone(), &other);
            assert!((area(&turned) - expected).abs() < 1., "{name}: {turned:?}");
        }
    }

    #[test]
    fn a_shadow_is_rounder_by_its_spread() {
        let cases = [
            (0., 8., 0.),
            (4., 8., 11.),
            (8., 8., 16.),
            (20., 8., 28.),
            (20., -8., 12.),
            (4., -8., 0.),
        ];
        for (radius, by, expected) in cases {
            assert_eq!(spread(px(radius), px(by)), px(expected), "{radius} by {by}");
        }
    }

    #[test]
    fn a_shadow_ends_where_its_spread_takes_half_of_a_side() {
        let is_shown = |width: f32, height: f32, by: f32, blur: f32| {
            let bounds = Bounds::new(point(px(10.), px(10.)), size(px(width), px(height)));
            let shadow = BoxShadow {
                color: gpui::black(),
                offset: point(px(30.), px(4.)),
                blur_radius: px(blur),
                spread_radius: px(by),
                inset: false,
            };
            shape_of(&shadow, bounds, Corners::all(px(8.))).is_some()
        };
        for blur in [0., 8.] {
            for (width, height) in [(60., 30.), (30., 60.)] {
                assert!(is_shown(width, height, 0., blur));
                assert!(is_shown(width, height, -14., blur));
                assert!(!is_shown(width, height, -15., blur));
                assert!(!is_shown(width, height, -20., blur));
                assert!(!is_shown(width, height, -40., blur), "all of both sides");
            }
        }
    }

    #[test]
    fn soft_layers_add_up_to_the_blurred_edge() {
        let layers = soft_layers(0.5, px(5.), 1.);
        assert_eq!(layers.len(), 20);
        let mut sum = 0.;
        let mut sums = Vec::new();
        for (outset, alpha) in layers {
            sum += (1. - sum) * alpha;
            sums.push((f32::from(outset), sum));
        }
        assert!(sums[0].1 < 0.03, "it starts faint");
        let half = sums.iter().find(|(_, sum)| *sum >= 0.25).unwrap().0;
        assert!(
            (-1. ..=1.).contains(&half),
            "half as strong at the edge: {half}"
        );
        assert!((sums[19].1 - 0.5).abs() < 0.001);
    }

    #[test]
    fn rows_follow_the_corners() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(8.), px(4.)));
        let corners = Corners {
            top_left: px(4.),
            ..Corners::default()
        };
        let expected = [
            [12., 20., 18., 21.],
            [11., 21., 18., 22.],
            [10., 22., 18., 24.],
        ];
        assert_eq!(sides(&rows(bounds, corners, bounds, 1.)), expected);
    }

    fn sides(rows: &[Bounds<Pixels>]) -> Vec<[f32; 4]> {
        let sides = |it: &Bounds<Pixels>| [it.left(), it.top(), it.right(), it.bottom()];
        rows.iter().map(|it| sides(it).map(f32::from)).collect()
    }

    #[test]
    fn a_box_costs_no_more_rows_than_those_in_sight() {
        let window = Bounds::new(point(px(0.), px(0.)), size(px(480.), px(640.)));
        let corners = Corners::all(px(40.));
        let high = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(1e9)));
        let shown = sides(&rows(high, corners, window, 1.));
        assert!(shown.len() < 40, "{}", shown.len());
        assert_eq!(shown.last(), Some(&[0., 34., 200., 640.]));

        let low = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
        let part = Bounds::new(point(px(0.), px(70.)), size(px(200.), px(10.)));
        let whole = sides(&rows(low, corners, low, 1.));
        let mut inside: Vec<_> = whole
            .into_iter()
            .filter(|[_, top, _, bottom]| *top < 80. && *bottom > 70.)
            .collect();
        inside[0][1] = 70.;
        inside.last_mut().unwrap()[3] = 80.;
        assert_eq!(sides(&rows(low, corners, part, 1.)), inside);
    }
}
