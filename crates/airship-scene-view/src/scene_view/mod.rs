//! One scene on screen: its state, and what it keeps between frames.

mod clock;
mod effects;
mod pager_gesture;
mod text_model;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use airship_layout::environment::{Environment, Extent};
use airship_layout::model::{AirshipLayout, NodeId};
use airship_layout::report::Resolution;
use airship_layout::scene::{SceneEffect, SceneEvent, SceneState};
use airship_ui::Scheme;
use gpui::{
    AnyElement, App, BackgroundExecutor, Context, FocusHandle, Focusable, IntoElement,
    MouseDownEvent, Render, ScrollHandle, Subscription, Task, Window, div,
};

use clock::Clock;
use effects::told;
pub(crate) use pager_gesture::{Press, Wheel};

use crate::check::can_display;
use crate::draw::{Controls, GridWidths, Hosted, LabelRuns, PagerMotion, Radial, RetainedImage};
use crate::event::SceneViewEvent;
use crate::presentation::{BannerMotion, exit_duration};
use crate::services::SceneServices;

/// How a scene starts.
#[derive(Debug, Clone)]
pub struct SceneOptions {
    /// Selectors, colours and text direction depend on it.
    pub environment: Environment,
    /// Decides the order of shuffled items. Something that stays the same when
    /// this message shows again to this user keeps the order too.
    pub seed: String,
    /// Whether light and dark follow the window. Turn it off if the app has a
    /// theme of its own, and use [`SceneView::set_environment`].
    pub follows_appearance: bool,
}

impl SceneOptions {
    /// The size and appearance of `window`, in English.
    pub fn new(seed: impl Into<String>, window: &Window) -> Self {
        let environment = Environment {
            window: extent(window.viewport_size()),
            dark_mode: is_dark(window),
            ..Environment::default()
        };
        Self {
            environment,
            seed: seed.into(),
            follows_appearance: true,
        }
    }
}

fn is_dark(window: &Window) -> bool {
    Scheme::from(window.appearance()) == Scheme::Dark
}

