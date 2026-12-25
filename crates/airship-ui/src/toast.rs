use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, AnyView, Context, EventEmitter, FocusHandle, IntoElement, Pixels,
    Render, Role, Subscription, Task, Window, accesskit::Live, anchored, deferred, div,
    ease_out_quint, point, prelude::*, px,
};

use crate::over_pages::over_pages;

/// The [`deferred`] priority that toasts draw at, below modals.
const TOAST_PRIORITY: usize = 900;
/// Above a modal, and below the open list of a select field.
const PRIORITY_ABOVE_MODALS: usize = 1050;

/// The clock cannot add up every duration.
const LONGEST_DELAY: Duration = Duration::from_secs(365 * 24 * 60 * 60);
/// GPUI divides by the length of an animation.
const SHORTEST_SLIDE: Duration = Duration::from_millis(1);

/// The window edge that a [`Toast`] slides in from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastEdge {
    #[default]
    Top,
    Bottom,
}

/// Where along its edge a [`Toast`] sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastAlign {
    Start,
    #[default]
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToastOptions {
    pub edge: ToastEdge,
    pub align: ToastAlign,
    /// The space between the toast and the window's edges.
    pub margin: Pixels,
    /// How long the toast stays once it has slid in. `None` keeps it until it is dismissed.
    pub duration: Option<Duration>,
    /// How long it takes to slide in, and again to slide out.
    pub slide: Duration,
    /// Whether an open modal leaves the toast in view. For news about what the user does there.
    pub above_modals: bool,
}

impl Default for ToastOptions {
    fn default() -> Self {
        Self {
            edge: ToastEdge::default(),
            align: ToastAlign::default(),
            margin: px(16.),
            duration: None,
            slide: Duration::from_millis(250),
            above_modals: false,
        }
    }
}

/// Why a [`Toast`] went away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastDismissal {
    Timeout,
    /// [`Toast::dismiss`] was called.
    Requested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastEvent {
    /// The toast has slid out and draws nothing any more.
    Dismissed(ToastDismissal),
}

enum Phase {
    Shown,
    /// Slides out from where it was, as a share of the full distance.
    Leaving {
        from: f32,
    },
    Gone,
}

/// Slides a view in over the window's edge, and out again after a while.
///
/// Only the view itself blocks clicks. Render the entity anywhere in the window.
/// The time on screen does not run while the pointer is over it, or while
/// keyboard focus is inside.
pub struct Toast {
    content: AnyView,
    options: ToastOptions,
    phase: Phase,
    /// How much of the way in the toast was when last drawn, from 0 to 1.
    progress: Rc<Cell<f32>>,
    /// How far the toast has to move to be out of sight.
    distance: Option<Pixels>,
    remaining: Option<Duration>,
    /// When the time on screen last started to run.
    running_since: Option<Instant>,
    timer: Option<Task<()>>,
    is_hovered: bool,
    /// Contains the content.
    focus: FocusHandle,
    /// Made with the first frame, as only a window has focus.
    focus_watch: Option<[Subscription; 2]>,
}

impl EventEmitter<ToastEvent> for Toast {}

impl Toast {
    pub fn new(content: impl Into<AnyView>, options: ToastOptions, cx: &mut Context<Self>) -> Self {
        let mut toast = Self {
            content: content.into(),
            phase: Phase::Shown,
            progress: Rc::new(Cell::new(0.)),
            distance: None,
            remaining: options
                .duration
                .map(|duration| duration.saturating_add(options.slide)),
            options,
            running_since: None,
            timer: None,
            is_hovered: false,
            focus: cx.focus_handle(),
            focus_watch: None,
        };
        toast.run(cx);
        toast
    }

