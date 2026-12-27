use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{Along, App, Axis, FocusHandle, ScrollHandle, Window, px};

use super::bar::{Part, Rail};
use super::keys::Step;
use super::motion::Motion;

/// How long a button is held until it scrolls on, and how long each step takes then.
const HOLD: Duration = Duration::from_millis(250);
const REPEAT: Duration = Duration::from_millis(50);

/// A drag lets go of the content while the pointer is more widths of the bar beside it.
const FAR: f32 = 8.;

/// Where a [`ScrollArea`](super::ScrollArea) is. Keep it as long as the area shows.
#[derive(Clone)]
pub struct ScrollState(pub(super) Rc<Inner>);

pub(super) struct Inner {
    pub handle: ScrollHandle,
    pub focus: FocusHandle,
    /// The bar when the area was drawn the last time.
    pub rail: Cell<Option<Rail>>,
    pub press: Cell<Option<Press>>,
    motion: Cell<Option<Motion>>,
    /// The length of the area and how far its content can be scrolled, where
    /// that is not for GPUI's handle to know.
    pub extent: Cell<Option<(f32, f32)>>,
    /// How far the content could be scrolled when the area was drawn the last time.
    last_range: Cell<f32>,
    /// What had the focus when the area was drawn the last time.
    last_focus: RefCell<Option<FocusHandle>>,
}

/// What the left button of the mouse holds on the bar.
#[derive(Clone, Copy, Debug)]
pub(super) enum Press {
    Held {
        part: Part,
        /// Where the pointer is along the bar, if it is over the bar.
        pointer: Option<f32>,
        /// The time up to which the content has moved.
        until: Instant,
    },
    /// The thumb, with the pointer and the content where the drag began.
    Drag { pointer: f32, gone: f32 },
    /// What does nothing now, such as the arrow at the end where the content is.
    Idle,
}

impl ScrollState {
    pub fn new(cx: &mut App) -> Self {
        Self::with_focus(cx.focus_handle())
    }

    /// Keys scroll the area while `focus` or something in it has the focus.
    pub fn with_focus(focus: FocusHandle) -> Self {
        Self(Rc::new(Inner::new(focus)))
    }

    /// GPUI's handle, for the offset and how far it can go.
    pub fn handle(&self) -> &ScrollHandle {
        &self.0.handle
    }

    /// Whether the area had a bar when it was drawn the last time.
    pub fn has_bar(&self) -> bool {
        self.0.rail.get().is_some()
    }

    /// Scrolls at once by `distance` pixels, forward if it is positive. Tells whether the
    /// content moved, which it does not beyond its ends.
    pub fn scroll_by(&self, axis: Axis, distance: f32, window: &mut Window) -> bool {
        self.0.jump(axis, distance, window)
    }
}

impl Inner {
    pub fn new(focus: FocusHandle) -> Self {
        Self {
            handle: ScrollHandle::new(),
            focus,
            rail: Cell::default(),
            press: Cell::default(),
            motion: Cell::default(),
            extent: Cell::default(),
            last_range: Cell::default(),
            last_focus: RefCell::default(),
        }
    }

    /// Ends a motion where the content is now.
    pub fn stop(&self) {
        self.motion.take();
    }

    /// For when all of the content shows.
    pub fn forget_bar(&self) {
        self.rail.take();
        self.press.take();
    }

    /// How far the content is scrolled.
    pub fn gone(&self, axis: Axis) -> f32 {
        f32::from(-self.handle.offset().along(axis))
    }

    /// How far the content can be scrolled.
    pub fn range(&self, axis: Axis) -> f32 {
        let by_handle = || self.handle.max_offset().along(axis).into();
        let range = self.extent.get().map_or_else(by_handle, |(_, range)| range);
        range.max(0.)
    }

    pub fn go_to(&self, axis: Axis, gone: f32) {
        let gone = gone.clamp(0., self.range(axis));
        let offset = self.handle.offset();
        self.handle
            .set_offset(offset.apply_along(axis, |_| px(-gone)));
    }

    /// Keeps what is shown at the same distance from the end of the content, once that is laid
    /// out. Before, the content was scrolled by `gone`. So the area opens at the end.
    pub fn hold_end(&self, axis: Axis, gone: f32) {
        let range = self.range(axis);
        let grown = range - self.last_range.replace(range);
        if grown != 0. {
            self.motion.take();
            self.go_to(axis, gone + grown);
        }
    }

