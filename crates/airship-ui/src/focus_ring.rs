use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    Bounds, Corners, Edges, Hsla, IntoElement, Pixels, Styled, Window, canvas, point, px, rgb,
    transparent_black, white,
};

use crate::outline;
use crate::round_box::paint_box;
use crate::round_clip::{RoundedRect, outlines, paint_inside};

/// What shows that a control has the keyboard focus, like `outline` in CSS.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum FocusRing {
    /// The ring that a browser draws by itself: nearly black, with a white line around it.
    #[default]
    Auto,
    /// A line that follows the corners of the control.
    Solid {
        width: Pixels,
        color: Hsla,
        /// From the edge of the control to the line. A negative offset puts the line inside,
        /// where it shrinks no further than to a dot in the middle.
        offset: Pixels,
    },
    /// Nothing. People who use the keyboard can then not see where they are.
    None,
}

/// A line of two pixels with a gap of one pixel.
impl From<Hsla> for FocusRing {
    fn from(color: Hsla) -> Self {
        Self::Solid {
            width: px(2.),
            color,
            offset: px(1.),
        }
    }
}

/// One of the lines that a ring consists of.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    width: Pixels,
    color: Hsla,
    /// From the edge of the control to the outer edge of the line.
    reach: Pixels,
}

impl Line {
    /// The outer edge of the line around `bounds`. However far inside it is, there is room for the
    /// line on all sides.
    fn around(self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let size = bounds
            .size
            .map(|side| (side + self.reach * 2.).max(self.width * 2.));
        Bounds::centered_at(bounds.center(), size)
    }
}

impl FocusRing {
    /// The lowest line first.
    fn lines(self) -> Vec<Line> {
        let line = |width, color, reach| Line {
            width,
            color,
            reach,
        };
        match self {
            Self::Auto => vec![
                line(px(2.), white(), px(2.)),
                line(px(2.), rgb(0x101010).into(), px(1.)),
            ],
            Self::Solid {
                width,
                color,
                offset,
            } => vec![line(width, color, offset + width)],
            Self::None => Vec::new(),
        }
    }

    /// How round `line` is on its outside, around a corner of this radius.
    fn outer_radius(self, line: Line, corner: Pixels) -> Pixels {
        match self {
            Self::Auto => corner.max(px(3.)) + px(1.),
            _ if corner == px(0.) => corner,
            _ => (corner + line.reach).max(px(0.)),
        }
    }

    /// How far the ring sticks out of the control.
    pub(crate) fn reach(self) -> Pixels {
        let reaches = self.lines().into_iter().map(|line| line.reach);
        reaches.fold(px(0.), Pixels::max)
    }

    /// Paints the ring of a box, whose `bounds` include its border. The round corners around the
    /// box cut it.
    pub(crate) fn paint(
        self,
        bounds: Bounds<Pixels>,
        radii: Corners<Pixels>,
        has_border: bool,
        opacity: f32,
        window: &mut Window,
    ) {
        let area = bounds.dilate(self.reach());
        paint_inside(&outlines(), area, window, &mut |window| {
            self.paint_whole(bounds, radii, has_border, opacity, window);
        });
    }

    fn paint_whole(
        self,
        bounds: Bounds<Pixels>,
        radii: Corners<Pixels>,
        has_border: bool,
        opacity: f32,
        window: &mut Window,
    ) {
        // Browsers draw their own ring one pixel over a border, however wide that is.
        let inset = px(if self == Self::Auto && has_border {
            1.
        } else {
            0.
        });
        for line in self.lines() {
            let bounds = line.around(bounds.dilate(-inset));
            let radii = radii.map(|radius| self.outer_radius(line, *radius));
            let (width, color) = (Edges::all(line.width), line.color.opacity(opacity));
            paint_box(bounds, radii, transparent_black(), width, color, window);
        }
    }

    /// Paints one ring around all of `boxes` that it would touch, as for a link that goes on in
    /// the next row.
    pub(crate) fn paint_around(self, boxes: &[Bounds<Pixels>], window: &mut Window) {
        let lines = self.lines();
        let Some(top) = lines.last() else {
            return;
        };
        for outline in outline::around(boxes, top.reach) {
            if let Some(bounds) = outline.as_box() {
                let bounds = bounds.dilate(-top.reach);
                self.paint(bounds, Corners::default(), false, 1., window);
                continue;
            }
            for line in &lines {
                let middle = line.width / 2.;
                let radius = (self.outer_radius(*line, px(0.)) - middle).max(px(0.));
                let path = outline.stroke(line.reach - top.reach - middle, line.width, radius);
                if let Some(path) = path {
                    window.paint_path(path, line.color);
                }
            }
        }
    }
}

