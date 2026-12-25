//! The clock of a scene. `SceneState` knows no time of its own.

use std::time::{Duration, Instant};

use airship_layout::model::NodeId;
use airship_layout::scene::{SceneEffect, SceneEvent};
use gpui::{Context, Task, Window};

use super::{Phase, SceneView};

/// How often a progress bar moves on.
const PROGRESS_STEP: Duration = Duration::from_millis(100);
/// How long a page waits for a picture or a video before it goes on without.
const MEDIA_TIMEOUT: Duration = Duration::from_secs(30);

/// Sleeps until time alone changes the scene, so that a scene that waits for
/// the user costs nothing.
#[derive(Default)]
pub(super) struct Clock {
    /// Up to when the state knows the time. `None` while the clock stands still.
    told: Option<Instant>,
    wakes_at: Option<Instant>,
    timer: Option<Task<()>>,
}

impl Clock {
    /// The time since the last call, which the state has yet to hear of.
    fn pass(&mut self, now: Instant) -> Duration {
        let Some(told) = &mut self.told else {
            return Duration::ZERO;
        };
        now.duration_since(std::mem::replace(told, now))
    }

    /// Lets the clock stand still, and returns what it still has to tell.
    pub fn stop(&mut self, now: Instant) -> Duration {
        std::mem::take(self).pass(now)
    }
}

impl SceneView {
    /// Starts or stops the clock. It stands still while nobody can see the
    /// scene, and while the user holds a banner or has the keyboard in it. The
    /// exit motion counts, as in the web SDK.
    pub(crate) fn sync_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_kept =
            || self.banner.is_kept() || self.is_banner() && self.focus.contains_focused(window, cx);
        let is_running = match self.phase {
            Phase::Shown { .. } => !is_kept(),
            Phase::Leaving { .. } => true,
            Phase::Waiting | Phase::Closed => false,
        };
        let runs = is_running && self.is_on_page && window.is_visible();
        let now = cx.background_executor().now();
        if runs {
            self.clock.told.get_or_insert(now);
            self.plan_tick(window, cx);
        } else if self.clock.told.is_some() {
            let effects = self.catch_up(now);
            self.clock = Clock::default();
            self.perform(effects, window, cx);
            cx.notify();
        }
    }

    pub(crate) fn apply(&mut self, event: SceneEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut effects = self.catch_up(cx.background_executor().now());
        match event {
            SceneEvent::MediaLoading(media) => self.limit_wait_for(media, window, cx),
            SceneEvent::MediaReady(media) => {
                self.media_timeouts.remove(&media);
            }
            _ => {}
        }
        effects.extend(self.state.apply(event));
        self.perform(effects, window, cx);
        self.plan_tick(window, cx);
        cx.notify();
    }

    fn limit_wait_for(&mut self, media: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let timeout = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(MEDIA_TIMEOUT).await;
            this.update_in(cx, |this, window, cx| {
                this.apply(SceneEvent::MediaReady(media), window, cx);
            })
            .ok();
        });
        self.media_timeouts.insert(media, timeout);
    }

    /// Tells the state about the time since it last heard of it.
    pub(super) fn catch_up(&mut self, now: Instant) -> Vec<SceneEffect> {
        let passed = self.clock.pass(now);
        if passed.is_zero() {
            return Vec::new();
        }
        self.state.apply(SceneEvent::Tick(passed))
    }

    pub(super) fn plan_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wakes_at = self.next_tick();
        if wakes_at == self.clock.wakes_at {
            return;
        }
        self.clock.wakes_at = wakes_at;
        self.clock.timer = wakes_at.map(|at| {
            let wait = at.duration_since(cx.background_executor().now());
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update_in(cx, |this, window, cx| {
                    this.clock.wakes_at = None;
                    this.apply(SceneEvent::Tick(Duration::ZERO), window, cx);
                })
                .ok();
            })
        });
    }

    fn next_tick(&self) -> Option<Instant> {
        let told = self.clock.told?;
        let mut wait = self.state.next_deadline()?;
        if self.draws_progress {
            wait = wait.min(PROGRESS_STEP);
        }
        told.checked_add(wait)
    }

    /// Draws again when an animation of this length is over, also if the window
    /// draws no frames in between.
    pub(crate) fn notify_after(&mut self, duration: Duration, cx: &mut Context<Self>) {
        self.animation_end = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        }));
    }
}