    /// Moves the content to where it is at this time.
    pub fn advance(&self, axis: Axis, window: &Window, cx: &App) {
        let now = cx.background_executor().now();
        if let Some(running) = self.motion.get() {
            self.go_to(axis, running.at(now));
            if running.is_over(now) {
                self.motion.take();
            }
        }
        let is_held = self.hold(axis, now);
        if is_held || self.motion.get().is_some() {
            window.request_animation_frame();
        }
    }

    /// Scrolls on while a button or the track is held. Tells whether it is.
    fn hold(&self, axis: Axis, now: Instant) -> bool {
        let Some(Press::Held {
            part,
            pointer,
            until,
        }) = self.press.get()
        else {
            return false;
        };
        let passed = now.saturating_duration_since(until);
        self.press.set(Some(Press::Held {
            part,
            pointer,
            until: until.max(now),
        }));
        let on_part = |rail: &(Rail, f32)| rail.0.part_at(rail.1) == Some(part);
        let held = self.rail.get().zip(pointer).filter(on_part);
        if let Some(((rail, pointer), step)) = held.zip(part.step()) {
            let distance = step.distance(self.length(axis)) * passed.div_duration_f32(REPEAT);
            let gone = self.gone(axis);
            self.go_to(axis, gone + rail.until_thumb(part, pointer, distance));
        }
        true
    }

    /// Presses what is `pointer` pixels along the bar.
    pub fn press(&self, axis: Axis, pointer: f32, window: &mut Window, cx: &App) {
        let Some(rail) = self.rail.get() else {
            return;
        };
        let Some(part) = rail.part_at(pointer) else {
            self.press.set(Some(Press::Idle));
            return;
        };
        if let Some(step) = part.step() {
            self.press.set(Some(Press::Held {
                part,
                pointer: Some(pointer),
                until: cx.background_executor().now() + HOLD,
            }));
            self.step(axis, step, window, cx);
        } else {
            self.motion.take();
            let gone = self.gone(axis);
            self.press.set(Some(Press::Drag { pointer, gone }));
        }
        window.refresh();
    }

    /// Follows the pointer while something is pressed. `beside` is how far the
    /// pointer is from the bar, whose width is `width`.
    pub fn follow(&self, axis: Axis, pointer: f32, beside: f32, width: f32, window: &mut Window) {
        let (Some(press), Some(rail)) = (self.press.get(), self.rail.get()) else {
            return;
        };
        match press {
            Press::Held { part, until, .. } => self.press.set(Some(Press::Held {
                part,
                pointer: (beside <= 0.).then_some(pointer),
                until,
            })),
            Press::Drag {
                pointer: start,
                gone,
            } => {
                let is_far = beside > FAR * width;
                let way = if is_far { 0. } else { pointer - start };
                self.go_to(axis, gone + rail.dragged(way));
            }
            Press::Idle => return,
        }
        window.refresh();
    }

    pub fn length(&self, axis: Axis) -> f32 {
        let by_handle = || self.handle.bounds().size.along(axis).into();
        self.extent
            .get()
            .map_or_else(by_handle, |(length, _)| length)
    }

    pub fn step(&self, axis: Axis, step: Step, window: &mut Window, cx: &App) -> bool {
        self.glide(axis, step.distance(self.length(axis)), window, cx)
    }

    /// Scrolls on from the goal of the motion that runs. Tells whether the area
    /// has a use for it. If not, it is for what is around the area.
    pub fn glide(&self, axis: Axis, distance: f32, window: &mut Window, cx: &App) -> bool {
        let now = cx.background_executor().now();
        let motion = self.motion.get();
        let gone = self.gone(axis);
        let running = motion.unwrap_or_else(|| Motion::new(gone, gone, now));
        let goal = (running.to() + distance).clamp(0., self.range(axis));
        if goal == running.to() {
            return motion.is_some();
        }
        if cx.reduce_motion() {
            self.go_to(axis, goal);
        } else {
            self.motion.set(Some(running.redirect(goal, now)));
        }
        window.refresh();
        true
    }

    /// Whether [`glide`](Self::glide) has a use for this distance.
    pub fn can_glide(&self, axis: Axis, distance: f32) -> bool {
        let gone = self.gone(axis);
        let is_moving = self.motion.get().is_some_and(|it| it.to() != gone);
        is_moving || (gone + distance).clamp(0., self.range(axis)) != gone
    }

    /// Tells whether something else has got the focus since the area was drawn.
    pub fn has_new_focus(&self, window: &Window, cx: &App) -> bool {
        let focus = window.focused(cx);
        self.last_focus.replace(focus.clone()) != focus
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
