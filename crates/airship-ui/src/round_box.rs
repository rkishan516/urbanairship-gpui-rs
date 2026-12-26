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

/// Paints the shadows below a box. Those inside its edge are left out.
pub(crate) fn paint_shadows(
    bounds: Bounds<Pixels>,
    radii: Corners<Pixels>,
    shadows: &[BoxShadow],
    window: &mut Window,
) {
    for shadow in shadows.iter().filter(|shadow| !shadow.inset) {
        let shape = (bounds + shadow.offset).dilate(shadow.spread_radius);
        let round = radii.map(|radius| spread(*radius, shadow.spread_radius));
        let round = fit_radii(round, shape.size);
        if suits_quad(round, shape.size) {
            window.paint_drop_shadows(bounds, round, std::slice::from_ref(shadow));
            continue;
        }
        let layers = soft_layers(shadow.color.a, shadow.blur_radius, window.scale_factor());
        for (outset, alpha) in layers {
            let shape = shape.dilate(outset);
            let round = round.map(|radius| (*radius + outset).max(px(0.)));
            if shape.is_empty() {
                break;
            }
            if let Some(path) = area(shape, fit_radii(round, shape.size)) {
                window.paint_path(path, shadow.color.alpha(alpha));
            }
        }
    }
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

fn area(bounds: Bounds<Pixels>, radii: Corners<Pixels>) -> Option<Path> {
    let mut path = PathBuilder::fill();
    trace(
        &mut path,
        bounds,
        radii.map(|radius| point(*radius, *radius)),
    );
    path.build().ok()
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
