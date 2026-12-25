//! The line around several boxes that touch.

use gpui::{Bounds, Path, PathBuilder, Pixels, Point, point, px};

/// A closed line of horizontal and vertical edges, with what it surrounds on its right.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Outline(Vec<Point<Pixels>>);

type Cell = (usize, usize);

/// The outlines of what `boxes` cover when each grows by `reach` on all sides.
pub(crate) fn around(boxes: &[Bounds<Pixels>], reach: Pixels) -> Vec<Outline> {
    let boxes: Vec<_> = boxes.iter().map(|it| it.dilate(reach)).collect();
    let xs = sorted(boxes.iter().flat_map(|it| [it.left(), it.right()]));
    let ys = sorted(boxes.iter().flat_map(|it| [it.top(), it.bottom()]));
    let is_covered = |x: Option<usize>, y: Option<usize>| {
        let (Some(x), Some(y)) = (x, y) else {
            return false;
        };
        let (Some(right), Some(bottom)) = (xs.get(x + 1), ys.get(y + 1)) else {
            return false;
        };
        boxes.iter().any(|it| {
            it.left() <= xs[x]
                && *right <= it.right()
                && it.top() <= ys[y]
                && *bottom <= it.bottom()
        })
    };

    let mut edges: Vec<(Cell, Cell)> = Vec::new();
    for x in 0..xs.len() {
        for y in 0..ys.len() {
            if !is_covered(Some(x), Some(y)) {
                continue;
            }
            let sides = [
                ((Some(x), y.checked_sub(1)), (x, y), (x + 1, y)),
                ((Some(x + 1), Some(y)), (x + 1, y), (x + 1, y + 1)),
                ((Some(x), Some(y + 1)), (x + 1, y + 1), (x, y + 1)),
                ((x.checked_sub(1), Some(y)), (x, y + 1), (x, y)),
            ];
            let open = sides.into_iter().filter(|((x, y), ..)| !is_covered(*x, *y));
            edges.extend(open.map(|(_, from, to)| (from, to)));
        }
    }

    let mut outlines = Vec::new();
    while let Some((start, mut at)) = edges.pop() {
        let mut corners = vec![start];
        while at != start {
            let from = corners[corners.len() - 1];
            // Two edges go on from here where boxes meet at a corner only. The turn to the right
            // stays with the same box.
            let is_right = |to: Cell| turn(from, at, to) > 0;
            let next = edges
                .iter()
                .position(|edge| edge.0 == at && is_right(edge.1));
            let next = next.or_else(|| edges.iter().position(|edge| edge.0 == at));
            let Some(next) = next else { break };
            corners.push(at);
            at = edges.swap_remove(next).1;
        }
        let count = corners.len();
        let is_corner = |ix: &usize| {
            let (before, after) = ((ix + count - 1) % count, (ix + 1) % count);
            turn(corners[before], corners[*ix], corners[after]) != 0
        };
        let corners = (0..count).filter(is_corner).map(|ix| corners[ix]);
        outlines.push(Outline(corners.map(|(x, y)| point(xs[x], ys[y])).collect()));
    }
    outlines
}

fn sorted(values: impl Iterator<Item = Pixels>) -> Vec<Pixels> {
    let mut values: Vec<_> = values.collect();
    values.sort_by(|a, b| f32::from(*a).total_cmp(&f32::from(*b)));
    values.dedup();
    values
}

/// Positive where the way from `a` over `b` to `c` turns right, and 0 where it goes straight on.
fn turn(a: Cell, b: Cell, c: Cell) -> i64 {
    let way = |from: usize, to: usize| to as i64 - from as i64;
    way(a.0, b.0) * way(b.1, c.1) - way(a.1, b.1) * way(b.0, c.0)
}

/// One pixel towards `to`, which is straight across or down from `from`.
fn step(from: Point<Pixels>, to: Point<Pixels>) -> Point<f32> {
    let sign = |by: Pixels| match f32::from(by) {
        0. => 0.,
        by => by.signum(),
    };
    point(sign(to.x - from.x), sign(to.y - from.y))
}

fn moved(from: Point<Pixels>, way: Point<f32>, by: Pixels) -> Point<Pixels> {
    from + point(by * way.x, by * way.y)
}

impl Outline {
    pub(crate) fn as_box(&self) -> Option<Bounds<Pixels>> {
        let [first, _, opposite, _] = self.0.as_slice() else {
            return None;
        };
        let near = point(first.x.min(opposite.x), first.y.min(opposite.y));
        let far = point(first.x.max(opposite.x), first.y.max(opposite.y));
        Some(Bounds::from_corners(near, far))
    }

    /// Every corner with the way that leads to it and the way on.
    fn corners(&self) -> impl Iterator<Item = (Point<Pixels>, Point<f32>, Point<f32>)> {
        let count = self.0.len();
        (0..count).map(move |ix| {
            let (before, at) = (self.0[(ix + count - 1) % count], self.0[ix]);
            (at, step(before, at), step(at, self.0[(ix + 1) % count]))
        })
    }

    /// The same outline further out, or further in for a negative distance.
    fn grown(&self, by: Pixels) -> Self {
        let corners = self.corners().map(|(at, way, next)| {
            let out = point(way.y + next.y, -way.x - next.x);
            moved(at, out, by)
        });
        Self(corners.collect())
    }

