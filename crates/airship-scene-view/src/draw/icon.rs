//! The built-in icons, drawn as paths in a square of 24 by 24 units. The
//! drawings are our own, as large and as heavy as the icons of the Web SDK.

use airship_layout::model::IconName;
use gpui::{
    Bounds, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window,
    point, px, size,
};

/// One step of an outline. Coordinates are absolute.
enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    /// Radius, clockwise, end point. Never more than half a circle.
    Arc(f32, bool, f32, f32),
    /// Middle and radius of a whole circle.
    Circle(f32, f32, f32),
    Close,
}

use Step::{Arc, Circle, Close, Curve, Line, Move};

/// What lines are drawn with.
struct Pen {
    width: f32,
    /// Ends and corners are round, else straight and pointed.
    is_round: bool,
    opacity: f32,
}

const THIN: Pen = Pen {
    width: 1.5,
    is_round: true,
    opacity: 1.,
};
const CHEVRON: Pen = Pen {
    width: 2.25,
    ..THIN
};
const CHECK: Pen = Pen {
    width: 1.9,
    is_round: false,
    opacity: 1.,
};
const ARROW: Pen = Pen { width: 2., ..CHECK };
const SPINNER: Pen = Pen { width: 3., ..THIN };
const TRACK: Pen = Pen {
    opacity: 0.25,
    ..SPINNER
};

