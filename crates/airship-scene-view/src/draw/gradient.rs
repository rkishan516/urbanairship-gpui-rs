//! Gradients, as CSS draws them.

use airship_layout::model::GradientStyle;
use gpui::Size;

use super::blend::{CLEAR, Paint};

/// How many colours a gradient has from its start to its end, on a box of any size.
const STEPS: usize = 4096;

/// The colours of a gradient, and where they stand between its start at 0 and its
/// end at 1.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ramp {
    style: GradientStyle,
    /// In degrees, clockwise from "towards the top".
    angle: f64,
    stops: Vec<(Paint, f32)>,
}

impl Ramp {
    pub fn new(
        style: GradientStyle,
        angle: f64,
        stops: impl IntoIterator<Item = (Paint, f32)>,
    ) -> Self {
        // A stop that goes back stands where the furthest one before it does.
        let mut furthest = f32::NEG_INFINITY;
        let in_order = |(color, at): (Paint, f32)| {
            furthest = furthest.max(at);
            (color, furthest)
        };
        Self {
            style,
            angle,
            stops: stops.into_iter().map(in_order).collect(),
        }
    }

    /// The colour of each place in a box of `size`, from its top left, as `seen`
    /// writes it.
    pub fn across<T: Copy>(
        &self,
        size: Size<f32>,
        seen: impl Fn(Paint) -> T,
    ) -> impl Fn(f32, f32) -> T {
        let middle = |step: usize| (step as f32 + 0.5) / STEPS as f32;
        let colors: Vec<T> = (0..STEPS).map(|step| seen(self.at(middle(step)))).collect();

        let (half_width, half_height) = (size.width / 2., size.height / 2.);
        let to_corner = half_width.hypot(half_height);
        let (right, up) = self.angle.to_radians().sin_cos();
        let (right, up) = (right as f32, up as f32);
        let length = (size.width * right).abs() + (size.height * up).abs();
        let style = self.style;
        move |x, y| {
            let (x, y) = (x - half_width, y - half_height);
            let part = match style {
                GradientStyle::Linear => (x * right - y * up) / length + 0.5,
                GradientStyle::Radial => (x * x + y * y).sqrt() / to_corner,
            };
            colors[((part * STEPS as f32) as usize).min(STEPS - 1)]
        }
    }

    fn at(&self, part: f32) -> Paint {
        let next = self.stops.iter().position(|(_, at)| *at > part);
        let next = next.unwrap_or(self.stops.len());
        match (
            next.checked_sub(1).map(|it| self.stops[it]),
            self.stops.get(next),
        ) {
            (Some((first, start)), Some((last, end))) => {
                between(first, *last, (part - start) / (end - start))
            }
            (Some((color, _)), None) | (None, Some(&(color, _))) => color,
            (None, None) => CLEAR,
        }
    }
}

/// A clear colour has no say in how the colours between look.
fn between(first: Paint, last: Paint, part: f32) -> Paint {
    let (before, after) = (first[3] * (1. - part), last[3] * part);
    let alpha = before + after;
    if alpha <= 0. {
        return CLEAR;
    }
    let channel = |index: usize| (first[index] * before + last[index] * after) / alpha;
    [channel(0), channel(1), channel(2), alpha]
}

#[cfg(test)]
mod tests {
    use airship_layout::model::{BlendMode, Rgba};
    use gpui::size;

    use super::super::blend;
    use super::*;

    const BLUE: Rgba = Rgba::opaque(0x33, 0x99, 0xCC);
    const RED: Rgba = Rgba::opaque(0xF0, 0x50, 0x28);
    const CLEAR_BLACK: Rgba = Rgba::TRANSPARENT;
    const HALF_BLUE: Rgba = Rgba { alpha: 0.5, ..BLUE };

    const WIDE: Size<f32> = size(110., 56.);
    const TALL: Size<f32> = size(50., 100.);

    /// Pixels of a box, and what Edge paints there on white.
    type Seen = [(u32, u32, u32); 5];

    fn check(style: GradientStyle, angle: f64, stops: &[(Rgba, f32)], area: Size<f32>, seen: Seen) {
        let stops = stops
            .iter()
            .map(|(color, at)| (blend::paint(*color, 1.), *at));
        let ramp = Ramp::new(style, angle, stops);
        let shown = ramp.across(area, |color| color);
        for (x, y, expected) in seen {
            let color = shown(x as f32 + 0.5, y as f32 + 0.5);
            let color = blend::over(BlendMode::Normal)(blend::paint(Rgba::WHITE, 1.), color);
            let Rgba {
                red, green, blue, ..
            } = blend::color(color);
            let [_, r, g, b] = expected.to_be_bytes();
            let gap = red.abs_diff(r).max(green.abs_diff(g)).max(blue.abs_diff(b));
            assert!(
                gap <= 1,
                "#{red:02X}{green:02X}{blue:02X} at {x}, {y} and not #{expected:06X}"
            );
        }
    }

    fn check_linear(angle: f64, stops: &[(Rgba, f32)], area: Size<f32>, seen: Seen) {
        check(GradientStyle::Linear, angle, stops, area, seen);
    }

