//! What shows of a web view that lies over the window: its round corners, and the holes for
//! what the scene paints over it.

use airship_gpui::scene_view::HostPatch;
use gpui::{Bounds, Corners, Pixels};

/// Pixels of the screen, counted from the corner of the web view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub(crate) fn on_screen(bounds: Bounds<Pixels>, scale: f32) -> Self {
        Self {
            left: to_screen(bounds.left(), scale),
            top: to_screen(bounds.top(), scale),
            right: to_screen(bounds.right(), scale),
            bottom: to_screen(bounds.bottom(), scale),
        }
    }

    fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

/// The part of a web view that shows: everything in `shows` that is not in `holes`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    pub shows: Vec<Area>,
    pub holes: Vec<Area>,
}

impl Outline {
    /// `None` when all of the web view shows.
    pub fn of(web: &HostPatch, covers: &[HostPatch], scale: f32) -> Option<Self> {
        let from = [web.bounds.left(), web.bounds.top()].map(|at| to_screen(at, scale));
        let shows = areas(web, from, scale);
        let holes: Vec<_> = covers
            .iter()
            .flat_map(|cover| areas(cover, from, scale))
            .collect();
        let whole = Area {
            left: 0,
            top: 0,
            right: to_screen(web.bounds.size.width, scale),
            bottom: to_screen(web.bounds.size.height, scale),
        };
        if shows == [whole] && holes.is_empty() {
            return None;
        }
        Some(Self { shows, holes })
    }

    /// The part of what shows that lies under `shades`. `None` when they leave all of it free.
    pub fn shaded(
        web: &HostPatch,
        shades: &[HostPatch],
        covers: &[HostPatch],
        scale: f32,
    ) -> Option<Self> {
        let from = [web.bounds.left(), web.bounds.top()].map(|at| to_screen(at, scale));
        let seen = areas(web, from, scale);
        let shows: Vec<_> = shades
            .iter()
            .flat_map(|shade| areas(shade, from, scale))
            .flat_map(|area| seen.iter().map(move |part| part.intersect(area)))
            .filter(|area| !area.is_empty())
            .collect();
        let holes = covers.iter().flat_map(|cover| areas(cover, from, scale));
        (!shows.is_empty()).then(|| Self {
            shows,
            holes: holes.collect(),
        })
    }

    /// The same, counted from a point that is so far to the left and above.
    #[doc(hidden)]
    pub fn moved(mut self, x: i32, y: i32) -> Self {
        for area in self.shows.iter_mut().chain(&mut self.holes) {
            area.left += x;
            area.top += y;
            area.right += x;
            area.bottom += y;
        }
        self
    }

    pub fn shows_at(&self, x: i32, y: i32) -> bool {
        let is_in = |areas: &[Area]| areas.iter().any(|area| area.contains(x, y));
        is_in(&self.shows) && !is_in(&self.holes)
    }
}

fn to_screen(at: Pixels, scale: f32) -> i32 {
    (f32::from(at) * scale).round() as i32
}

/// A rectangle for the middle of `patch`, and one for each step of its round corners.
fn areas(patch: &HostPatch, from: [i32; 2], scale: f32) -> Vec<Area> {
    let on_screen = |bounds: Bounds<Pixels>| {
        let area = Area::on_screen(bounds, scale);
        Area {
            left: area.left - from[0],
            top: area.top - from[1],
            right: area.right - from[0],
            bottom: area.bottom - from[1],
        }
    };
    let whole = on_screen(patch.bounds);
    let visible = on_screen(patch.visible);
    let Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    } = patch
        .corners
        .clamp_radii_for_quad_size(patch.bounds.size)
        .map(|radius| f32::from(*radius) * scale);
    let top = top_left.max(top_right).ceil() as i32;
    let bottom = bottom_left.max(bottom_right).ceil() as i32;

    let mut steps: Vec<Area> = Vec::new();
    let mut add = |area: Area| {
        if area.is_empty() {
            return;
        }
        match steps.last_mut() {
            Some(last) if last.left == area.left && last.right == area.right => {
                last.bottom = area.bottom;
            }
            _ => steps.push(area),
        }
    };
    let row = |y: i32, left: i32, right: i32| Area {
        left: whole.left + left,
        top: y,
        right: whole.right - right,
        bottom: y + 1,
    };
    // Two corners above each other can share a row when their radii are rounded up.
    let middle = (whole.top + top).min(whole.bottom);
    let end = (whole.bottom - bottom).max(middle);
    for y in whole.top..middle {
        let depth = y - whole.top;
        add(row(y, inset(top_left, depth), inset(top_right, depth)));
    }
    add(Area {
        top: middle,
        bottom: end,
        ..whole
    });
    for y in end..whole.bottom {
        let depth = whole.bottom - 1 - y;
        add(row(
            y,
            inset(bottom_left, depth),
            inset(bottom_right, depth),
        ));
    }
    steps
        .into_iter()
        .map(|area| area.intersect(visible))
        .filter(|area| !area.is_empty())
        .collect()
}

/// How far a round corner begins inside the edge, `depth` rows away from its end.
fn inset(radius: f32, depth: i32) -> i32 {
    let above = radius - (depth as f32 + 0.5);
    if above <= 0. {
        return 0;
    }
    (radius - (radius * radius - above * above).max(0.).sqrt()).round() as i32
}
