//! What the boxes on the screen have painted so far.
//!
//! GPUI fades each thing for itself. A box fades as one picture if the colour that it lies on
//! covers it in part, which needs that colour to be a plain one.

use std::cell::RefCell;

use gpui::{Bounds, Hsla, Pixels, Window};

use crate::round_clip::{RoundedRect, outlines};

thread_local! {
    static PAINTED: RefCell<Painted> = const { RefCell::new(Painted { depth: 0, parts: Vec::new() }) };
}

struct Painted {
    /// How many boxes are being painted, each in the one before.
    depth: usize,
    /// The lowest first.
    parts: Vec<Part>,
}

/// What a box has painted.
pub(crate) struct Part {
    reach: Bounds<Pixels>,
    plain: Option<Plain>,
}

/// Where a box shows one colour only, or none.
struct Plain {
    shape: RoundedRect,
    seen: Bounds<Pixels>,
    color: Hsla,
}

impl Part {
    /// The look of a box that shows `color` inside of `shape`, and anything else in `reach`.
    pub fn plain(
        reach: Bounds<Pixels>,
        shape: RoundedRect,
        color: Hsla,
        window: &Window,
    ) -> Option<Self> {
        let mask = window.content_mask().bounds;
        let cut = shape.cut_by(&outlines());
        let plain = cut.and_then(|cut| {
            Some(Plain {
                shape: cut.shape?,
                seen: cut.visible.intersect(&mask),
                color,
            })
        });
        Self::within(reach, plain, mask)
    }

    /// Any picture in `reach`.
    pub fn unknown(reach: Bounds<Pixels>, window: &Window) -> Option<Self> {
        Self::within(reach, None, window.content_mask().bounds)
    }

    fn within(reach: Bounds<Pixels>, plain: Option<Plain>, mask: Bounds<Pixels>) -> Option<Self> {
        let reach = reach.intersect(&mask);
        (!reach.is_empty()).then_some(Self { reach, plain })
    }
}

/// A box that is being painted. It ends when it is dropped, so also when painting panics.
pub(crate) struct Painting {
    start: usize,
}

impl Painting {
    /// Starts a box that has painted `look`.
    pub fn enter(look: Option<Part>) -> Self {
        PAINTED.with_borrow_mut(|painted| {
            if painted.depth == 0 {
                painted.parts.clear();
            }
            painted.depth += 1;
            let start = painted.parts.len();
            painted.parts.extend(look);
            Self { start }
        })
    }

    /// `picture` stands for all that the box has painted.
    pub fn becomes(&self, picture: Option<Part>) {
        PAINTED.with_borrow_mut(|painted| {
            painted.parts.truncate(self.start);
            painted.parts.extend(picture);
        });
    }
}

impl Drop for Painting {
    fn drop(&mut self) {
        PAINTED.with_borrow_mut(|painted| painted.depth -= 1);
    }
}

/// The colour that `area` would be painted on now, if it is a plain and opaque one.
pub(crate) fn color_below(area: RoundedRect, window: &Window) -> Option<Hsla> {
    let mut cutting = outlines();
    let mask = window.content_mask().bounds;
    let seen = cutting
        .iter()
        .fold(area.bounds.intersect(&mask), |seen, outline| {
            seen.intersect(&outline.bounds)
        });
    cutting.push(area);
    PAINTED.with_borrow(|painted| {
        if painted.depth == 0 {
            return None;
        }
        let mut above = Vec::new();
        for part in painted.parts.iter().rev() {
            if !part.reach.intersects(&seen) {
                continue;
            }
            let plain = part.plain.as_ref()?;
            if !plain.shape.covers(seen, plain.seen, &cutting) {
                return None;
            }
            if plain.color.is_opaque() {
                let blend = |below: Hsla, color: Hsla| below.blend(color);
                return Some(above.into_iter().rev().fold(plain.color, blend));
            }
            above.push(plain.color);
        }
        None
    })
}
