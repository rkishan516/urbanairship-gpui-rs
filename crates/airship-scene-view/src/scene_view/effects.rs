//! Carries out what `SceneState` asks for.

use std::future::Future;
use std::time::Duration;

use airship_layout::report::Report;
use airship_layout::scene::{AsyncViewError, InputVerdict, SceneEffect, SceneEvent};
use futures::future::{Either, select};
use futures::pin_mut;
use gpui::{AsyncApp, Context, WeakEntity, Window};

use super::clock::Clock;
use super::{Phase, SceneView, app_focus};
use crate::event::SceneViewEvent;

/// How long the host may take for an answer.
const TIMEOUT: Duration = Duration::from_secs(60);

/// What the host hears of the effect, unless the effect is up to the view.
pub(super) fn told(effect: SceneEffect) -> Option<SceneViewEvent> {
    Some(match effect {
        SceneEffect::Report { report, context } => SceneViewEvent::Report { report, context },
        SceneEffect::RunActions { actions, context } => {
            SceneViewEvent::RunActions { actions, context }
        }
        SceneEffect::SetAttributes(changes) => SceneViewEvent::SetAttributes(changes),
        SceneEffect::RegisterChannels(channels) => SceneViewEvent::RegisterChannels(channels),
        SceneEffect::OpenUrl(url) => SceneViewEvent::OpenUrl(url),
        SceneEffect::Dismiss { .. }
        | SceneEffect::ClearFocus
        | SceneEffect::ValidateInput { .. }
        | SceneEffect::InferFromText { .. }
        | SceneEffect::LoadAsyncView { .. } => return None,
    })
}

/// What the host still hears when the scene breaks: what led there, but nothing of the page that
/// would have come, and not that the scene ended.
fn told_before_the_break(effects: Vec<SceneEffect>) -> impl Iterator<Item = SceneViewEvent> {
    let mut is_next_page = false;
    let led_there = effects.into_iter().take_while(move |effect| {
        let SceneEffect::Report { report, .. } = effect else {
            return true;
        };
        is_next_page |= matches!(report, Report::PageViewed(_));
        !(is_next_page && matches!(report, Report::PageActionRun(_)))
    });
    led_there.filter_map(told).filter(|event| {
        let SceneViewEvent::Report { report, .. } = event else {
            return true;
        };
        !matches!(
            report,
            Report::PageViewed(_)
                | Report::PagerCompleted(_)
                | Report::PagerSummary { .. }
                | Report::Resolved { .. }
        )
    })
}

impl SceneView {
    pub(super) fn perform(
        &mut self,
        effects: Vec<SceneEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.phase, Phase::Leaving { .. } | Phase::Closed) && self.state.is_broken() {
            self.break_off(effects, window, cx);
            return;
        }
        let mut dismissal = None;
        for effect in effects {
            match effect {
                SceneEffect::ClearFocus => {
                    // It is meant for the caret and the keyboard of a phone. A
                    // button that is pressed by key has to keep its focus.
                    if self.controls.is_typing(window, cx) {
                        window.focus(&self.focus, cx);
                    }
                }
                SceneEffect::ValidateInput { request, input } => {
                    let verdict = self.services.validate_input(input);
                    let timeout = cx.background_executor().timer(TIMEOUT);
                    let answer = async move {
                        pin_mut!(timeout);
                        let verdict = match select(verdict, timeout).await {
                            Either::Left((verdict, _)) => verdict,
                            Either::Right(_) => InputVerdict::Unavailable,
                        };
                        SceneEvent::InputValidated { request, verdict }
                    };
                    self.wait_for(answer, cx);
                }
                SceneEffect::LoadAsyncView {
                    controller,
                    url,
                    auth,
                } => {
                    let content = self.services.load_async_view(url, auth);
                    let timeout = cx.background_executor().timer(TIMEOUT);
                    let answer = async move {
                        pin_mut!(timeout);
                        let content = match select(content, timeout).await {
                            Either::Left((content, _)) => content,
                            Either::Right(_) => Err(AsyncViewError::Timeout),
                        };
                        match content {
                            Ok(content) => SceneEvent::AsyncViewLoaded {
                                controller,
                                content,
                            },
                            Err(error) => SceneEvent::AsyncViewFailed { controller, error },
                        }
                    };
                    self.wait_for(answer, cx);
                }
                SceneEffect::Dismiss { cancel } => dismissal = Some(cancel),
                SceneEffect::InferFromText {
                    request,
                    text,
                    inference,
                } => {
                    let answer = self.infer_from_text(request, text, inference, cx);
                    self.wait_for(answer, cx);
                }
                effect => {
                    if let Some(event) = told(effect) {
                        cx.emit(event);
                    }
                }
            }
        }
        if let Some(cancel) = dismissal {
            self.leave(cancel, window, cx);
        }
    }

    /// Takes the scene away at once, as the Web SDK does when it cannot build a view.
    fn break_off(
        &mut self,
        effects: Vec<SceneEffect>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.phase = Phase::Closed;
        self.clock = Clock::default();
        self.pager_presses.clear();
        self.later.clear();
        self.jobs.clear();
        self.media_timeouts.clear();
        app_focus::close(&self.focus, self.window.window_id(), cx);
        self.restore_focus(window, cx);
        for event in told_before_the_break(effects) {
            cx.emit(event);
        }
        cx.emit(SceneViewEvent::Dismissed { cancel: false });
        cx.notify();
    }

    /// Feeds the event to the scene once it is there, unless the scene is gone.
    fn wait_for(
        &mut self,
        event: impl Future<Output = SceneEvent> + 'static,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_job;
        self.next_job += 1;
        let job = cx.spawn(async move |this, cx| {
            let event = event.await;
            this.update(cx, |this, _| this.jobs.remove(&id)).ok();
            Self::arrive(&this, event, cx);
        });
        self.jobs.insert(id, job);
    }

    /// Applies what the scene waited for. A scene that the app keeps between two windows hears
    /// of it in the next one.
    pub(super) fn arrive(this: &WeakEntity<Self>, event: SceneEvent, cx: &mut AsyncApp) {
        let mut event = Some(event);
        Self::in_window(this, cx, |this, window, cx| {
            if let Some(event) = event.take() {
                this.apply(event, window, cx);
            }
        })
        .ok();
        if let Some(event) = event {
            this.update(cx, |this, cx| this.apply_soon(event, cx)).ok();
        }
    }
}
