//! What a press on a pager comes to, and how pages come to their place. The rules
//! and their numbers are those of the Web SDK, measured with `tools/web-reference`.

use std::mem;
use std::time::{Duration, Instant};

use airship_layout::scene::Swipe;

/// How far the pointer goes on one axis before a press becomes a drag, in px.
const START: f32 = 8.;
/// A move counts for the speed if it comes later than this after the last one
/// that did.
const RECORD_GAP: Duration = Duration::from_millis(30);
/// For how many seconds the pages would go on at the speed of the release.
const PROJECTION: f32 = 0.2;
/// The part of the width that they have to get beyond for the page to turn.
const TURN: f32 = 0.25;
/// What is left of a drag to a side without a page.
pub(crate) const RESISTANCE: f32 = 0.35;
/// How long pages that slide take to their place, whatever moved them.
pub(crate) const SLIDE: Duration = Duration::from_millis(500);
/// How long a press lasts before it holds the page. Then it is no tap any more.
pub(crate) const HOLD: Duration = Duration::from_millis(400);
/// How far from the press a tap ends at most, in px.
const TAP: f32 = 30.;
/// How far a swipe up or down goes at least, in px.
const SWIPE: f32 = 250.;
/// How far it leans to a side at most, in degrees.
const SWIPE_LEAN: f32 = 15.;

/// How far the pages are from their place, in px to the right.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) enum Track {
    #[default]
    Rests,
    /// They follow the pointer.
    Follows(f32),
    /// They go to their place by themselves.
    Slides { from: f32, began: Instant },
}

impl Track {
    pub fn offset(&self, now: Instant) -> f32 {
        match *self {
            Self::Rests => 0.,
            Self::Follows(offset) => offset,
            Self::Slides { from, began } => {
                let time = now.saturating_duration_since(began);
                from * (1. - slid(time.as_secs_f32() / SLIDE.as_secs_f32()))
            }
        }
    }
}

/// Where the pointer was at a time, in px from the top left corner of the pager.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pointer {
    pub x: f32,
    pub y: f32,
    pub time: Instant,
}

/// Sides to which pages can go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sides {
    pub left: bool,
    pub right: bool,
}

impl Sides {
    pub const NONE: Self = Self {
        left: false,
        right: false,
    };
    pub const BOTH: Self = Self {
        left: true,
        right: true,
    };

