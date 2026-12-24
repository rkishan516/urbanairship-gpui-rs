use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, AnyView, Context, EventEmitter, IntoElement, Pixels, Render, Role,
    Task, Window, anchored, deferred, div, ease_out_quint, point, prelude::*, px,
};

/// The [`deferred`] priority that toasts draw at, below modals.
const TOAST_PRIORITY: usize = 900;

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
}

impl Default for ToastOptions {
    fn default() -> Self {
        Self {
            edge: ToastEdge::default(),
            align: ToastAlign::default(),
            margin: px(16.),
            duration: None,
            slide: Duration::from_millis(250),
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
/// The time on screen does not run while the pointer is over it.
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
}

impl EventEmitter<ToastEvent> for Toast {}

impl Toast {
    pub fn new(content: impl Into<AnyView>, options: ToastOptions, cx: &mut Context<Self>) -> Self {
        let mut toast = Self {
            content: content.into(),
            phase: Phase::Shown,
            progress: Rc::new(Cell::new(0.)),
            distance: None,
            remaining: options.duration.map(|duration| duration + options.slide),
            options,
            running_since: None,
            timer: None,
        };
        toast.run(cx);
        toast
    }

    /// Slides the toast out. Does nothing if it is already leaving.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.leave(ToastDismissal::Requested, cx);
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
        // From here on, the pointer neither pauses nor resumes anything.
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
            cx.background_executor().timer(delay).await;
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
            .relative()
            .max_w_full()
            .occlude()
            .on_hover(cx.listener(|toast, hovered: &bool, _, cx| {
                if *hovered {
                    toast.pause(cx);
                } else {
                    toast.run(cx);
                }
            }))
            .child(self.content.clone())
            .with_animation(
                slide,
                Animation::new(self.options.slide),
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
        deferred(anchored().position(point(px(0.), px(0.))).child(layer))
            .with_priority(TOAST_PRIORITY)
            .into_any_element()
    }
}
