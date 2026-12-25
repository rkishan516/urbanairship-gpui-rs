use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{Along, App, Axis, FocusHandle, ScrollHandle, Window, px};

use super::keys::Step;
use super::motion::Motion;

/// Where a [`ScrollArea`](super::ScrollArea) is. Keep it as long as the area shows.
#[derive(Clone)]
pub struct ScrollState(pub(super) Rc<Inner>);

pub(super) struct Inner {
    pub handle: ScrollHandle,
    pub focus: FocusHandle,
    pub has_bar: Cell<bool>,
    motion: RefCell<Option<Motion>>,
}

impl ScrollState {
    pub fn new(cx: &mut App) -> Self {
        Self(Rc::new(Inner {
            handle: ScrollHandle::new(),
            focus: cx.focus_handle(),
            has_bar: Cell::new(false),
            motion: RefCell::default(),
        }))
    }

    /// GPUI's handle, for the offset and how far it can go.
    pub fn handle(&self) -> &ScrollHandle {
        &self.0.handle
    }

    /// Whether the area had a bar when it was drawn the last time.
    pub fn has_bar(&self) -> bool {
        self.0.has_bar.get()
    }
}

impl Inner {
    /// How far the content is scrolled.
    pub fn gone(&self, axis: Axis) -> f32 {
        f32::from(-self.handle.offset().along(axis))
    }

    /// How far the content can be scrolled.
    pub fn range(&self, axis: Axis) -> f32 {
        f32::from(self.handle.max_offset().along(axis)).max(0.)
    }

    fn go_to(&self, axis: Axis, gone: f32) {
        let gone = gone.clamp(0., self.range(axis));
        let offset = self.handle.offset();
        self.handle
            .set_offset(offset.apply_along(axis, |_| px(-gone)));
    }

    /// Moves the content to where it is at this time.
    pub fn advance(&self, axis: Axis, window: &Window, cx: &App) {
        let now = cx.background_executor().now();
        let mut motion = self.motion.borrow_mut();
        let Some(running) = *motion else {
            return;
        };
        self.go_to(axis, running.at(now));
        if running.is_over(now) {
            *motion = None;
        } else {
            window.request_animation_frame();
        }
    }

    pub fn step(&self, axis: Axis, step: Step, window: &mut Window, cx: &App) -> bool {
        let length = self.handle.bounds().size.along(axis).into();
        self.glide(axis, step.distance(length), window, cx)
    }

    /// Scrolls on from the goal of the motion that runs. Tells whether the area
    /// has a use for it. If not, it is for what is around the area.
    fn glide(&self, axis: Axis, distance: f32, window: &mut Window, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let mut motion = self.motion.borrow_mut();
        let gone = self.gone(axis);
        let running = motion.unwrap_or_else(|| Motion::new(gone, gone, now));
        let goal = (running.to() + distance).clamp(0., self.range(axis));
        if goal == running.to() {
            return motion.is_some();
        }
        if cx.reduce_motion() {
            self.go_to(axis, goal);
        } else {
            *motion = Some(running.redirect(goal, now));
        }
        window.refresh();
        true
    }

    /// Scrolls at once and ends a motion. Tells whether the content moved.
    pub fn jump(&self, axis: Axis, distance: f32, window: &mut Window) -> bool {
        self.motion.take();
        let gone = self.gone(axis);
        self.go_to(axis, gone + distance);
        let has_moved = self.gone(axis) != gone;
        if has_moved {
            window.refresh();
        }
        has_moved
    }
}
