//! How many points the paths have that `usvg` makes. It turns every arc into
//! more curves the larger the arc is, up to billions for a line of text.

use svgtypes::{Length, LengthUnit, NumberListParser, PathParser, PathSegment, PointsParser};

/// The factor of the largest absolute unit, the inch.
const PIXELS_PER_INCH: f64 = 96.;
/// The most curves of an ordinary arc.
const FEW_CURVES: f64 = 16.;

/// What a single element draws.
#[derive(Clone, Copy, Default)]
pub(super) struct Shape {
    /// All points of a path that is written out, and at least those of others.
    points: f64,
    /// Those of them that take more memory than their text.
    unwritten: f64,
    /// What the radii are at most, if they do not depend on anything.
    radius: f64,
    /// By how much they multiply what they depend on.
    relative_radius: f64,
}

/// What lengths that depend on others can come to in this file.
#[derive(Clone, Copy)]
pub(super) struct Lengths {
    largest: f64,
    /// All factors together, as each can apply to the one before.
    growth: f64,
}

impl Shape {
    pub(super) fn of(element: &str) -> Self {
        // No other shape without a list of points has more: a rectangle with
        // round corners has eight, one to begin and one to end.
        let points = match element {
            "circle" | "ellipse" | "line" | "rect" => 10.,
            _ => 0.,
        };
        Self {
            points,
            ..Self::default()
        }
    }

    pub(super) fn read(&mut self, element: &str, name: &str, value: &str) {
        match (element, name) {
            ("path", "d") => self.read_path(value),
            ("polygon" | "polyline", "points") => {
                self.points = PointsParser::from(value).count() as f64 + 1.;
            }
            ("circle" | "ellipse" | "rect", "r" | "rx" | "ry") => {
                let Ok(length) = value.parse::<Length>() else {
                    return;
                };
                match relative(length) {
                    Some(factor) => self.relative_radius = self.relative_radius.max(factor),
                    None => self.radius = self.radius.max(absolute(length)),
                }
            }
            _ => {}
        }
    }

    fn read_path(&mut self, path: &str) {
        // No point is farther from the origin.
        let mut reach = 0.;
        for segment in PathParser::from(path).map_while(Result::ok) {
            let (x, y) = match segment {
                PathSegment::MoveTo { x, y, .. }
                | PathSegment::LineTo { x, y, .. }
                | PathSegment::CurveTo { x, y, .. }
                | PathSegment::SmoothCurveTo { x, y, .. }
                | PathSegment::Quadratic { x, y, .. }
                | PathSegment::SmoothQuadratic { x, y, .. }
                | PathSegment::EllipticalArc { x, y, .. } => (x, y),
                PathSegment::HorizontalLineTo { x, .. } => (x, 0.),
                PathSegment::VerticalLineTo { y, .. } => (0., y),
                PathSegment::ClosePath { .. } => {
                    // What follows can begin with a point that is not written.
                    self.points += 1.;
                    (0., 0.)
                }
            };
            reach += x.abs() + y.abs();
            self.points += 1.;
            if let PathSegment::EllipticalArc { rx, ry, .. } = segment {
                let (rx, ry) = (rx.abs(), ry.abs());
                // Radii that are too short for the distance are made longer, and
                // with one that is almost zero the arc is a line.
                let stretch = 1. + 4. * reach / rx.min(ry).max(1e-5);
                self.add_curves(curves(rx.max(ry) * stretch));
            }
        }
    }

    fn add_curves(&mut self, curves: f64) {
        self.points += curves;
        self.unwritten += (curves - FEW_CURVES).max(0.);
    }

    /// The number of points, and what they take besides the text of the file.
    pub(super) fn points_and_bytes(&self, lengths: &Lengths) -> (u64, u64) {
        let relative = match self.relative_radius {
            0. => 0.,
            factor => factor * lengths.largest * lengths.growth,
        };
        let radius = self.radius.max(relative).min(f64::from(f32::MAX));
        let mut whole = *self;
        if radius > 0. {
            whole.add_curves(curves(radius));
        }
        (whole.points as u64, (whole.unwritten * 8.) as u64)
    }
}

impl Default for Lengths {
    fn default() -> Self {
        Self {
            // What `usvg` takes for the size of a picture that does not say.
            largest: 100.,
            growth: 1.,
        }
    }
}

impl Lengths {
    /// Relative lengths depend on the size of the text or of the picture.
    pub(super) fn read(&mut self, name: &str, value: &str) {
        match name {
            "viewBox" => {
                let sides = NumberListParser::from(value).map_while(Result::ok);
                self.largest = sides.map(f64::abs).fold(self.largest, f64::max);
            }
            "font-size" | "height" | "width" => match value.parse() {
                Ok(length) => match relative(length) {
                    Some(factor) => self.growth *= factor.max(1.),
                    None => self.largest = self.largest.max(absolute(length)),
                },
                Err(_) if matches!(value.trim(), "large" | "x-large" | "xx-large" | "larger") => {
                    self.growth *= 2.;
                }
                Err(_) => {}
            },
            _ => {}
        }
    }
}

/// How many curves `usvg` turns a full ellipse into.
fn curves(radius: f64) -> f64 {
    const TOLERANCE: f64 = 0.1;
    // It rounds up for each quarter.
    (1.1163 * radius / TOLERANCE).powf(1. / 6.).max(4.) + 4.
}

fn relative(length: Length) -> Option<f64> {
    match length.unit {
        LengthUnit::Em | LengthUnit::Ex => Some(length.number.abs()),
        LengthUnit::Percent => Some(length.number.abs() / 100.),
        _ => None,
    }
}

fn absolute(length: Length) -> f64 {
    let is_in_pixels = matches!(length.unit, LengthUnit::None | LengthUnit::Px);
    let factor = if is_in_pixels { 1. } else { PIXELS_PER_INCH };
    length.number.abs() * factor
}