    /// A line of `width` whose middle is `by` outside this outline, with round corners.
    pub(crate) fn stroke(&self, by: Pixels, width: Pixels, radius: Pixels) -> Option<Path> {
        let outline = self.grown(by);
        let count = outline.0.len();
        let length = |from: usize, to: usize| {
            let way = outline.0[to % count] - outline.0[from % count];
            way.x.abs() + way.y.abs()
        };
        let mut path = PathBuilder::stroke(width);
        for (ix, (at, way, next)) in outline.corners().enumerate() {
            let shortest = length(ix + count - 1, ix).min(length(ix, ix + 1));
            let radius = radius.min(shortest / 2.);
            let start = moved(at, way, -radius);
            if ix == 0 {
                path.move_to(start);
            } else {
                path.line_to(start);
            }
            let is_right = way.x * next.y - way.y * next.x > 0.;
            let end = moved(at, next, radius);
            if radius > px(0.) {
                path.arc_to(point(radius, radius), px(0.), false, is_right, end);
            }
        }
        path.close();
        path.build().ok()
    }
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    fn boxes(boxes: &[[f32; 4]]) -> Vec<Bounds<Pixels>> {
        let bounds = boxes.iter().map(|[left, top, right, bottom]| {
            let extent = size(px(right - left), px(bottom - top));
            Bounds::new(point(px(*left), px(*top)), extent)
        });
        bounds.collect()
    }

    /// The corners of each outline, from the one that is furthest up and then left.
    fn corners(outlines: &[Outline]) -> Vec<Vec<(f32, f32)>> {
        let mut all: Vec<_> = outlines
            .iter()
            .map(|outline| {
                let corners = outline
                    .0
                    .iter()
                    .map(|it| (f32::from(it.x), f32::from(it.y)));
                let mut corners: Vec<_> = corners.collect();
                let first = |a: &(f32, f32), b: &(f32, f32)| {
                    (a.1.total_cmp(&b.1)).then(a.0.total_cmp(&b.0))
                };
                let start = corners.iter().enumerate().min_by(|a, b| first(a.1, b.1));
                let start = start.map_or(0, |(ix, _)| ix);
                corners.rotate_left(start);
                corners
            })
            .collect();
        all.sort_by(|a, b| a[0].1.total_cmp(&b[0].1).then(a[0].0.total_cmp(&b[0].0)));
        all
    }

    #[test]
    fn one_box_has_one_outline_around_it() {
        let outlines = around(&boxes(&[[10., 20., 50., 40.]]), px(2.));
        assert_eq!(outlines[0].as_box(), Some(boxes(&[[8., 18., 52., 42.]])[0]));
        assert_eq!(outlines.len(), 1);
    }

    #[test]
    fn rows_that_the_ring_joins_have_one_outline() {
        // A link that ends early in the second row, as measured in a browser.
        let rows = [[92., 50., 203., 67.], [50., 68., 103., 85.]];
        let outlines = around(&boxes(&rows), px(2.));
        let expected = [
            (90., 48.),
            (205., 48.),
            (205., 69.),
            (105., 69.),
            (105., 87.),
            (48., 87.),
            (48., 66.),
            (90., 66.),
        ];
        assert_eq!(corners(&outlines), [expected]);
        assert_eq!(outlines[0].as_box(), None);
    }

    #[test]
    fn rows_that_do_not_meet_side_by_side_can_still_touch() {
        let rows = [[133., 50., 213., 67.], [50., 68., 130., 85.]];
        assert_eq!(around(&boxes(&rows), px(2.)).len(), 1);
    }

    #[test]
    fn rows_far_from_each_other_have_an_outline_each() {
        let rows = [[92., 50., 203., 67.], [50., 74., 103., 91.]];
        let outlines = around(&boxes(&rows), px(2.));
        assert_eq!(outlines.len(), 2);
        assert!(outlines.iter().all(|it| it.as_box().is_some()));
    }

    #[test]
    fn boxes_that_meet_at_a_corner_only_keep_their_own_outlines() {
        let touching = [[0., 0., 10., 10.], [10., 10., 20., 20.]];
        let outlines = around(&boxes(&touching), px(0.));
        assert_eq!(outlines.len(), 2);
        assert!(outlines.iter().all(|it| it.as_box().is_some()));
    }

    #[test]
    fn two_runs_of_a_row_are_one_box() {
        let runs = [[0., 0., 30., 17.], [30., 0., 70., 17.]];
        let outlines = around(&boxes(&runs), px(0.));
        assert_eq!(
            corners(&outlines),
            [[(0., 0.), (70., 0.), (70., 17.), (0., 17.)]]
        );
    }

    #[test]
    fn an_outline_grows_at_every_corner() {
        let steps = [[0., 0., 40., 10.], [0., 10., 20., 30.]];
        let grown = around(&boxes(&steps), px(0.))[0].grown(px(1.));
        let expected = [
            (-1., -1.),
            (41., -1.),
            (41., 11.),
            (21., 11.),
            (21., 31.),
            (-1., 31.),
        ];
        assert_eq!(corners(&[grown]), [expected]);
    }

    #[test]
    fn no_box_has_no_outline() {
        assert_eq!(around(&[], px(2.)), []);
    }
}