enum Mark {
    /// Lines of one stroke do not add up where they cross, which shows in a
    /// colour that lets something through.
    Stroke(Pen, &'static [Step]),
    /// A stroke that goes round and round.
    Spin(Pen, &'static [Step]),
    /// Leaves out what lies inside two of its outlines.
    Fill(&'static [Step]),
}

use Mark::{Fill, Spin, Stroke};

impl Mark {
    /// The pen of a stroke, the steps, and how far they are turned after this part
    /// of a round.
    fn after(&self, turn: f32) -> (Option<&Pen>, &'static [Step], f32) {
        match self {
            Stroke(pen, steps) => (Some(pen), steps, 0.),
            Spin(pen, steps) => (Some(pen), steps, turn),
            Fill(steps) => (None, steps, 0.),
        }
    }
}

const UNITS: f32 = 24.;

const SPEAKER: Mark = Fill(&[
    Move(3., 7.5),
    Line(6., 7.5),
    Line(6., 16.5),
    Line(3., 16.5),
    Arc(1.5, true, 1.5, 15.),
    Line(1.5, 9.),
    Arc(1.5, true, 3., 7.5),
    Close,
    Move(7.5, 7.2),
    Line(13.65, 2.35),
    Arc(0.8, true, 15., 2.9),
    Line(15., 21.1),
    Arc(0.8, true, 13.65, 21.65),
    Line(7.5, 16.8),
    Close,
]);

fn marks(icon: IconName) -> &'static [Mark] {
    match icon {
        IconName::Close => &[Stroke(
            THIN,
            &[
                Move(5.25, 5.25),
                Line(18.75, 18.75),
                Move(18.75, 5.25),
                Line(5.25, 18.75),
            ],
        )],
        IconName::Checkmark => &[Stroke(
            CHECK,
            &[Move(0.7, 12.), Line(8., 19.3), Line(23.3, 4.)],
        )],
        IconName::ForwardArrow => &[Stroke(
            ARROW,
            &[
                Move(3.3, 12.),
                Line(19.3, 12.),
                Move(14.3, 7.05),
                Line(19.3, 12.),
                Line(14.3, 16.95),
            ],
        )],
        IconName::BackArrow => &[Stroke(
            ARROW,
            &[
                Move(20.35, 12.),
                Line(5.1, 12.),
                Move(10.05, 7.05),
                Line(5.1, 12.),
                Line(10.05, 16.95),
            ],
        )],
        IconName::ExclamationmarkCircleFill => &[
            Stroke(THIN, &[Circle(12., 12., 11.25)]),
            Fill(&[
                Move(10., 3.5),
                Line(14., 3.5),
                Line(13.5, 15.),
                Line(10.5, 15.),
                Close,
                Circle(12., 18.75, 1.75),
            ]),
        ],
        IconName::ProgressSpinner => &[
            Stroke(TRACK, &[Circle(12., 12., 9.5)]),
            Spin(SPINNER, &[Move(12., 2.5), Arc(9.5, true, 14.94, 21.03)]),
        ],
        IconName::Asterisk => &[Stroke(
            THIN,
            &[
                Move(12., 3.75),
                Line(12., 20.25),
                Move(4.5, 7.67),
                Line(19.5, 16.33),
                Move(19.5, 7.67),
                Line(4.5, 16.33),
            ],
        )],
        IconName::AsteriskCircleFill => &[Fill(&[
            Circle(12., 12., 10.25),
            Move(11.25, 10.7),
            Line(11.25, 7.5),
            Arc(0.75, true, 12.75, 7.5),
            Line(12.75, 10.7),
            Line(15.52, 9.1),
            Arc(0.75, true, 16.27, 10.4),
            Line(13.5, 12.),
            Line(16.27, 13.6),
            Arc(0.75, true, 15.52, 14.9),
            Line(12.75, 13.3),
            Line(12.75, 16.5),
            Arc(0.75, true, 11.25, 16.5),
            Line(11.25, 13.3),
            Line(8.48, 14.9),
            Arc(0.75, true, 7.73, 13.6),
            Line(10.5, 12.),
            Line(7.73, 10.4),
            Arc(0.75, true, 8.48, 9.1),
            Close,
        ])],
        IconName::Star => &[Stroke(
            THIN,
            &[
                Move(11.26, 2.85),
                Arc(0.8, true, 12.74, 2.85),
                Line(15.06, 8.34),
                Line(21., 8.85),
                Arc(0.8, true, 21.46, 10.25),
                Line(16.95, 14.16),
                Line(18.3, 19.97),
                Arc(0.8, true, 17.11, 20.83),
                Line(12., 17.75),
                Line(6.89, 20.83),
                Arc(0.8, true, 5.7, 19.97),
                Line(7.05, 14.16),
                Line(2.54, 10.25),
                Arc(0.8, true, 3., 8.85),
                Line(8.94, 8.34),
                Close,
            ],
        )],
        IconName::StarFill => &[Fill(&[
            Move(10.87, 2.21),
            Arc(1.25, true, 13.13, 2.21),
            Line(15.64, 7.48),
            Line(21.43, 8.25),
            Arc(1.25, true, 22.13, 10.39),
            Line(17.9, 14.42),
            Line(18.96, 20.16),
            Arc(1.25, true, 17.13, 21.49),
            Line(12., 18.7),
            Line(6.87, 21.49),
            Arc(1.25, true, 5.04, 20.16),
            Line(6.1, 14.42),
            Line(1.87, 10.39),
            Arc(1.25, true, 2.57, 8.25),
            Line(8.36, 7.48),
            Close,
        ])],
        IconName::Heart => &[Stroke(
            THIN,
            &[
                Move(12., 21.),
                Curve([4.9, 16., 2.25, 13.3, 2.25, 9.75]),
                Curve([2.25, 6.75, 4.7, 4.5, 7.2, 4.5]),
                Curve([9.55, 4.5, 11.3, 5.95, 12., 7.45]),
                Curve([12.7, 5.95, 14.45, 4.5, 16.8, 4.5]),
                Curve([19.3, 4.5, 21.75, 6.75, 21.75, 9.75]),
                Curve([21.75, 13.3, 19.1, 16., 12., 21.]),
                Close,
            ],
        )],
        IconName::HeartFill => &[Fill(&[
            Move(12., 22.),
            Curve([4.4, 17., 1.55, 13.35, 1.55, 9.6]),
            Curve([1.55, 6.3, 4.3, 3.75, 7.3, 3.75]),
            Curve([8.75, 3.75, 10.95, 4.5, 12., 6.05]),
            Curve([13.05, 4.5, 15.25, 3.75, 16.7, 3.75]),
            Curve([19.7, 3.75, 22.45, 6.3, 22.45, 9.6]),
            Curve([22.45, 13.35, 19.6, 17., 12., 22.]),
            Close,
        ])],
        IconName::Play => &[Fill(&[
            Move(6., 3.78),
            Arc(1.5, true, 8.28, 2.5),
            Line(21.71, 10.72),
            Arc(1.5, true, 21.71, 13.28),
            Line(8.28, 21.5),
            Arc(1.5, true, 6., 20.22),
            Close,
        ])],
        IconName::Pause => &[Fill(&[
            Move(5., 3.),
            Line(9.25, 3.),
            Arc(1.25, true, 10.5, 4.25),
            Line(10.5, 19.75),
            Arc(1.25, true, 9.25, 21.),
            Line(5., 21.),
            Arc(1.25, true, 3.75, 19.75),
            Line(3.75, 4.25),
            Arc(1.25, true, 5., 3.),
            Close,
            Move(14.75, 3.),
            Line(19., 3.),
            Arc(1.25, true, 20.25, 4.25),
            Line(20.25, 19.75),
            Arc(1.25, true, 19., 21.),
            Line(14.75, 21.),
            Arc(1.25, true, 13.5, 19.75),
            Line(13.5, 4.25),
            Arc(1.25, true, 14.75, 3.),
            Close,
        ])],
        IconName::Mute => &[
            SPEAKER,
            Stroke(
                THIN,
                &[
                    Move(18., 9.75),
                    Line(22.5, 14.25),
                    Move(22.5, 9.75),
                    Line(18., 14.25),
                ],
            ),
        ],
        IconName::Unmute => &[SPEAKER],
        IconName::ChevronForward => &[Stroke(
            CHEVRON,
            &[Move(9., 4.5), Line(16.5, 12.), Line(9., 19.5)],
        )],
        IconName::ChevronBackward => &[Stroke(
            CHEVRON,
            &[Move(15., 4.5), Line(7.5, 12.), Line(15., 19.5)],
        )],
        IconName::InfoCircle => &[
            Stroke(
                THIN,
                &[
                    Circle(12., 12., 9.),
                    Move(11.25, 11.1),
                    Line(12., 11.1),
                    Line(12., 16.4),
                    Line(12.9, 16.4),
                ],
            ),
            Fill(&[Circle(11.6, 7.9, 1.1)]),
        ],
        IconName::Exclamationmark => &[
            Stroke(THIN, &[Move(12., 4.5), Line(12., 14.1)]),
            Fill(&[Circle(12., 18.75, 1.5)]),
        ],
        IconName::WarningTriangle => &[
            Stroke(
                THIN,
                &[
                    Move(10.58, 3.84),
                    Arc(1.64, true, 13.42, 3.84),
                    Line(21.43, 17.79),
                    Arc(1.64, true, 20.01, 20.25),
                    Line(3.99, 20.25),
                    Arc(1.64, true, 2.57, 17.79),
                    Close,
                    Move(12., 9.75),
                    Line(12., 13.47),
                ],
            ),
            Fill(&[Circle(12., 16.9, 1.1)]),
        ],
        IconName::QuestionmarkCircle => &[
            Stroke(
                THIN,
                &[
                    Circle(12., 12., 9.),
                    Move(9., 10.6),
                    Arc(3., true, 15., 10.5),
                    Curve([15., 12.2, 12., 12.3, 12., 13.47]),
                ],
            ),
            Fill(&[Circle(12., 16.9, 1.1)]),
        ],
        IconName::Bell => &[Stroke(
            THIN,
            &[
                Move(3.75, 17.97),
                Curve([4.5, 16., 5.25, 13., 5.25, 9.75]),
                Arc(6.75, true, 18.75, 9.75),
                Curve([18.75, 13., 19.5, 16., 20.25, 17.97]),
                Close,
                Move(9., 17.97),
                Arc(3., false, 15., 17.97),
            ],
        )],
        IconName::LocationPin => &[Stroke(
            THIN,
            &[
                Move(12., 21.7),
                Curve([7.8, 18.2, 4.5, 14.2, 4.5, 9.75]),
                Arc(7.5, true, 19.5, 9.75),
                Curve([19.5, 14.2, 16.2, 18.2, 12., 21.7]),
                Close,
                Circle(12., 9.75, 3.),
            ],
        )],
        IconName::Camera => &[Stroke(
            THIN,
            &[
                Move(3., 6.),
                Line(7.6, 6.),
                Line(9., 3.75),
                Line(15., 3.75),
                Line(16.4, 6.),
                Line(21., 6.),
                Line(21., 19.5),
                Line(3., 19.5),
                Close,
                Circle(12., 12.4, 3.35),
            ],
        )],
        IconName::Microphone => &[Stroke(
            THIN,
            &[
                Move(8.25, 6.),
                Arc(3.75, true, 15.75, 6.),
                Line(15.75, 12.),
                Arc(3.75, true, 8.25, 12.),
                Close,
                Move(5.25, 12.),
                Arc(6.75, false, 18.75, 12.),
                Move(12., 19.25),
                Line(12., 22.5),
            ],
        )],
        IconName::Mail => &[Stroke(
            THIN,
            &[
                Move(3., 5.25),
                Line(21., 5.25),
                Line(21., 18.75),
                Line(3., 18.75),
                Close,
                Move(3.4, 5.85),
                Line(12., 13.35),
                Line(20.6, 5.85),
                Move(3.4, 18.3),
                Line(10., 12.1),
                Move(20.6, 18.3),
                Line(14., 12.1),
            ],
        )],
        IconName::Lock => &[
            Stroke(
                THIN,
                &[
                    Move(3.75, 8.25),
                    Line(20.25, 8.25),
                    Line(20.25, 20.25),
                    Line(3.75, 20.25),
                    Close,
                    Move(8.25, 7.75),
                    Line(8.25, 5.25),
                    Arc(3.75, true, 15.75, 5.25),
                    Line(15.75, 7.75),
                ],
            ),
            Fill(&[Circle(12., 14.25, 1.1)]),
        ],
        IconName::Plus => &[Stroke(
            THIN,
            &[
                Move(12., 3.75),
                Line(12., 20.25),
                Move(3.75, 12.),
                Line(20.25, 12.),
            ],
        )],
        IconName::Minus => &[Stroke(THIN, &[Move(3.75, 12.), Line(20.25, 12.)])],
        IconName::Ellipsis => &[Fill(&[
            Circle(5.6, 12., 1.1),
            Circle(12., 12., 1.1),
            Circle(18.4, 12., 1.1),
        ])],
        IconName::ExternalLink => &[Stroke(
            THIN,
            &[
                Move(11.25, 6.75),
                Line(3.75, 6.75),
                Line(3.75, 20.25),
                Line(17.25, 20.25),
                Line(17.25, 12.75),
                Move(14.25, 3.75),
                Line(20.25, 3.75),
                Line(20.25, 9.75),
                Move(20., 4.),
                Line(12.75, 11.25),
            ],
        )],
        IconName::Share => &[Stroke(
            THIN,
            &[
                Move(12., 12.75),
                Line(12., 2.75),
                Move(8.25, 6.),
                Line(12., 2.25),
                Line(15.75, 6.),
                Move(8., 9.75),
                Line(4.5, 9.75),
                Line(4.5, 20.25),
                Line(19.5, 20.25),
                Line(19.5, 9.75),
                Line(16., 9.75),
            ],
        )],
        IconName::Download => &[Stroke(
            THIN,
            &[
                Move(12., 3.),
                Line(12., 13.),
                Move(8.25, 9.75),
                Line(12., 13.5),
                Line(15.75, 9.75),
                Move(3.75, 13.5),
                Line(3.75, 19.5),
                Line(20.25, 19.5),
                Line(20.25, 13.5),
            ],
        )],
        IconName::ShoppingCart => &[Stroke(
            THIN,
            &[
                Move(2.25, 2.25),
                Line(4.55, 2.25),
                Line(7.25, 17.25),
                Line(18., 17.25),
                Move(5.2, 6.),
                Line(21., 6.),
                Line(19.6, 13.5),
                Line(6.6, 13.5),
                Circle(8.62, 19.1, 1.87),
                Circle(17.62, 19.1, 1.87),
            ],
        )],
        IconName::Tag => &[
            Stroke(
                THIN,
                &[
                    Move(3.75, 3.75),
                    Line(12.75, 3.75),
                    Line(22.09, 13.09),
                    Arc(1., true, 22.09, 14.51),
                    Line(14.51, 22.09),
                    Arc(1., true, 13.09, 22.09),
                    Line(3.75, 12.75),
                    Close,
                ],
            ),
            Fill(&[Circle(7.9, 7.9, 1.1)]),
        ],
        IconName::Gift => &[Stroke(
            THIN,
            &[
                Move(3., 7.5),
                Line(21., 7.5),
                Line(21., 12.),
                Line(3., 12.),
                Close,
                Move(4.5, 12.5),
                Line(4.5, 19.5),
                Line(19.5, 19.5),
                Line(19.5, 12.5),
                Move(12., 19.),
                Line(12., 7.5),
                Curve([11.9, 4.4, 11., 2.25, 9.1, 2.25]),
                Curve([7.8, 2.25, 6.75, 3.2, 6.75, 4.5]),
                Curve([6.75, 6.2, 8.4, 7.2, 12., 7.5]),
                Curve([15.6, 7.2, 17.25, 6.2, 17.25, 4.5]),
                Curve([17.25, 3.2, 16.2, 2.25, 14.9, 2.25]),
                Curve([13., 2.25, 12.1, 4.4, 12., 7.5]),
            ],
        )],
        IconName::Clock => &[Stroke(
            THIN,
            &[
                Circle(12., 12., 9.),
                Move(12., 6.75),
                Line(12., 12.),
                Line(17.25, 12.),
            ],
        )],
        IconName::Timer => &[Stroke(
            THIN,
            &[
                Move(9.75, 1.5),
                Line(14.25, 1.5),
                Circle(12., 12.75, 8.25),
                Move(12., 12.75),
                Line(15.75, 9.),
            ],
        )],
        IconName::Calendar => &[Stroke(
            THIN,
            &[
                Move(3.75, 3.75),
                Line(20.25, 3.75),
                Line(20.25, 20.25),
                Line(3.75, 20.25),
                Close,
                Move(4.25, 8.25),
                Line(19.75, 8.25),
                Move(7.5, 2.25),
                Line(7.5, 5.25),
                Move(16.5, 2.25),
                Line(16.5, 5.25),
            ],
        )],
    }
}

/// Whether an icon is mirrored where text runs from right to left. As in the Web SDK, the
/// two arrows are not.
fn follows_reading_direction(icon: IconName) -> bool {
    matches!(icon, IconName::ChevronForward | IconName::ChevronBackward)
}

/// An icon with its colour, and what sets it apart when it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Glyph {
    pub icon: IconName,
    pub color: Hsla,
    pub scale: f32,
    pub is_rtl: bool,
}

impl Glyph {
    pub fn spins(self) -> bool {
        marks(self.icon).iter().any(|mark| matches!(mark, Spin(..)))
    }