/// The ring of a box below its other children, if this is its first child. A box that cuts its
/// content cuts this too, so [`RoundClip::focus_ring_outside`](crate::RoundClip::focus_ring_outside)
/// has to paint the rest.
#[doc(hidden)]
pub fn focus_ring_layer(
    ring: FocusRing,
    radii: Corners<Pixels>,
    border: Pixels,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let has_border = border > px(0.);
            if radii == Corners::default() {
                return ring.paint(bounds, radii, has_border, 1., window);
            }
            let own = RoundedRect::new(bounds, radii);
            let mut around = outlines();
            // The last outline is that of the box itself. The ring sticks out of it.
            around.pop();
            if has_border {
                around.push(own.inside(Edges::all(border)));
            }
            let area = bounds.dilate(ring.reach());
            paint_inside(&around, area, window, &mut |window| {
                ring.paint_whole(bounds, own.radii, has_border, 1., window);
            });
        },
    )
    .absolute()
    .inset(-border)
}

type PaintRing = Box<dyn FnOnce(&mut Window)>;

/// The place of the focus ring of a [`Button`](crate::Button) among its children, if some of them
/// lie over it. The part outside of the inside of the border still lies over everything.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct RingLayer(Rc<RefCell<Option<PaintRing>>>);

impl RingLayer {
    /// The child that paints the ring.
    pub fn element(&self) -> impl IntoElement + use<> {
        let ring = self.0.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                if let Some(paint) = ring.take() {
                    paint(window);
                }
            },
        )
        .absolute()
    }

    pub(crate) fn show(&self, ring: impl FnOnce(&mut Window) + 'static) {
        self.0.replace(Some(Box::new(ring)));
    }
}

/// The parts of a ring around `outer` that `inner` does not cover.
pub(crate) fn strips_around(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> [Bounds<Pixels>; 4] {
    let part =
        |left, top, right, bottom| Bounds::from_corners(point(left, top), point(right, bottom));
    [
        part(outer.left(), outer.top(), outer.right(), inner.top()),
        part(outer.left(), inner.bottom(), outer.right(), outer.bottom()),
        part(outer.left(), inner.top(), inner.left(), inner.bottom()),
        part(inner.right(), inner.top(), outer.right(), inner.bottom()),
    ]
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    /// The width, the reach and the outer radius of each line.
    fn look(ring: FocusRing, corner: f32) -> Vec<(f32, f32, f32)> {
        let lines = ring.lines().into_iter();
        lines
            .map(|line| {
                let radius = ring.outer_radius(line, px(corner));
                (line.width.as_f32(), line.reach.as_f32(), radius.as_f32())
            })
            .collect()
    }

    #[test]
    fn a_ring_follows_the_corners_of_its_control() {
        let solid = |width, offset| FocusRing::Solid {
            width: px(width),
            color: white(),
            offset: px(offset),
        };
        let cases = [
            (FocusRing::Auto, 0., vec![(2., 2., 4.), (2., 1., 4.)]),
            (FocusRing::Auto, 10., vec![(2., 2., 11.), (2., 1., 11.)]),
            (solid(2., 1.), 0., vec![(2., 3., 0.)]),
            (solid(2., 1.), 8., vec![(2., 3., 11.)]),
            (solid(2., -6.), 3., vec![(2., -4., 0.)]),
            (FocusRing::None, 8., vec![]),
        ];
        for (ring, corner, lines) in cases {
            assert_eq!(look(ring, corner), lines, "{ring:?} at {corner}");
        }
    }

    /// The size of a box, the width and the offset of its ring, and the box that a browser draws.
    #[test]
    fn a_ring_far_inside_ends_as_a_dot_in_the_middle() {
        let cases = [
            ((60., 40.), (2., -5.), [3., 3., 54., 34.]),
            ((60., 40.), (2., -20.), [18., 18., 24., 4.]),
            ((60., 40.), (2., -40.), [28., 18., 4., 4.]),
            ((60., 40.), (6., -40.), [24., 14., 12., 12.]),
            ((60., 40.), (12., -5.), [-7., -7., 74., 54.]),
            ((60., 20.), (2., -10.), [8., 8., 44., 4.]),
            ((60., 20.), (2., -14.), [12., 8., 36., 4.]),
            ((30., 40.), (2., -20.), [13., 18., 4., 4.]),
        ];
        for ((width, height), (line, offset), expected) in cases {
            let control = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
            let ring = FocusRing::Solid {
                width: px(line),
                color: white(),
                offset: px(offset),
            };
            let outer = ring.lines()[0].around(control);
            let outer = [
                outer.left(),
                outer.top(),
                outer.size.width,
                outer.size.height,
            ];
            assert_eq!(outer, expected.map(px), "{line} at {offset}");
        }
    }
}