    /// Slides the toast out. Does nothing if it is already leaving.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.leave(ToastDismissal::Requested, cx);
    }

    fn watch_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_watch.is_none() {
            let focus = self.focus.clone();
            self.focus_watch = Some([
                cx.on_focus_in(&focus, window, Self::run_or_pause),
                cx.on_focus_out(&focus, window, |toast, _, window, cx| {
                    toast.run_or_pause(window, cx)
                }),
            ]);
        }
    }

    fn run_or_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_hovered || self.focus.contains_focused(window, cx) {
            self.pause(cx);
        } else {
            self.run(cx);
        }
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let (Some(remaining), None) = (self.remaining, self.running_since) else {
            return;
        };
        self.running_since = Some(cx.background_executor().now());
        self.after(remaining, cx, |toast, cx| {
            toast.leave(ToastDismissal::Timeout, cx)
        });
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        let (Some(remaining), Some(since)) = (self.remaining, self.running_since.take()) else {
            return;
        };
        let ran = cx.background_executor().now().duration_since(since);
        self.remaining = Some(remaining.saturating_sub(ran));
        self.timer = None;
    }

    fn leave(&mut self, dismissal: ToastDismissal, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Shown) {
            return;
        }
        self.phase = Phase::Leaving {
            from: self.progress.get(),
        };
        // From here on, neither the pointer nor focus pauses or resumes anything.
        self.remaining = None;
        let slide = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            self.options.slide
        };
        self.after(slide, cx, move |toast, cx| {
            toast.phase = Phase::Gone;
            cx.emit(ToastEvent::Dismissed(dismissal));
            cx.notify();
        });
        cx.notify();
    }

    fn after(
        &mut self,
        delay: Duration,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        self.timer = Some(cx.spawn(async move |toast, cx| {
            cx.background_executor()
                .timer(delay.min(LONGEST_DELAY))
                .await;
            toast.update(cx, then).ok();
        }));
    }
}

impl Render for Toast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (slide, from) = match self.phase {
            Phase::Shown => ("in", None),
            Phase::Leaving { from } => ("out", Some(from)),
            Phase::Gone => return div().into_any_element(),
        };
        self.watch_focus(window, cx);
        let viewport = window.viewport_size();
        // The first frame is drawn out of sight, whatever the height turns out to be.
        let distance = self.distance.unwrap_or(viewport.height);
        let edge = self.options.edge;
        let progress = self.progress.clone();
        let toast = cx.entity().downgrade();
        let margin = self.options.margin;

        let content = div()
            .id("toast")
            .role(Role::Status)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Polite))
            .relative()
            .max_w_full()
            .occlude()
            .track_focus(&self.focus)
            // A click must not take focus from what the user works on.
            .on_any_mouse_down(|_, window, _| window.prevent_default())
            .on_hover(cx.listener(|toast, is_hovered: &bool, window, cx| {
                toast.is_hovered = *is_hovered;
                toast.run_or_pause(window, cx);
            }))
            .child(self.content.clone());
        let content = over_pages("layer", content).with_animation(
            slide,
            Animation::new(self.options.slide.max(SHORTEST_SLIDE)),
            move |content, time| {
                let shown = match from {
                    None => ease_out_quint()(time),
                    Some(from) => from * (1. - time * time),
                };
                progress.set(shown);
                let away = distance * (1. - shown);
                match edge {
                    ToastEdge::Top => content.top(-away),
                    ToastEdge::Bottom => content.top(away),
                }
            },
        );
        let layer = div()
            .on_children_prepainted(move |bounds, _, cx| {
                let height = bounds.first().map(|bounds| bounds.size.height + margin);
                toast.update(cx, |toast, _| toast.distance = height).ok();
            })
            .flex()
            .flex_col()
            .w(viewport.width)
            .h(viewport.height)
            .p(margin)
            .map(|layer| match edge {
                ToastEdge::Top => layer.justify_start(),
                ToastEdge::Bottom => layer.justify_end(),
            })
            .map(|layer| match self.options.align {
                ToastAlign::Start => layer.items_start(),
                ToastAlign::Center => layer.items_center(),
                ToastAlign::End => layer.items_end(),
            })
            .child(content);
        let priority = if self.options.above_modals {
            PRIORITY_ABOVE_MODALS
        } else {
            TOAST_PRIORITY
        };
        deferred(anchored().position(point(px(0.), px(0.))).child(layer))
            .with_priority(priority)
            .into_any_element()
    }
}
