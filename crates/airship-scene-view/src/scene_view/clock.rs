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
    /// scene. A banner that the user points at, drags or has the keyboard in goes
    /// on, and the exit motion counts, both as in the web SDK.
    pub(crate) fn sync_clock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_there = matches!(self.phase, Phase::Shown { .. } | Phase::Leaving { .. });
        let runs = is_there && self.is_on_page && window.is_visible();
        let now = cx.background_executor().now();
        if runs {
            self.clock.told.get_or_insert(now);
            self.plan_tick(cx);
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
            SceneEvent::MediaLoading(media) => self.limit_wait_for(media, cx),
            SceneEvent::MediaReady(media) => {
                self.media_timeouts.remove(&media);
            }
            _ => {}
        }
        effects.extend(self.state.apply(event));
        self.follow_state(effects, window, cx);
    }

    /// Applies what one release or its loss is to several pagers, the inner ones first. In the Web
    /// SDK all of them act on it, also when one closes the scene. A closed [`SceneState`] takes no
    /// more events, so the first that closes it comes last, and the others that do go to a copy.
    pub(super) fn apply_together(
        &mut self,
        events: Vec<SceneEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if events.is_empty() {
            return;
        }
        let mut effects = self.catch_up(cx.background_executor().now());
        let is_dismissal = |it: &SceneEffect| matches!(it, SceneEffect::Dismiss { .. });
        let closes = |event: &SceneEvent| {
            let mut copy = self.state.clone();
            copy.apply(event.clone()).iter().any(is_dismissal)
        };
        let closing: Vec<_> = events.iter().map(closes).collect();
        let closer = closing.iter().position(|it| *it);
        let mut parts = vec![Vec::new(); events.len()];
        for (index, event) in events.iter().enumerate() {
            if !closing[index] {
                parts[index] = self.state.apply(event.clone());
            }
        }
        for (index, event) in events.iter().enumerate() {
            if closing[index] && closer != Some(index) {
                parts[index] = self.state.clone().apply(event.clone());
                parts[index].retain(|it| !is_dismissal(it));
            }
        }
        if let Some(index) = closer {
            parts[index] = self.state.apply(events[index].clone());
        }
        effects.extend(parts.into_iter().flatten());
        self.follow_state(effects, window, cx);
    }

    /// Carries out `effects` after the state has changed.
    pub(super) fn follow_state(
        &mut self,
        effects: Vec<SceneEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.perform(effects, window, cx);
        self.end_lost_presses(window, cx);
        self.plan_tick(cx);
        cx.notify();
    }

    fn limit_wait_for(&mut self, media: NodeId, cx: &mut Context<Self>) {
        let timeout = Self::after(MEDIA_TIMEOUT, cx, move |this, cx| {
            Self::arrive(this, SceneEvent::MediaReady(media), cx);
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

    pub(super) fn plan_tick(&mut self, cx: &mut Context<Self>) {
        let wakes_at = self.next_tick();
        if wakes_at == self.clock.wakes_at {
            return;
        }
        self.clock.wakes_at = wakes_at;
        self.clock.timer = wakes_at.map(|at| {
            let wait = at.duration_since(cx.background_executor().now());
            Self::after(wait, cx, |this, cx| {
                this.update(cx, |this, _| this.clock.wakes_at = None).ok();
                // Fails while no window draws the scene. The next one that does plans again.
                Self::in_window(this, cx, |this, window, cx| {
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