    fn check_radial(stops: &[(Rgba, f32)], area: Size<f32>, seen: Seen) {
        check(GradientStyle::Radial, 180., stops, area, seen);
    }

    #[test]
    fn a_slanted_gradient_reaches_the_corners_with_its_ends() {
        let stops = [(BLUE, 0.), (RED, 1.)];
        check_linear(
            45.,
            &stops,
            WIDE,
            [
                (11, 5, 0x7A7E8F),
                (55, 28, 0x91747A),
                (99, 5, 0xDE5738),
                (22, 44, 0x598AAA),
                (104, 53, 0xAD6A62),
            ],
        );
        check_linear(
            200.,
            &stops,
            WIDE,
            [
                (11, 5, 0x857A86),
                (55, 28, 0x927479),
                (99, 5, 0x4692BC),
                (22, 44, 0xC95F49),
                (104, 53, 0xA06F6D),
            ],
        );
        check_linear(
            300.,
            &stops,
            TALL,
            [
                (5, 10, 0xDC5839),
                (25, 50, 0x90757B),
                (45, 10, 0x957376),
                (10, 80, 0x8C767E),
                (47, 95, 0x3C96C5),
            ],
        );
        check_linear(
            -10.,
            &stops,
            TALL,
            [
                (5, 10, 0xDC5839),
                (25, 50, 0x90757B),
                (45, 10, 0xD05C44),
                (10, 80, 0x6087A4),
                (47, 95, 0x3C96C5),
            ],
        );
    }

    #[test]
    fn a_gradient_goes_through_all_its_colours() {
        let stops = [(BLUE, 0.), (Rgba::WHITE, 0.3), (RED, 1.)];
        check_linear(
            45.,
            &stops,
            WIDE,
            [
                (11, 5, 0xFEEDE9),
                (55, 28, 0xFBCDC1),
                (99, 5, 0xF26846),
                (22, 44, 0xBEDEEF),
                (104, 53, 0xF8A995),
            ],
        );
    }

    #[test]
    fn two_stops_at_one_place_make_an_edge() {
        let stops = [(BLUE, 0.), (BLUE, 0.5), (RED, 0.5), (RED, 1.)];
        check_linear(
            45.,
            &stops,
            WIDE,
            [
                (11, 5, 0x3399CC),
                (30, 2, 0xF05028),
                (40, 5, 0xF05028),
                (70, 50, 0x3399CC),
                (80, 53, 0xF05028),
            ],
        );
    }

    #[test]
    fn the_first_and_the_last_colour_fill_the_rest() {
        let stops = [(BLUE, 0.25), (RED, 0.75)];
        check_linear(
            45.,
            &stops,
            WIDE,
            [
                (11, 5, 0x6287A4),
                (55, 28, 0x91747A),
                (99, 5, 0xF05028),
                (22, 44, 0x3399CC),
                (104, 53, 0xC8604B),
            ],
        );
    }

    #[test]
    fn a_stop_that_goes_back_stands_at_the_one_before() {
        let stops = [(BLUE, 0.), (Rgba::WHITE, 0.6), (RED, 0.3), (BLUE, 1.)];
        check_linear(
            90.,
            &stops,
            WIDE,
            [
                (11, 5, 0x57ABD5),
                (55, 28, 0xDEEFF7),
                (70, 28, 0xDC5738),
                (80, 28, 0xB1685E),
                (104, 53, 0x4B90B7),
            ],
        );
    }

    #[test]
    fn a_colour_fades_out_without_turning_dark() {
        check_linear(
            90.,
            &[(CLEAR_BLACK, 0.), (RED, 1.)],
            WIDE,
            [
                (11, 5, 0xFEEDE9),
                (55, 28, 0xF7A692),
                (99, 5, 0xF2613D),
                (22, 44, 0xFCDBD3),
                (104, 53, 0xF15933),
            ],
        );
        check_linear(
            90.,
            &[(HALF_BLUE, 0.), (RED, 1.)],
            WIDE,
            [
                (11, 5, 0xA2C0D2),
                (55, 28, 0xC58D86),
                (99, 5, 0xE85C3A),
                (22, 44, 0xAAB2BE),
                (104, 53, 0xEB5631),
            ],
        );
    }

    #[test]
    fn a_radial_gradient_is_a_circle_that_ends_in_the_corners() {
        let stops = [(BLUE, 0.), (RED, 1.)];
        check_radial(
            &stops,
            WIDE,
            [
                (11, 5, 0xC95F4A),
                (55, 28, 0x3598CA),
                (99, 5, 0xCC5E48),
                (22, 44, 0xA26D6B),
                (104, 53, 0xDE5738),
            ],
        );
        check_radial(
            &stops,
            TALL,
            [
                (5, 10, 0xC85F4B),
                (25, 50, 0x3598CA),
                (45, 10, 0xC95F49),
                (10, 80, 0xA56D69),
                (47, 95, 0xDF5737),
            ],
        );
    }

    #[test]
    fn a_gradient_without_colours_is_clear() {
        let ramp = Ramp::new(GradientStyle::Linear, 0., []);
        assert_eq!(ramp.across(WIDE, |color| color)(10., 10.), CLEAR);
    }
}
