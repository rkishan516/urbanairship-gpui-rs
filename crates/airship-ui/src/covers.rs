//! What lies over the fills in a box that fades.
//!
//! GPUI fades each thing for itself, so that a faded fill shows through a faded picture on it. In
//! a browser the picture hides the fill, and both fade together. Where the colour below the box is
//! not known, the fill is left out below what hides it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{Bounds, ContentMask, Edges, Pixels, Window, px};

use crate::focus_ring::strips_around;
use crate::round_box::on_pixels;
use crate::round_clip::{RoundedRect, outlines};

thread_local! {
    /// The boxes that fade around what is laid out now, the outermost first.
    static FADING: RefCell<Vec<Covers>> = const { RefCell::new(Vec::new()) };
}

/// The opaque boxes and pictures in a box that fades, the lowest first.
#[derive(Clone, Default)]
pub(crate) struct Covers(Rc<Shared>);

#[derive(Default)]
struct Shared {
    /// Whether each part fades for itself.
    is_apart: Cell<bool>,
    shapes: RefCell<Vec<Cover>>,
}

struct Cover {
    shape: RoundedRect,
    seen: Bounds<Pixels>,
}

impl Covers {
    /// Collects what is laid out until the result is dropped.
    pub fn collect(&self) -> Collecting {
        FADING.with_borrow_mut(|fading| fading.push(self.clone()));
        Collecting
    }
}

/// Ends when it is dropped, so also when the layout panics.
pub(crate) struct Collecting;

impl Drop for Collecting {
    fn drop(&mut self) {
        FADING.with_borrow_mut(|fading| fading.pop());
    }
}

/// Where a box is among what a box that fades holds.
#[derive(Clone)]
pub(crate) struct Place {
    covers: Covers,
    /// The first of the covers that lie over it.
    above: usize,
}

impl Place {
    /// The place of what is laid out now, if it is in a box that fades.
    pub fn next() -> Option<Self> {
        let covers = FADING.with_borrow(|fading| fading.last().cloned())?;
        let above = covers.0.shapes.borrow().len();
        Some(Self { covers, above })
    }

    /// Notes that nothing shows through `shape`, which is at this place.
    pub fn hides(&mut self, shape: RoundedRect, window: &Window) {
        let scale = window.scale_factor();
        let (bounds, _) = on_pixels(shape.bounds, Edges::default(), scale);
        let cut = RoundedRect::new(bounds, shape.radii).cut_by(&outlines());
        let Some((cut, shape)) = cut.and_then(|cut| Some((cut, cut.shape?))) else {
            return;
        };
        let seen = cut.visible.intersect(&window.content_mask().bounds);
        if !seen.is_empty() {
            let mut shapes = self.covers.0.shapes.borrow_mut();
            shapes.push(Cover { shape, seen });
            self.above = shapes.len();
        }
    }

    /// From now on each part of the box fades for itself.
    pub fn fade_apart(&self) {
        self.covers.0.is_apart.set(true);
    }

    /// Whether what is here fades for itself.
    pub fn is_apart(&self) -> bool {
        self.covers.0.is_apart.get()
    }

    /// The parts of `area` that nothing hides.
    fn free(&self, area: Bounds<Pixels>, scale: f32) -> Vec<Bounds<Pixels>> {
        let shapes = self.covers.0.shapes.borrow();
        let mut parts = vec![area];
        for Cover { shape, seen } in &shapes[self.above..] {
            let beside: Vec<_> = shape.beside_corners(scale).collect();
            let left = |part: Bounds<Pixels>| {
                let hidden = part.intersect(seen);
                if hidden.is_empty() {
                    return vec![part];
                }
                let corners = beside.iter().map(|corner| corner.intersect(&hidden));
                let around = strips_around(hidden, part).into_iter();
                around
                    .chain(corners)
                    .filter(|part| !part.is_empty())
                    .collect()
            };
            parts = parts.into_iter().flat_map(left).collect();
        }
        parts
    }

    /// Calls `paint`, which paints in `area`, for each part of that which nothing hides.
    pub fn paint_free(
        &self,
        area: Bounds<Pixels>,
        window: &mut Window,
        paint: &mut dyn FnMut(&mut Window),
    ) {
        let scale = window.scale_factor();
        let (area, _) = on_pixels(area, Edges::default(), scale);
        for part in self.free(area, scale) {
            // GPUI rounds the edges of a mask outwards, also the last digits of a whole pixel.
            let bounds = part.inset(px(0.01));
            window.with_content_mask(Some(ContentMask { bounds }), &mut *paint);
        }
    }
}
