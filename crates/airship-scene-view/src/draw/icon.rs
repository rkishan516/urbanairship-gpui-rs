//! The built-in icons, drawn as paths in a square of 24 by 24 units.

use airship_layout::model::IconName;
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Point, Window, point, px};

/// One step of an outline. Coordinates are absolute.
enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    /// Radius, clockwise, end point. Never more than half a circle.
    Arc(f32, bool, f32, f32),
    Close,
}

use Step::{Arc, Close, Curve, Line, Move};

/// A filled path leaves out what lies inside two of its outlines.
enum Mark {
    Stroke(&'static [Step]),
    Fill(&'static [Step]),
}

use Mark::{Fill, Stroke};

const UNITS: f32 = 24.;
const STROKE: f32 = 2.;

const RING: Mark = Stroke(&[
    Move(12., 3.),
    Arc(9., true, 12., 21.),
    Arc(9., true, 12., 3.),
]);
const BODY_ARROW: Mark = Stroke(&[Move(4., 12.), Line(20., 12.)]);
const HEART: &[Step] = &[
    Move(12., 20.5),
    Curve([5., 15., 2.5, 12., 2.5, 8.5]),
    Curve([2.5, 5.5, 4.8, 3.5, 7.4, 3.5]),
    Curve([9.3, 3.5, 11., 4.5, 12., 6.2]),
    Curve([13., 4.5, 14.7, 3.5, 16.6, 3.5]),
    Curve([19.2, 3.5, 21.5, 5.5, 21.5, 8.5]),
    Curve([21.5, 12., 19., 15., 12., 20.5]),
    Close,
];
const STAR: &[Step] = &[
    Move(12., 2.5),
    Line(14.9, 8.9),
    Line(21.8, 9.6),
    Line(16.6, 14.3),
    Line(18.1, 21.1),
    Line(12., 17.6),
    Line(5.9, 21.1),
    Line(7.4, 14.3),
    Line(2.2, 9.6),
    Line(9.1, 8.9),
    Close,
];
const SPEAKER: Mark = Fill(&[
    Move(3., 9.),
    Line(7., 9.),
    Line(12., 4.5),
    Line(12., 19.5),
    Line(7., 15.),
    Line(3., 15.),
    Close,
]);
const ASTERISK: &[Mark] = &[
    Stroke(&[Move(12., 4.), Line(12., 20.)]),
    Stroke(&[Move(5., 8.), Line(19., 16.)]),
    Stroke(&[Move(19., 8.), Line(5., 16.)]),
];
const EXCLAMATION: &[Mark] = &[
    Stroke(&[Move(12., 4.), Line(12., 14.5)]),
    Fill(&[
        Move(12., 17.5),
        Arc(1.4, true, 12., 20.3),
        Arc(1.4, true, 12., 17.5),
        Close,
    ]),
];

fn marks(icon: IconName) -> &'static [Mark] {
    match icon {
        IconName::Close => &[
            Stroke(&[Move(5., 5.), Line(19., 19.)]),
            Stroke(&[Move(19., 5.), Line(5., 19.)]),
        ],
        IconName::Checkmark => &[Stroke(&[Move(4., 12.5), Line(9.5, 18.), Line(20., 6.5)])],
        IconName::ForwardArrow => &[
            BODY_ARROW,
            Stroke(&[Move(13., 5.), Line(20., 12.), Line(13., 19.)]),
        ],
        IconName::BackArrow => &[
            BODY_ARROW,
            Stroke(&[Move(11., 5.), Line(4., 12.), Line(11., 19.)]),
        ],
        IconName::ExclamationmarkCircleFill => &[Fill(&[
            Move(12., 2.),
            Arc(10., true, 12., 22.),
            Arc(10., true, 12., 2.),
            Close,
            Move(11., 6.),
            Line(13., 6.),
            Line(13., 13.5),
            Line(11., 13.5),
            Close,
            Move(12., 15.5),
            Arc(1.3, true, 12., 18.1),
            Arc(1.3, true, 12., 15.5),
            Close,
        ])],
        IconName::ProgressSpinner => &[Stroke(&[
            Move(12., 3.),
            Arc(9., true, 21., 12.),
            Arc(9., true, 12., 21.),
            Arc(9., true, 3., 12.),
        ])],
        IconName::Asterisk => ASTERISK,
        IconName::AsteriskCircleFill => &[Fill(&[
            Move(12., 2.),
            Arc(10., true, 12., 22.),
            Arc(10., true, 12., 2.),
            Close,
            Move(11.1, 6.),
            Line(12.9, 6.),
            Line(12.9, 10.4),
            Line(16.8, 8.2),
            Line(17.7, 9.8),
            Line(13.8, 12.),
            Line(17.7, 14.2),
            Line(16.8, 15.8),
            Line(12.9, 13.6),
            Line(12.9, 18.),
            Line(11.1, 18.),
            Line(11.1, 13.6),
            Line(7.2, 15.8),
            Line(6.3, 14.2),
            Line(10.2, 12.),
            Line(6.3, 9.8),
            Line(7.2, 8.2),
            Line(11.1, 10.4),
            Close,
        ])],
        IconName::Star => &[Stroke(STAR)],
        IconName::StarFill => &[Fill(STAR)],
        IconName::Heart => &[Stroke(HEART)],
        IconName::HeartFill => &[Fill(HEART)],
        IconName::Play => &[Fill(&[
            Move(6., 3.5),
            Line(20.5, 12.),
            Line(6., 20.5),
            Close,
        ])],
        IconName::Pause => &[
            Fill(&[
                Move(5.5, 4.),
                Line(10., 4.),
                Line(10., 20.),
                Line(5.5, 20.),
                Close,
            ]),
            Fill(&[
                Move(14., 4.),
                Line(18.5, 4.),
                Line(18.5, 20.),
                Line(14., 20.),
                Close,
            ]),
        ],
        IconName::Mute => &[
            SPEAKER,
            Stroke(&[Move(15.5, 9.), Line(21.5, 15.)]),
            Stroke(&[Move(21.5, 9.), Line(15.5, 15.)]),
        ],
        IconName::Unmute => &[
            SPEAKER,
            Stroke(&[Move(15., 9.), Arc(4.2, true, 15., 15.)]),
            Stroke(&[Move(17., 5.5), Arc(8.2, true, 17., 18.5)]),
        ],
        IconName::ChevronForward => &[Stroke(&[Move(8.5, 4.), Line(16.5, 12.), Line(8.5, 20.)])],
        IconName::ChevronBackward => &[Stroke(&[Move(15.5, 4.), Line(7.5, 12.), Line(15.5, 20.)])],
        IconName::InfoCircle => &[
            RING,
            Stroke(&[Move(12., 11.), Line(12., 17.)]),
            Fill(&[
                Move(12., 6.4),
                Arc(1.2, true, 12., 8.8),
                Arc(1.2, true, 12., 6.4),
                Close,
            ]),
        ],
        IconName::Exclamationmark => EXCLAMATION,
        IconName::WarningTriangle => &[
            Stroke(&[Move(12., 3.5), Line(21.5, 20.), Line(2.5, 20.), Close]),
            Stroke(&[Move(12., 9.5), Line(12., 14.)]),
            Fill(&[
                Move(12., 15.6),
                Arc(1.1, true, 12., 17.8),
                Arc(1.1, true, 12., 15.6),
                Close,
            ]),
        ],
        IconName::QuestionmarkCircle => &[
            RING,
            Stroke(&[
                Move(9., 9.5),
                Curve([9., 5.8, 15., 5.8, 15., 9.5]),
                Curve([15., 11.6, 12., 11.6, 12., 14.]),
            ]),
            Fill(&[
                Move(12., 15.8),
                Arc(1.1, true, 12., 18.),
                Arc(1.1, true, 12., 15.8),
                Close,
            ]),
        ],
        IconName::Bell => &[
            Stroke(&[
                Move(4., 17.5),
                Curve([6., 15.5, 6., 13.5, 6., 10.]),
                Arc(6., true, 18., 10.),
                Curve([18., 13.5, 18., 15.5, 20., 17.5]),
                Close,
            ]),
            Stroke(&[Move(10., 20.5), Line(14., 20.5)]),
        ],
        IconName::LocationPin => &[
            Stroke(&[
                Move(12., 21.5),
                Curve([7., 16., 5., 13., 5., 9.5]),
                Arc(7., true, 19., 9.5),
                Curve([19., 13., 17., 16., 12., 21.5]),
                Close,
            ]),
            Fill(&[
                Move(12., 7.),
                Arc(2.4, true, 12., 11.8),
                Arc(2.4, true, 12., 7.),
                Close,
            ]),
        ],
        IconName::Camera => &[
            Stroke(&[
                Move(3., 7.5),
                Line(7.5, 7.5),
                Line(9., 4.5),
                Line(15., 4.5),
                Line(16.5, 7.5),
                Line(21., 7.5),
                Line(21., 19.5),
                Line(3., 19.5),
                Close,
            ]),
            Stroke(&[
                Move(12., 9.5),
                Arc(3.5, true, 12., 16.5),
                Arc(3.5, true, 12., 9.5),
            ]),
        ],
        IconName::Microphone => &[
            Fill(&[
                Move(9., 6.),
                Arc(3., true, 15., 6.),
                Line(15., 11.5),
                Arc(3., true, 9., 11.5),
                Close,
            ]),
            Stroke(&[Move(5.5, 11.), Arc(6.5, false, 18.5, 11.)]),
            Stroke(&[Move(12., 17.5), Line(12., 21.5)]),
        ],
        IconName::Mail => &[
            Stroke(&[
                Move(3., 5.5),
                Line(21., 5.5),
                Line(21., 18.5),
                Line(3., 18.5),
                Close,
            ]),
            Stroke(&[Move(3.5, 6.5), Line(12., 13.), Line(20.5, 6.5)]),
        ],
        IconName::Lock => &[
            Fill(&[
                Move(5., 10.5),
                Line(19., 10.5),
                Line(19., 21.),
                Line(5., 21.),
                Close,
            ]),
            Stroke(&[
                Move(8., 10.5),
                Line(8., 7.),
                Arc(4., true, 16., 7.),
                Line(16., 10.5),
            ]),
        ],
        IconName::Plus => &[
            Stroke(&[Move(12., 4.), Line(12., 20.)]),
            Stroke(&[Move(4., 12.), Line(20., 12.)]),
        ],
        IconName::Minus => &[Stroke(&[Move(4., 12.), Line(20., 12.)])],
        IconName::Ellipsis => &[
            Fill(&[
                Move(5., 10.),
                Arc(2., true, 5., 14.),
                Arc(2., true, 5., 10.),
                Close,
            ]),
            Fill(&[
                Move(12., 10.),
                Arc(2., true, 12., 14.),
                Arc(2., true, 12., 10.),
                Close,
            ]),
            Fill(&[
                Move(19., 10.),
                Arc(2., true, 19., 14.),
                Arc(2., true, 19., 10.),
                Close,
            ]),
        ],
        IconName::ExternalLink => &[
            Stroke(&[
                Move(11., 5.),
                Line(4., 5.),
                Line(4., 20.),
                Line(19., 20.),
                Line(19., 13.),
            ]),
            Stroke(&[Move(14.5, 3.5), Line(20.5, 3.5), Line(20.5, 9.5)]),
            Stroke(&[Move(20.5, 3.5), Line(11., 13.)]),
        ],
        IconName::Share => &[
            Stroke(&[Move(12., 15.), Line(12., 3.5)]),
            Stroke(&[Move(7.5, 7.5), Line(12., 3.), Line(16.5, 7.5)]),
            Stroke(&[
                Move(7.5, 11.),
                Line(5., 11.),
                Line(5., 21.),
                Line(19., 21.),
                Line(19., 11.),
                Line(16.5, 11.),
            ]),
        ],
        IconName::Download => &[
            Stroke(&[Move(12., 3.), Line(12., 15.)]),
            Stroke(&[Move(6.5, 10.), Line(12., 15.5), Line(17.5, 10.)]),
            Stroke(&[Move(4., 20.5), Line(20., 20.5)]),
        ],
        IconName::ShoppingCart => &[
            Stroke(&[
                Move(2., 4.),
                Line(5.5, 4.),
                Line(8., 15.5),
                Line(18.5, 15.5),
                Line(21., 7.5),
                Line(6.3, 7.5),
            ]),
            Fill(&[
                Move(9.5, 18.),
                Arc(1.7, true, 9.5, 21.4),
                Arc(1.7, true, 9.5, 18.),
                Close,
            ]),
            Fill(&[
                Move(17., 18.),
                Arc(1.7, true, 17., 21.4),
                Arc(1.7, true, 17., 18.),
                Close,
            ]),
        ],
        IconName::Tag => &[
            Stroke(&[
                Move(3.5, 3.5),
                Line(12., 3.5),
                Line(21., 12.5),
                Line(12.5, 21.),
                Line(3.5, 12.),
                Close,
            ]),
            Fill(&[
                Move(8., 6.4),
                Arc(1.6, true, 8., 9.6),
                Arc(1.6, true, 8., 6.4),
                Close,
            ]),
        ],
        IconName::Gift => &[
            Stroke(&[
                Move(3., 8.),
                Line(21., 8.),
                Line(21., 12.),
                Line(3., 12.),
                Close,
            ]),
            Stroke(&[Move(5., 12.), Line(5., 21.), Line(19., 21.), Line(19., 12.)]),
            Stroke(&[Move(12., 8.), Line(12., 21.)]),
            Stroke(&[
                Move(12., 8.),
                Curve([6., 8., 6., 2.5, 9., 2.5]),
                Curve([11., 2.5, 12., 5., 12., 8.]),
                Curve([12., 5., 13., 2.5, 15., 2.5]),
                Curve([18., 2.5, 18., 8., 12., 8.]),
            ]),
        ],
        IconName::Clock => &[
            RING,
            Stroke(&[Move(12., 6.5), Line(12., 12.), Line(16., 14.)]),
        ],
        IconName::Timer => &[
            Stroke(&[
                Move(12., 6.),
                Arc(7.5, true, 12., 21.),
                Arc(7.5, true, 12., 6.),
            ]),
            Stroke(&[Move(9.5, 2.5), Line(14.5, 2.5)]),
            Stroke(&[Move(12., 9.5), Line(12., 14.)]),
        ],
        IconName::Calendar => &[
            Stroke(&[
                Move(3.5, 5.5),
                Line(20.5, 5.5),
                Line(20.5, 20.5),
                Line(3.5, 20.5),
                Close,
            ]),
            Stroke(&[Move(3.5, 10.), Line(20.5, 10.)]),
            Stroke(&[Move(8., 2.5), Line(8., 7.)]),
            Stroke(&[Move(16., 2.5), Line(16., 7.)]),
        ],
    }
}

/// Icons that point along the reading direction.
fn follows_reading_direction(icon: IconName) -> bool {
    matches!(
        icon,
        IconName::ForwardArrow
            | IconName::BackArrow
            | IconName::ChevronForward
            | IconName::ChevronBackward
    )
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
    /// Draws the icon as large as fits, in the middle of `area`.
    pub fn paint(self, area: Bounds<Pixels>, turn: f32, window: &mut Window) {
        let side = area.size.width.min(area.size.height) * self.scale;
        if side <= px(0.) {
            return;
        }
        let unit = side / UNITS;
        let origin = area.center() - point(side / 2., side / 2.);
        let is_mirrored = self.is_rtl && follows_reading_direction(self.icon);
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        let place = |x: f32, y: f32| -> Point<Pixels> {
            let x = if is_mirrored { UNITS - x } else { x };
            let (x, y) = (x - UNITS / 2., y - UNITS / 2.);
            let (x, y) = (x * cos - y * sin, x * sin + y * cos);
            origin + point(unit * (x + UNITS / 2.), unit * (y + UNITS / 2.))
        };
        for mark in marks(self.icon) {
            let (mut path, steps) = match mark {
                Stroke(steps) => (PathBuilder::stroke(unit * STROKE), steps),
                Fill(steps) => (PathBuilder::fill(), steps),
            };
            for step in *steps {
                match *step {
                    Move(x, y) => path.move_to(place(x, y)),
                    Line(x, y) => path.line_to(place(x, y)),
                    Curve([ax, ay, bx, by, x, y]) => {
                        path.cubic_bezier_to(place(x, y), place(ax, ay), place(bx, by));
                    }
                    Arc(radius, is_clockwise, x, y) => path.arc_to(
                        point(unit * radius, unit * radius),
                        px(0.),
                        false,
                        is_clockwise != is_mirrored,
                        place(x, y),
                    ),
                    Close => path.close(),
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, self.color);
            }
        }
    }
}