pub(crate) fn extent(size: gpui::Size<gpui::Pixels>) -> Extent {
    Extent {
        width: f32::from(size.width).into(),
        height: f32::from(size.height).into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Phase {
    /// No frame was drawn yet.
    Waiting,
    Shown {
        since: Instant,
    },
    Leaving {
        since: Instant,
    },
    Closed,
}

/// Draws a layout and runs it. See the crate documentation.
pub struct SceneView {
    pub(crate) state: SceneState,
    pub(crate) services: Rc<dyn SceneServices>,
    pub(crate) phase: Phase,
    /// An embedded scene can be on a part of the app that does not show.
    is_on_page: bool,
    pub(crate) focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    pub(crate) banner: BannerMotion,
    /// Whether a control or a pager keeps the press that is under way from the
    /// pager or the banner behind it.
    pub(crate) is_press_taken: bool,

    pub(crate) scrolls: HashMap<NodeId, ScrollHandle>,
    pub(crate) radials: HashMap<(NodeId, usize), Radial>,
    pub(crate) images: HashMap<(NodeId, usize), RetainedImage>,
    /// The media that the page waits for.
    pub(crate) held_media: HashSet<NodeId>,
    media_timeouts: HashMap<NodeId, Task<()>>,
    pub(crate) label_runs: LabelRuns,
    pub(crate) controls: Controls,
    pub(crate) hosted: HashMap<NodeId, Hosted>,
    pub(crate) grid_widths: GridWidths,
    pub(crate) pagers: HashMap<NodeId, PagerMotion>,
    /// Events that came up while drawing.
    pub(crate) later: Vec<SceneEvent>,

    clock: Clock,
    executor: BackgroundExecutor,
    /// Whether the last frame has a progress bar that moves with the time.
    pub(crate) draws_progress: bool,
    animation_end: Option<Task<()>>,
    departure: Option<Task<()>>,
    /// Whether the dismissal that is under way also ends the schedule.
    cancels_schedule: bool,
    jobs: HashMap<u64, Task<()>>,
    next_job: u64,
    _subscriptions: Vec<Subscription>,
}

impl SceneView {
    /// If the layout cannot be drawn, the view stays empty and says so with
    /// [`SceneViewEvent::NotDisplayable`]. Ask [`can_display`] first to know
    /// before a display is counted.
    pub fn new(
        layout: Arc<AirshipLayout>,
        options: SceneOptions,
        services: Rc<dyn SceneServices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut phase = Phase::Waiting;
        if let Err(reason) = can_display(&layout, &*services) {
            phase = Phase::Closed;
            cx.defer_in(window, move |_, _, cx| {
                cx.emit(SceneViewEvent::NotDisplayable(reason));
            });
        }
        let focus = cx.focus_handle();
        let mut subscriptions = vec![
            cx.on_focus_in(&focus, window, Self::sync_clock),
            cx.on_focus_out(&focus, window, |this, _, window, cx| {
                this.sync_clock(window, cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                let environment = this.state.environment().clone();
                this.set_environment(environment, window, cx);
            }),
            cx.observe_window_visibility(window, |this, _, window, cx| {
                this.sync_clock(window, cx);
            }),
            cx.on_focus_lost(window, Self::keep_focus),
            cx.on_release_in(window, |this, window, cx| {
                this.free_gradients(window);
                this.restore_focus(window, cx);
            }),
        ];
        if options.follows_appearance {
            subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
                let mut environment = this.state.environment().clone();
                environment.dark_mode = is_dark(window);
                this.set_environment(environment, window, cx);
            }));
        }
        Self {
            state: SceneState::new(layout, options.environment, options.seed),
            services,
            phase,
            is_on_page: true,
            focus,
            previous_focus: None,
            banner: BannerMotion::default(),
            is_press_taken: false,
            scrolls: HashMap::new(),
            radials: HashMap::new(),
            images: HashMap::new(),
            held_media: HashSet::new(),
            media_timeouts: HashMap::new(),
            label_runs: LabelRuns::default(),
            controls: Controls::default(),
            hosted: HashMap::new(),
            grid_widths: GridWidths::new(),
            pagers: HashMap::new(),
            later: Vec::new(),
            clock: Clock::default(),
            executor: cx.background_executor().clone(),
            draws_progress: false,
            animation_end: None,
            departure: None,
            cancels_schedule: false,
            jobs: HashMap::new(),
            next_job: 0,
            _subscriptions: subscriptions,
        }
    }

    pub fn state(&self) -> &SceneState {
        &self.state
    }

    /// Changes the theme, language, text size or direction while the scene
    /// shows. The size of the window is followed without this.
    pub fn set_environment(
        &mut self,
        mut environment: Environment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        environment.window = extent(window.viewport_size());
        environment.frame = environment.frame.or(self.state.environment().frame);
        if *self.state.environment() != environment {
            self.apply(SceneEvent::EnvironmentChanged(environment), window, cx);
        }
    }

    /// Closes the scene as if it closed itself: with its exit animation, its
    /// reports and [`SceneViewEvent::Dismissed`].
    pub fn dismiss(&mut self, resolution: Resolution, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(SceneEvent::DismissRequested(resolution), window, cx);
    }

    /// Tells an embedded scene whether the part of the app around it shows. Its
    /// clock stops while it does not.
    pub fn set_on_page(&mut self, is_on_page: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_on_page = is_on_page;
        self.sync_clock(window, cx);
    }

    /// Ends the scene without its exit animation, because its window closed or
    /// the app quits. Returns what a subscriber would have heard until then, the
    /// last reports and [`SceneViewEvent::Dismissed`], and emits nothing. A
    /// scene that has closed itself returns nothing.
    pub fn end(&mut self, cx: &mut Context<Self>) -> Vec<SceneViewEvent> {
        if self.phase == Phase::Closed {
            return Vec::new();
        }
        let mut effects = self.catch_up(cx.background_executor().now());
        for event in std::mem::take(&mut self.later) {
            effects.extend(self.state.apply(event));
        }
        effects.extend(self.state.apply(SceneEvent::Gone));
        self.phase = Phase::Closed;
        self.clock = Clock::default();
        self.departure = None;
        cx.notify();
        let mut events = Vec::new();
        for effect in effects {
            if let SceneEffect::Dismiss { cancel } = effect {
                self.cancels_schedule = cancel;
            }
            events.extend(told(effect));
        }
        events.push(SceneViewEvent::Dismissed {
            cancel: self.cancels_schedule,
        });
        events
    }

    /// Stops the clock of an embedded scene that the app keeps without a window. Call
    /// [`set_on_page`](Self::set_on_page) when another window shows it.
    pub fn window_closed(&mut self) {
        self.is_on_page = false;
        let untold = self.clock.stop(self.executor.now());
        // What follows from the time shows with the next frame.
        self.later.push(SceneEvent::Tick(untold));
    }

    pub(crate) fn take_press(&mut self, _: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_press_taken = true;
    }

    /// Applies the event after the next frame.
    pub(crate) fn apply_soon(&mut self, event: SceneEvent, cx: &mut Context<Self>) {
        self.later.push(event);
        cx.notify();
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Shown {
            since: cx.background_executor().now(),
        };
        self.previous_focus = window.focused(cx);
        self.meet_text_model(window, cx);
        let takes_focus = self.is_modal();
        cx.defer_in(window, move |this, window, cx| {
            cx.emit(SceneViewEvent::Displayed);
            this.apply(SceneEvent::Displayed, window, cx);
            this.sync_clock(window, cx);
            if takes_focus && !this.focus.contains_focused(window, cx) {
                window.focus(&this.focus, cx);
            }
        });
    }

    fn leave(&mut self, cancel: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Leaving {
            since: cx.background_executor().now(),
        };
        self.cancels_schedule = cancel;
        self.sync_clock(window, cx);
        self.jobs.clear();
        self.media_timeouts.clear();
        self.restore_focus(window, cx);
        let duration = if cx.reduce_motion() || !window.is_visible() {
            Duration::ZERO
        } else {
            exit_duration(&self.state)
        };
        if duration.is_zero() {
            self.close(cx);
            return;
        }
        self.departure = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            this.update(cx, |this, cx| this.close(cx)).ok();
        }));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        for event in self.end(cx) {
            cx.emit(event);
        }
    }

    /// Takes focus back when the focused control inside the scene disappears.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Shown { .. }) || !self.is_modal() {
            return;
        }
        let target = window.focus_lost_restore_target(cx);
        let target = target.filter(|target| self.focus.contains(target, window));
        window.focus(&target.unwrap_or_else(|| self.focus.clone()), cx);
    }

    fn restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if !self.is_modal() && !self.focus.contains_focused(window, cx) {
            return;
        }
        let is_elsewhere = window.focused(cx).is_some_and(|focused| {
            focused.is_rendered(window) && !self.focus.contains(&focused, window)
        });
        if let Some(previous) = self.previous_focus.take()
            && !is_elsewhere
        {
            if previous.is_rendered(window) {
                window.focus(&previous, cx);
            } else {
                // The scene is still drawn, and the app comes before it.
                window.focus(&self.focus, cx);
                window.focus_prev(cx);
            }
        }
    }
}

impl Focusable for SceneView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SceneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.phase == Phase::Closed {
            return div().into_any_element();
        }
        if self.phase == Phase::Waiting {
            self.show(window, cx);
        }
        self.draws_progress = false;
        let scene: AnyElement = self.present(window, cx);
        self.plan_tick(window, cx);
        let later = std::mem::take(&mut self.later);
        if !later.is_empty() {
            cx.defer_in(window, move |this, window, cx| {
                for event in later {
                    this.apply(event, window, cx);
                }
            });
        }
        scene
    }
}