    pub fn without(self, other: Self) -> Self {
        Self {
            left: self.left && !other.left,
            right: self.right && !other.right,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// The pointer has not gone far enough to tell.
    Open,
    /// The pages follow. They were this far from their place when they began to.
    Follows { rest: f32 },
    /// The press never moves the pages.
    Stays,
    /// Another page came while the pages followed.
    Overtaken,
}

/// A press on a pager from the pointer down to the release.
#[derive(Debug)]
pub(crate) struct PageDrag {
    width: f32,
    height: f32,
    /// To which a drag can begin.
    sides: Sides,
    down: Pointer,
    /// The last two moves that count for the speed.
    base: Pointer,
    last: Pointer,
    stage: Stage,
}

impl PageDrag {
    pub fn new(down: Pointer, width: f32, height: f32, sides: Sides) -> Self {
        Self {
            width,
            height,
            sides,
            down,
            base: down,
            last: down,
            stage: Stage::Open,
        }
    }

    /// How far the pages are from their place now, if they follow the pointer.
    /// `rest` is how far they were before this move.
    pub fn follow(&mut self, at: Pointer, rest: f32) -> Option<f32> {
        if self.stage == Stage::Open {
            self.stage = self.start(at, rest);
        }
        let Stage::Follows { rest } = self.stage else {
            return None;
        };
        if at.time.saturating_duration_since(self.last.time) > RECORD_GAP {
            self.base = mem::replace(&mut self.last, at);
        }
        Some(rest + at.x - self.down.x)
    }

    fn start(&self, at: Pointer, rest: f32) -> Stage {
        let is_inside = self.is_inside(at);
        let (x, y) = self.way_to(at);
        let is_free = if x < 0. {
            self.sides.left
        } else {
            self.sides.right
        };
        let (x, y) = (x.abs(), y.abs());
        if is_inside && x.max(y) < START {
            Stage::Open
        } else if is_inside && x > y && is_free {
            Stage::Follows { rest }
        } else {
            Stage::Stays
        }
    }

    /// The side to which the release turns the page, if there is one.
    pub fn turn(&self, up: Pointer) -> Option<Swipe> {
        let Stage::Follows { rest } = self.stage else {
            return None;
        };
        let time = up.time.saturating_duration_since(self.base.time);
        let speed = if time.is_zero() {
            0.
        } else {
            (up.x - self.base.x) / time.as_secs_f32()
        };
        let reach = rest + up.x - self.down.x + speed * PROJECTION;
        (reach.abs() > TURN * self.width).then_some(if reach < 0. {
            Swipe::Left
        } else {
            Swipe::Right
        })
    }

    /// Up or down, if the press was a swipe. The pages may have followed it too.
    pub fn swipe(&self, up: Pointer) -> Option<Swipe> {
        let (x, y) = self.way_to(up);
        let lean = x.abs().atan2(y.abs()).to_degrees();
        let is_swipe = self.is_inside(up) && x.hypot(y) >= SWIPE && lean <= SWIPE_LEAN;
        is_swipe.then_some(if y < 0. { Swipe::Up } else { Swipe::Down })
    }

    pub fn is_tap(&self, up: Pointer) -> bool {
        let (x, y) = self.way_to(up);
        let time = up.time.saturating_duration_since(self.down.time);
        let is_near = self.is_inside(up) && x.hypot(y) <= TAP;
        is_near && time < HOLD && !self.is_dragging()
    }

    fn is_inside(&self, at: Pointer) -> bool {
        (0. ..=self.width).contains(&at.x) && (0. ..=self.height).contains(&at.y)
    }

    /// How far it is from the press, to the right and down.
    fn way_to(&self, at: Pointer) -> (f32, f32) {
        (at.x - self.down.x, at.y - self.down.y)
    }

    /// Another page came. A press that waits goes on with that one.
    pub fn interrupt(&mut self) {
        if self.is_dragging() {
            self.stage = Stage::Overtaken;
        }
    }

    /// Whether the press has become a drag of the pages, even if they do not
    /// follow it any more.
    pub fn is_dragging(&self) -> bool {
        matches!(self.stage, Stage::Follows { .. } | Stage::Overtaken)
    }
}

/// Whether pages are on their way because another one came up. The Web SDK drops every click on
/// them until they are there. Pages that spring back after a drag are on no turn.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) enum PageTurn {
    #[default]
    Done,
    UnderWay {
        since: Instant,
    },
}

impl PageTurn {
    pub fn drops_clicks(self, now: Instant) -> bool {
        match self {
            Self::Done => false,
            Self::UnderWay { since } => now.saturating_duration_since(since) < SLIDE,
        }
    }
}

/// How much of its way a page has gone after this part of the time. The curve
/// is `cubic-bezier(0.25, 0.46, 0.45, 0.94)`.
fn slid(part: f32) -> f32 {
    let bezier = |first: f32, second: f32, at: f32| {
        let left = 1. - at;
        3. * left * left * at * first + 3. * left * at * at * second + at * at * at
    };
    if part >= 1. {
        return 1.;
    }
    // The time only grows along the curve, so halving finds the point.
    let (mut low, mut high) = (0., 1.);
    for _ in 0..16 {
        let middle = (low + high) / 2.;
        if bezier(0.25, 0.45, middle) < part {
            low = middle;
        } else {
            high = middle;
        }
    }
    bezier(0.46, 0.94, low)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drags in the Web SDK 2.25.2 and the page after each. A row has the size of
    /// the pager, the number of pages, the page before and after, how far the
    /// pages were from their place at the start, and then the pointer from the
    /// press to the release as x, y and ms.
    const TURNS: &str = "
        # How far is far enough: 0.25 of the width, with the speed for 0.2 s on top.
        432x384 2 0>1 0  396,262,0  296,262,2  296,262,2499.9
        432x384 2 0>0 0  396,262,0  296,262,2  296,262,2500
        432x384 2 0>1 0  396,262,0  384,262,2  384,262,24.9
        432x384 2 0>0 0  396,262,0  384,262,2.1  384,262,25.2
        540x384 2 0>1 0  490,262,0  430,262,2  430,262,159.9
        540x384 2 0>0 0  490,262,0  430,262,2  430,262,160.1
        360x384 2 0>1 0  320,262,0  270,262,2  270,262,249.9
        360x384 2 0>0 0  320,262,0  270,262,2  270,262,250.1
        324x448 3 1>2 0  162,166,0  87,166,2  87,166,2499.9
        324x448 3 1>1 0  162,166,0  87,166,2  87,166,2500
        432x384 2 0>0 0  396,262,0  288,262,16.1  288,261,75.7  288,260,138  288,259,200.6  288,259,370.4
        432x384 2 0>1 0  396,262,0  287.9,262,18  287.9,261,107.7  287.9,260,180.4  287.9,259,258.7  287.9,259,403.9
        # Which moves count for the speed: those more than 30 ms after the last one.
        432x384 2 0>1 0  396,262,0  306,262,100  305,262,129.9  305,262,130.9
        432x384 2 0>1 0  396,262,0  306,262,100  305,262,130  305,262,131
        432x384 2 0>0 0  396,262,0  306,262,100  305,262,130.1  305,262,131.1
        432x384 2 0>1 0  396,262,0  346,262,30  344,262,75  344,262,76
        432x384 2 0>0 0  396,262,0  346,262,30.1  344,262,75.1  344,262,76.1
        432x384 2 0>0 0  396,262,0  392,262,326.5  336,262,416.1  336,262,429.8
        432x384 2 0>1 0  396,262,0  386,262,313.2  336,262,382.9  336,262,401.9
        432x384 2 0>1 0  396,262,0  386,262,1.9  384,262,71.6  356,262,135.3  356,262,137.9
        432x384 2 0>1 0  396,262,0  296,262,2.7  366,262,9.6  366,262,12.4
        432x384 2 0>0 0  396,262,0  316,262,2.2  314,262,37.4  312,262,67.7  310,262,98.5  308,262,129.4  306,262,160.6  306,262,162.5
        432x448 3 1>1 0  216,166,0  210.8,166,2  205.6,166,33  200.4,166,64  195.2,166,95  190,166,126  184.8,166,157  179.6,166,187.9  174.4,166,219  169.2,166,250  164,166,281  158.8,166,312  153.6,166,343  148.4,166,374  143.2,166,405  138,166,436  132.8,166,467  127.6,166,498  122.4,166,529  117.2,166,560  112,166,591  112,166,1021
        432x448 3 1>2 0  216,166,0  210.8,166,2  205.6,166,33  200.4,166,64  195.2,166,95  190,166,126  184.8,166,157  179.6,166,188  174.4,166,219  169.2,166,250  164,166,281  158.8,166,312  153.6,166,343  148.4,166,373.9  143.2,166,405  138,166,436  132.8,166,467  127.6,166,498  122.4,166,529  117.2,166,560  112,166,589  112,166,1019
        432x384 2 0>0 0  396,262,0  356,262,0  356,262,0
        # The first move of 8 px on one axis decides which way the drag goes.
        432x384 2 0>1 0  396,262,0  390,255,10  336,255,20  266,255,30  266,255,31
        432x384 2 0>0 0  396,262,0  389,256,10  376,202,20  266,202,30  266,202,31
        432x448 3 1>2 0  216,166,0  209,166,10  207,159,20  86,159,30  86,159,31
        432x448 3 1>1 0  216,166,0  216,159,10  209,157,20  86,157,30  86,157,31
        432x448 3 1>1 0  216,166,0  208.1,166,10  196,106,20  86,106,30  86,106,31
        432x448 3 1>1 0  216,166,0  86,166,31
        432x384 2 0>0 0  396,262,0  392,258,6.2  388,254,15.4  384,250,33.9  336,202,43.7  266,132,48.2  266,132,159.1
        432x384 2 0>0 0  396,262,0  396,258,7.3  396,254,15.1  396,250,31  246,250,36.3  246,250,150.2
        432x384 2 0>0 0  396,262,0  396,254,4.3  386,254,17.3  336,254,22.2  266,254,27.7  266,254,140.1
        # Back past the start, and where there is no page.
        432x384 2 0>1 0  396,262,0  336,262,40  457,262,80  458,262,120  401,262,160  401,262,161
        432x384 2 0>0 0  396,262,0  336,262,40  457,262,80  456.5,262,120  436,262,160  436,262,160.9
        432x384 2 0>1 0  216,262,0  276,262,40  277,262,80  96,262,120  96,262,160  96,262,200  96,262,1000
        432x384 2 0>1 0  216,262,0  276,262,40  277,262,80  278,262,120  221,262,160  221,262,161
        432x448 3 1>0 0  216,166,0  156,166,40  154,166,80  153,166,120  211,166,160  211,166,161
        432x448 3 1>2 0  216,166,0  276,166,40  278,166,80  279,166,120  221,166,160  221,166,161
        432x448 3 0>1 0  426,166,0  126,166,2  26,166,4
        432x384 2 1>0 0  36,268,0  46,268,2  41,268,4
        432x384 2 1>0 0  76,268,0  84,268,4.7  84,268,13.7
        # Out of the pager before the drag starts, and after.
        432x384 2 0>0 0  426,262,0  -4,262,2.1  176,262,40.1  176,262,80.1  176,262,120.1  176,262,1000.1
        432x384 2 0>0 0  429,262,0  434,262,2  309,262,40  309,262,80  309,262,120  309,262,1000
        432x448 3 1>1 0  216,4,0  212,-3,2  86,4,40  86,4,80  86,4,120  86,4,1000
        432x448 3 1>2 0  216,4,0  212,1,2  86,4,40  86,4,80  86,4,120  86,4,1000
        432x448 3 1>1 0  216,444,0  212,451,2  86,444,40  86,444,80  86,444,120  86,444,1000
        432x384 2 0>1 0  216,262,0  206,262,2  -14,262,40  -14,262,80  -14,262,120  -14,262,1000
        432x448 3 0>0 0  426,166,0  -4,166,2  -4,166,100
        # Drags without a plan.
        360x448 3 1>2 0  169,166,0  216.5,166,37  180.5,166,53.2  324.5,166,85.6  324,166,107.8  379,166,135.4  379,166,148.5  379,166,174.6  283.5,166,214.6
        360x448 3 1>1 0  217,166,0  227.5,173,31.4  237.5,185,59.5  251,185,92  252,177.5,120.3  258.5,161.5,152.1  266.5,151.5,182.2  262,151.5,182.3
        360x448 3 1>2 0  128,166,0  126,172,12.3  101.5,179.5,30.8  71.5,170.5,67.7  65.5,162,102.1  65.5,162,110.1
        360x448 3 1>2 0  266,166,0  181.5,166.5,28.9  267,166.5,59.1  237,166,87.6  232,164.5,120.2  232,163,150.2  232,163,150.3
        432x448 3 1>1 0  333,166,0  332,166,17.4  329.5,166,29.2  327,166,38.1  323.5,166,50.2  318,166,56.3  310,166,72.5  310,166,73.5
        432x448 3 1>1 0  108,166,0  128,167.5,13  103,174.5,20.5  102.5,192.5,34.7  136,211.5,40.4  120,192,45.6  143.5,213,59.4  143.5,213,99.4
        432x448 3 1>0 0  335,166,0  336,166,17.6  349.5,166,23.4  364,166,35.2  369,166,39.9  373.5,166,55.3  377.5,166,95.3
        432x448 3 1>1 0  348,166,0  372.5,166,30  441.5,166,61  455,166,90.7  455,166,122.9  455,166,154.3  455,166,162.2
        540x448 3 1>1 0  430,166,0  355,166,65.3  304,166,148.6  282.5,166,220.2  267.5,166,300.1  293.5,166,300.2
        540x448 3 1>0 0  434,166,0  513,166,26.3  445.5,166,51.5  425,166,91.3  470.5,166,91.4
        # Pages that still slide when the drag starts.
        432x448 3 1>1 95  376,204,0  368,204,1208  326,204,1218.8  276,204,1225.1  226,204,1232.1  226,204,1735.3
        432x448 3 1>2 95.1  376,204,0  368,204,1196.9  326,204,1203.3  276,204,1209.9  156,204,1237.8  156,204,1726.9
        432x448 3 1>0 98.5  376,204,0  384,204,1183.9  396,204,1190.4  396,204,1686.2
        432x448 3 1>0 95  376,204,0  384,204,1221.8  416,204,1231.6  416,204,1690.1
        432x448 3 1>1 229.2  376,204,0  364,204,19.8  346,204,27  326,204,40.6  316,204,54.6  316,204,71
        432x448 3 1>2 135.8  376,204,0  364,204,9.6  346,204,35.7  326,204,42.3  316,204,49.3  316,204,56.4
        432x448 3 1>2 51.8  376,204,0  364,204,11.6  346,204,40.2  326,204,46.3  316,204,53.4  316,204,64
        432x448 3 1>2 17.6  376,204,0  364,204,28.8  346,204,36.1  326,204,42.5  316,204,56.2  316,204,66.2
        432x448 3 0>0 24.4  76,204,0  86,204,45.5  96,204,87.3  116,204,121.9  136,204,163.6  136,204,362.7
    ";

    /// Presses in the Web SDK 2.25.2 and what each came to, a drag to another
    /// page aside. A row has that, the size of the pager, whether its pages
    /// follow a drag, and then the pointer as above.
    const GESTURES: &str = "
        # A tap is over before 0.4 s, and ends 30 px from where it began at most.
        tap   432x448 fixed  216,204,0  216,204,364
        none  432x448 fixed  216,204,0  216,204,468
        tap   432x448 fixed  216,204,0  246,204,84
        none  432x448 fixed  216,204,0  247,204,79
        tap   432x448 fixed  216,204,0  216,234,93
        none  432x448 fixed  216,204,0  216,236,96
        tap   432x448 fixed  216,204,0  234,222,85
        none  432x448 fixed  216,204,0  238,226,82
        # A swipe goes 250 px, takes any time, and leans to a side by 15 degrees at most.
        none  432x448 fixed  216,434,0  216,185,163
        up    432x448 fixed  216,434,0  216,184,182
        down  432x448 fixed  216,34,0  216,404,111
        up    432x448 fixed  216,434,0  216,134,2508
        up    432x448 fixed  216,434,0  280,192,239
        up    432x448 fixed  216,439,0  296,139,166
        none  432x448 fixed  216,439,0  306,139,165
        up    432x448 fixed  216,439,0  137,139,156
        none  432x448 fixed  216,439,0  135,139,174
        up    432x448 fixed  216,439,0  322,39,175
        none  432x448 fixed  216,439,0  324,39,174
        # Neither ends beside the pager.
        tap   432x256 fixed  216,8,0  216,2,90
        none  432x256 fixed  216,8,0  216,-1,56
        none  432x256 fixed  216,253,0  216,-72,171
        # Where the pages follow, that is no tap, wherever it ends. It can be a swipe.
        tap   432x448 free   276,204,0  271,204,92  271,204,99
        none  432x448 free   276,204,0  267.7,204,64  266,204,95
        none  432x448 free   216,204,0  228,204,51  218,204,127
        up    432x448 free   216,404,0  206,404,32  206,104,114  206,104,415
    ";

    /// Clicks on a button of the page that came, the ms after the turn and what each came to in the
    /// Web SDK 2.25.2. Every turn has its own time.
    const CLICKS: &str = "
        lost   100 230 350 490
        taken  510 650 1000
    ";

    #[test]
    fn a_turn_drops_the_clicks_of_the_web_sdk() {
        let since = Instant::now();
        assert!(!PageTurn::default().drops_clicks(since));
        for row in rows(CLICKS) {
            let mut words = row.split_whitespace();
            let is_lost = words.next() == Some("lost");
            for ms in words {
                let now = since + Duration::from_millis(ms.parse().unwrap());
                let turn = PageTurn::UnderWay { since };
                assert_eq!(turn.drops_clicks(now), is_lost, "{ms} ms");
            }
        }
    }

    fn pointer(text: &str, start: Instant) -> Pointer {
        let mut numbers = text.split(',');
        let mut number = || numbers.next().unwrap();
        Pointer {
            x: number().parse().unwrap(),
            y: number().parse().unwrap(),
            time: start + Duration::from_secs_f64(number().parse::<f64>().unwrap() / 1000.),
        }
    }

    fn rows(table: &str) -> impl Iterator<Item = &str> {
        let lines = table.lines().map(str::trim);
        lines.filter(|line| !line.is_empty() && !line.starts_with('#'))
    }

    #[test]
    fn a_drag_ends_on_the_page_of_the_web_sdk() {
        let start = Instant::now();
        let mut wrong = Vec::new();
        for row in rows(TURNS) {
            let mut words = row.split_whitespace();
            let mut word = || words.next().unwrap();
            let (width, height) = word().split_once('x').unwrap();
            let pages: usize = word().parse().unwrap();
            let (before, after) = word().split_once('>').unwrap();
            let rest: f32 = word().parse().unwrap();
            let pointers: Vec<_> = words.map(|it| pointer(it, start)).collect();
            let [down, moves @ .., up] = pointers.as_slice() else {
                panic!("no drag: {row}");
            };
            let (width, height) = (width.parse().unwrap(), height.parse().unwrap());
            let mut drag = PageDrag::new(*down, width, height, Sides::BOTH);
            for at in moves {
                drag.follow(*at, rest);
            }
            let before: usize = before.parse().unwrap();
            let page = match drag.turn(*up) {
                Some(Swipe::Left) => (before + 1).min(pages - 1),
                Some(Swipe::Right) => before.saturating_sub(1),
                _ => before,
            };
            if page.to_string() != after {
                wrong.push(format!("{page} instead of {after}: {row}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_press_is_the_gesture_of_the_web_sdk() {
        let start = Instant::now();
        let mut wrong = Vec::new();
        for row in rows(GESTURES) {
            let mut words = row.split_whitespace();
            let mut word = || words.next().unwrap();
            let expected = word();
            let (width, height) = word().split_once('x').unwrap();
            let sides = match word() {
                "free" => Sides::BOTH,
                _ => Sides::NONE,
            };
            let pointers: Vec<_> = words.map(|it| pointer(it, start)).collect();
            let [down, moves @ .., up] = pointers.as_slice() else {
                panic!("no press: {row}");
            };
            let (width, height) = (width.parse().unwrap(), height.parse().unwrap());
            let mut press = PageDrag::new(*down, width, height, sides);
            for at in moves {
                press.follow(*at, 0.);
            }
            let gesture = match (press.is_tap(*up), press.swipe(*up)) {
                (true, None) => "tap",
                (false, Some(Swipe::Up)) => "up",
                (false, Some(Swipe::Down)) => "down",
                (false, None) => "none",
                both => panic!("{both:?}: {row}"),
            };
            if gesture != expected {
                wrong.push(format!("{gesture}: {row}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Follows the pointer to each of `points`, 10 ms apart, and tells how far
    /// the pages are from their place then.
    fn followed(drag: &mut PageDrag, rest: f32, points: &[(f32, f32)]) -> Vec<Option<f32>> {
        let mut time = drag.down.time;
        let mut follow = |&(x, y): &(f32, f32)| {
            time += Duration::from_millis(10);
            drag.follow(Pointer { x, y, time }, rest)
        };
        points.iter().map(&mut follow).collect()
    }

    fn press() -> PageDrag {
        let time = Instant::now();
        let down = Pointer {
            x: 216.,
            y: 200.,
            time,
        };
        PageDrag::new(down, 432., 448., Sides::BOTH)
    }

    #[test]
    fn pages_follow_the_pointer_from_eight_pixels_on() {
        let sideways = [(209., 200.), (208., 200.), (150., 300.), (217., 200.)];
        let mut drag = press();
        assert_eq!(
            followed(&mut drag, 0., &sideways),
            [None, Some(-8.), Some(-66.), Some(1.)]
        );
        // A slide that is under way stops where it is.
        assert_eq!(
            followed(&mut press(), 95., &sideways),
            [None, Some(87.), Some(29.), Some(96.)]
        );
        let upwards = [(212., 192.), (100., 192.)];
        assert_eq!(followed(&mut press(), 0., &upwards), [None, None]);
    }

    #[test]
    fn another_page_ends_a_drag_but_no_press_that_waits() {
        let far = Pointer {
            x: 16.,
            ..press().down
        };
        let mut drag = press();
        followed(&mut drag, 0., &[(100., 200.)]);
        drag.interrupt();
        assert_eq!(followed(&mut drag, 0., &[(16., 200.)]), [None]);
        assert_eq!(drag.turn(far), None);
        // The release still belongs to the drag, and to no control.
        assert!(drag.is_dragging());

        let mut waiting = press();
        waiting.interrupt();
        assert_eq!(followed(&mut waiting, 0., &[(16., 200.)]), [Some(-200.)]);
        assert_eq!(waiting.turn(far), Some(Swipe::Left));
    }

    #[test]
    fn pages_slide_along_the_curve_of_the_web_sdk() {
        // Points of `cubic-bezier(0.25, 0.46, 0.45, 0.94)`.
        for (part, way) in [
            (0., 0.),
            (0.184, 0.3419),
            (0.3875, 0.65),
            (0.6469, 0.8831),
            (1., 1.),
        ] {
            assert!((slid(part) - way).abs() < 0.001, "{} at {part}", slid(part));
        }
    }
}