    /// The parts of the width and the height of its box that the icon has room in. In the Web
    /// SDK a scale above 1 makes that room higher, but not wider.
    pub fn room(self) -> (f32, f32) {
        (self.scale.min(1.), self.scale)
    }

    /// Where the square of the units goes: in the middle of its room, which starts where `area`
    /// does.
    fn square(self, area: Bounds<Pixels>) -> Bounds<Pixels> {
        let (across, down) = self.room();
        let room = size(area.size.width * across, area.size.height * down);
        let side = room.width.min(room.height);
        let before = point((room.width - side) / 2., (room.height - side) / 2.);
        Bounds::new(area.origin + before, size(side, side))
    }

    /// Draws the icon as large as fits, see [`Glyph::square`]. What spins has done `turn` of a
    /// round.
    pub fn paint(self, area: Bounds<Pixels>, turn: f32, window: &mut Window) {
        let Bounds { origin, size } = self.square(area);
        if size.width <= px(0.) {
            return;
        }
        let unit = size.width / UNITS;
        let is_mirrored = self.is_rtl && follows_reading_direction(self.icon);
        let arc = |path: &mut PathBuilder, radius: f32, is_clockwise: bool, end| {
            let radii = point(unit * radius, unit * radius);
            path.arc_to(radii, px(0.), false, is_clockwise != is_mirrored, end);
        };
        for mark in marks(self.icon) {
            let (pen, steps, turn) = mark.after(turn);
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            let place = |x: f32, y: f32| -> Point<Pixels> {
                let x = if is_mirrored { UNITS - x } else { x };
                let (x, y) = (x - UNITS / 2., y - UNITS / 2.);
                let (x, y) = (x * cos - y * sin, x * sin + y * cos);
                origin + point(unit * (x + UNITS / 2.), unit * (y + UNITS / 2.))
            };
            let mut path = PathBuilder::fill();
            if let Some(pen) = pen {
                let (line_cap, line_join) = if pen.is_round {
                    (LineCap::Round, LineJoin::Round)
                } else {
                    (LineCap::Butt, LineJoin::Miter)
                };
                path = path.with_style(PathStyle::Stroke(StrokeOptions {
                    line_width: f32::from(unit * pen.width),
                    line_cap,
                    line_join,
                    ..Default::default()
                }));
            }
            for step in steps {
                match *step {
                    Move(x, y) => path.move_to(place(x, y)),
                    Line(x, y) => path.line_to(place(x, y)),
                    Curve([ax, ay, bx, by, x, y]) => {
                        path.cubic_bezier_to(place(x, y), place(ax, ay), place(bx, by));
                    }
                    Arc(radius, is_clockwise, x, y) => {
                        arc(&mut path, radius, is_clockwise, place(x, y));
                    }
                    Circle(x, y, radius) => {
                        path.move_to(place(x - radius, y));
                        arc(&mut path, radius, true, place(x + radius, y));
                        arc(&mut path, radius, true, place(x - radius, y));
                        path.close();
                    }
                    Close => path.close(),
                }
            }
            if let Ok(path) = path.build() {
                let opacity = pen.map_or(1., |pen| pen.opacity);
                window.paint_path(path, self.color.opacity(opacity));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::{
        tiny_skia::{Pixmap, Transform},
        usvg::{Options, Tree},
    };

    const PIXELS_PER_UNIT: f32 = 8.;
    /// Units left free on each side.
    const FREE: f32 = 1.;
    const SIDE: u32 = 208;

    /// An icon as `resvg` draws it. GPUI lets nobody look at a path.
    fn picture(icon: IconName, turn: f32) -> Pixmap {
        let marks = marks(icon).iter();
        let paths: String = marks.map(|mark| path(mark, turn)).collect();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIDE}" height="{SIDE}"
                viewBox="-1 -1 26 26">{paths}</svg>"#
        );
        let tree = Tree::from_str(&svg, &Options::default()).unwrap();
        let mut picture = Pixmap::new(SIDE, SIDE).unwrap();
        resvg::render(&tree, Transform::identity(), &mut picture.as_mut());
        picture
    }

    fn path(mark: &Mark, turn: f32) -> String {
        let (pen, steps, turn) = mark.after(turn);
        let look = match pen {
            Some(pen) => {
                let (cap, join) = if pen.is_round {
                    ("round", "round")
                } else {
                    ("butt", "miter")
                };
                let Pen { width, opacity, .. } = pen;
                format!(
                    r#"fill="none" stroke="black" stroke-width="{width}" opacity="{opacity}"
                        stroke-linecap="{cap}" stroke-linejoin="{join}""#
                )
            }
            None => r#"fill-rule="evenodd""#.to_owned(),
        };
        let steps = steps.iter().map(|step| match *step {
            Move(x, y) => format!("M{x} {y}"),
            Line(x, y) => format!("L{x} {y}"),
            Curve([ax, ay, bx, by, x, y]) => format!("C{ax} {ay} {bx} {by} {x} {y}"),
            Arc(radius, is_clockwise, x, y) => {
                format!("A{radius} {radius} 0 0 {} {x} {y}", u8::from(is_clockwise))
            }
            Circle(x, y, radius) => {
                let (left, right) = (x - radius, x + radius);
                let half = format!("A{radius} {radius} 0 0 1");
                format!("M{left} {y}{half} {right} {y}{half} {left} {y}Z")
            }
            Close => "Z".to_owned(),
        });
        let (steps, degrees) = (steps.collect::<String>(), turn * 360.);
        format!(r#"<path {look} transform="rotate({degrees} 12 12)" d="{steps}"/>"#)
    }

    /// Edges of the ink (left, top, right, bottom) and its area, both in units,
    /// in pictures of the Web SDK.
    const ON_THE_WEB: &[(IconName, [f32; 4], f32)] = &[
        (IconName::Close, [4.5, 4.5, 19.5, 19.5], 57.7),
        (IconName::Checkmark, [0.1, 3.5, 23.9, 20.6], 60.8),
        (IconName::ForwardArrow, [3.3, 6.5, 20.5, 17.6], 55.8),
        (IconName::BackArrow, [3.8, 6.5, 20.4, 17.6], 54.4),
        (
            IconName::ExclamationmarkCircleFill,
            [0.0, 0.0, 24.0, 24.0],
            155.5,
        ),
        (IconName::ProgressSpinner, [1.0, 1.0, 23.0, 23.0], 111.1),
        (IconName::Asterisk, [3.8, 3.0, 20.2, 21.0], 77.1),
        (IconName::AsteriskCircleFill, [1.8, 1.8, 22.2, 22.2], 285.1),
        (IconName::Star, [1.5, 1.5, 22.5, 21.7], 104.1),
        (IconName::StarFill, [1.5, 1.5, 22.5, 21.7], 225.0),
        (IconName::Heart, [1.5, 3.8, 22.5, 21.7], 87.9),
        (IconName::HeartFill, [1.5, 3.8, 22.5, 21.7], 272.6),
        (IconName::Play, [6.0, 2.3, 22.5, 21.7], 190.4),
        (IconName::Pause, [3.7, 3.0, 20.2, 21.0], 238.8),
        (IconName::Mute, [1.5, 2.3, 23.2, 21.7], 172.6),
        (IconName::Unmute, [1.5, 2.3, 15.0, 21.7], 152.6),
        (IconName::ChevronForward, [7.9, 3.4, 17.6, 20.6], 51.5),
        (IconName::ChevronBackward, [6.4, 3.4, 16.1, 20.6], 51.5),
        (IconName::InfoCircle, [2.3, 2.3, 21.7, 21.7], 100.7),
        (IconName::Exclamationmark, [10.5, 3.8, 13.5, 20.2], 23.3),
        (IconName::WarningTriangle, [1.5, 2.3, 22.5, 21.0], 99.4),
        (IconName::QuestionmarkCircle, [2.3, 2.3, 21.7, 21.7], 113.1),
        (IconName::Bell, [3.0, 2.3, 21.0, 21.7], 92.7),
        (IconName::LocationPin, [3.8, 1.5, 20.2, 22.5], 106.6),
        (IconName::Camera, [2.2, 3.0, 21.7, 20.2], 125.6),
        (IconName::Microphone, [4.5, 1.5, 19.5, 23.2], 92.0),
        (IconName::Mail, [2.2, 4.5, 21.7, 19.5], 148.8),
        (IconName::Lock, [3.0, 0.8, 21.0, 21.0], 111.6),
        (IconName::Plus, [3.0, 3.0, 21.0, 21.0], 50.7),
        (IconName::Minus, [3.0, 11.2, 21.0, 12.7], 26.5),
        (IconName::Ellipsis, [4.5, 10.9, 19.5, 13.1], 11.6),
        (IconName::ExternalLink, [3.0, 3.0, 21.0, 21.0], 97.2),
        (IconName::Share, [3.7, 1.5, 20.2, 21.0], 94.2),
        (IconName::Download, [3.0, 2.3, 21.0, 20.2], 76.5),
        (IconName::ShoppingCart, [1.5, 1.5, 21.7, 21.7], 121.7),
        (IconName::Tag, [3.0, 3.0, 23.2, 23.2], 92.8),
        (IconName::Gift, [2.2, 1.5, 21.7, 20.2], 155.9),
        (IconName::Clock, [2.3, 2.3, 21.7, 21.7], 103.5),
        (IconName::Timer, [3.0, 0.7, 21.0, 21.7], 96.7),
        (IconName::Calendar, [3.0, 1.5, 21.0, 21.0], 127.4),
    ];

    #[test]
    fn an_icon_is_as_large_and_as_heavy_as_on_the_web() {
        let mut wrong = Vec::new();
        for (icon, edges, area) in ON_THE_WEB {
            let mut ink = 0.;
            let mut seen = [UNITS, UNITS, 0., 0.];
            for (index, pixel) in picture(*icon, 0.).pixels().iter().enumerate() {
                let strength = f32::from(pixel.alpha()) / 255.;
                ink += strength / (PIXELS_PER_UNIT * PIXELS_PER_UNIT);
                if strength > 0.1 {
                    let [x, y] = [index % SIDE as usize, index / SIDE as usize]
                        .map(|at| (at as f32 + 0.5) / PIXELS_PER_UNIT - FREE);
                    seen = [
                        seen[0].min(x),
                        seen[1].min(y),
                        seen[2].max(x),
                        seen[3].max(y),
                    ];
                }
            }
            let is_in_place = seen.iter().zip(edges).all(|(a, b)| (a - b).abs() < 0.4);
            if !is_in_place || (ink / area - 1.).abs() > 0.08 {
                wrong.push(format!("{icon:?}: {seen:?}, {ink}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn only_a_chevron_turns_where_text_runs_from_right_to_left() {
        let turning: Vec<_> = IconName::ALL
            .iter()
            .filter(|icon| follows_reading_direction(**icon))
            .collect();
        assert_eq!(
            turning,
            [&IconName::ChevronForward, &IconName::ChevronBackward]
        );
    }

    fn square(scale: f32, width: f32, height: f32) -> [f32; 4] {
        let icon = Glyph {
            icon: IconName::Close,
            color: gpui::black(),
            scale,
            is_rtl: false,
        };
        let area = Bounds::new(point(px(18.), px(7.)), size(px(width), px(height)));
        let Bounds { origin, size } = icon.square(area);
        [origin.x, origin.y, size.width, size.height].map(f32::from)
    }

    #[test]
    fn an_icon_keeps_its_exact_size_in_the_middle_of_its_box() {
        assert_eq!(square(0.4, 48., 48.), [18., 7., 19.2, 19.2]);
        assert_eq!(square(0.4, 60., 40.), [22., 7., 16., 16.]);
        assert_eq!(square(0.4, 40., 60.), [18., 11., 16., 16.]);
    }

    #[test]
    fn a_large_scale_makes_an_icon_higher_than_its_box_but_not_wider() {
        assert_eq!(square(2., 40., 40.), [18., 27., 40., 40.]);
        assert_eq!(square(1.5, 30., 60.), [18., 37., 30., 30.]);
        assert_eq!(square(1.5, 60., 30.), [25.5, 7., 45., 45.]);
        assert_eq!(square(3., 60., 30.), [18., 22., 60., 60.]);
    }

    /// How strong the ink of the spinner is on its ring, clockwise from the top.
    fn on_the_ring(picture: &Pixmap, degrees: f32) -> f32 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let pixel =
            |from_middle: f32| ((UNITS / 2. + 9.5 * from_middle + FREE) * PIXELS_PER_UNIT) as u32;
        let pixel = picture.pixel(pixel(sin), pixel(-cos)).unwrap();
        f32::from(pixel.alpha()) / 255.
    }

    #[test]
    fn a_spinner_is_a_pale_ring_with_almost_half_of_it_in_the_full_colour() {
        let spinner = picture(IconName::ProgressSpinner, 0.);
        for degrees in [0., 80., 160.] {
            assert_eq!(on_the_ring(&spinner, degrees), 1., "at {degrees}");
        }
        for degrees in [180., 260., 340.] {
            let pale = on_the_ring(&spinner, degrees);
            assert!((pale - 0.25).abs() < 0.01, "{pale} at {degrees}");
        }
    }

    #[test]
    fn a_spinner_turns_clockwise_and_other_icons_stand_still() {
        for icon in IconName::ALL {
            let stands_still = picture(*icon, 0.) == picture(*icon, 0.25);
            assert_eq!(stands_still, *icon != IconName::ProgressSpinner, "{icon:?}");
        }
        let is_strong = |turn| {
            let spinner = picture(IconName::ProgressSpinner, turn);
            [45., 135., 225., 315.].map(|degrees| on_the_ring(&spinner, degrees) == 1.)
        };
        assert_eq!(is_strong(0.), [true, true, false, false]);
        assert_eq!(is_strong(0.25), [false, true, true, false]);
    }
}
