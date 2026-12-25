//! Runs outcomes.

use std::time::Duration;

use super::SceneState;
use super::deadline::seconds;
use super::protocol::SceneEffect;
use super::tree::Scope;
use crate::model::{FormCommand, NodeId, Outcome, StateAction, ViewKind};
use crate::report::{Cause, Interaction, PageView, Report, Resolution};

/// What caused an outcome.
#[derive(Debug, Clone, Default)]
pub(super) struct Origin {
    pub scope: Scope,
    /// The field whose value `set_form_value` stores.
    pub field: Option<usize>,
    /// Identifier of the button that was tapped.
    pub button: Option<String>,
}

impl Origin {
    /// How a dismissal by this cause is reported.
    pub fn resolution(&self) -> Resolution {
        match &self.button {
            Some(identifier) => Resolution::ButtonClick {
                button_identifier: identifier.clone(),
            },
            None => Resolution::UserDismissed,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Work {
    pub step: Step,
    pub origin: Origin,
}

#[derive(Debug, Clone)]
pub(super) enum Step {
    Run(Outcome),
    Report(Report),
    /// The view of a page, once it is known whether the page completes its
    /// pager.
    ViewPage {
        pager: usize,
        view: PageView,
    },
}

/// A tap that waits for the validation of its form.
#[derive(Debug, Clone)]
pub(super) struct PendingTap {
    pub node: NodeId,
    outcomes: Vec<Outcome>,
}

impl PendingTap {
    fn needs_form(&self) -> bool {
        let is_form_step = |it: &Outcome| matches!(it, Outcome::Form { .. });
        self.outcomes.iter().any(is_form_step)
    }

    pub fn submits(&self) -> bool {
        self.outcomes.contains(&Outcome::Form {
            command: FormCommand::Submit,
        })
    }
}

impl SceneState {
    pub(super) fn origin(&self, node: NodeId) -> Origin {
        let node = self.nodes.get(&node);
        Origin {
            scope: node.map(|it| it.scope).unwrap_or_default(),
            field: node.and_then(|it| it.field),
            button: None,
        }
    }

    pub(super) fn enqueue(&mut self, outcomes: &[Outcome], origin: &Origin) {
        self.queue.extend(outcomes.iter().map(|outcome| Work {
            step: Step::Run(outcome.clone()),
            origin: origin.clone(),
        }));
    }

    /// Reports in line with the outcomes that already wait.
    pub(super) fn enqueue_report(&mut self, report: Report, origin: &Origin) {
        self.queue.push_back(Work {
            step: Step::Report(report),
            origin: origin.clone(),
        });
    }

    pub(super) fn run(&mut self, Work { step, origin }: Work) {
        let outcome = match step {
            Step::Run(outcome) => outcome,
            Step::Report(report) => {
                self.report(report, &origin);
                return;
            }
            Step::ViewPage { pager, view } => {
                self.report_page_view(pager, view, origin);
                return;
            }
        };
        // Actions listed after a dismissal still run. Nothing else has a
        // scene left to act on.
        if !self.is_open() && !matches!(outcome, Outcome::RunActions { .. }) {
            return;
        }
        match outcome {
            Outcome::RunActions { actions } => {
                let actions = actions.resolve(self.environment.platform);
                if !actions.is_empty() {
                    let context = self.layout_context(&origin);
                    self.effects
                        .push(SceneEffect::RunActions { actions, context });
                }
            }
            Outcome::Dismiss { cancel } => self.dismiss(origin.resolution(), cancel),
            Outcome::PagerPlayback { command } => {
                if let Some(pager) = origin.scope.pager {
                    self.pagers[pager].run_playback(command);
                }
            }
            Outcome::PagerJump { page } => {
                if let Some(pager) = origin.scope.pager {
                    self.jump_pager(pager, page);
                }
            }
            Outcome::PagerStep {
                direction,
                at_boundary,
            } => self.step_pager(direction, at_boundary, &origin),
            Outcome::MediaPlayback { command } => {
                if let Some(controller) = origin.scope.video {
                    self.videos.run_playback(controller, command);
                }
            }
            Outcome::MediaAudio { command } => {
                if let Some(controller) = origin.scope.video {
                    self.videos.run_audio(controller, command);
                }
            }
            Outcome::StateAction { action } => self.run_state_action(action, &origin),
            Outcome::AsyncView => {
                if let Some(view) = origin.scope.async_view {
                    self.reload_async_view(view);
                }
            }
            // Only a button can validate or submit, see `tap_button`.
            Outcome::Form { .. } => {}
        }
    }

    fn run_state_action(&mut self, action: StateAction, origin: &Origin) {
        let variables = origin.scope.variables;
        match action {
            StateAction::Clear => self.variables[variables].clear(),
            StateAction::Set {
                key,
                value,
                ttl_seconds,
            } => {
                let expires_at = self.expiry(ttl_seconds);
                self.variables[variables].set(&key, value, expires_at);
            }
            StateAction::SetFormValue { key, ttl_seconds } => {
                if let Some(field) = origin.field {
                    let value = self.fields[field].input.state_value();
                    let expires_at = self.expiry(ttl_seconds);
                    self.variables[variables].set(&key, value, expires_at);
                }
            }
        }
    }

    /// A lifetime of 0 is none, as on the web.
    fn expiry(&self, ttl_seconds: Option<f64>) -> Option<Duration> {
        let ttl = ttl_seconds.filter(|it| *it != 0.)?;
        Some(self.clock.saturating_add(seconds(ttl)))
    }

    /// Validates first when the outcomes ask for it, and stops there when the
    /// form is not valid.
    pub(super) fn tap_button(&mut self, node: NodeId, outcomes: Vec<Outcome>) {
        self.effects.push(SceneEffect::ClearFocus);
        let tap = PendingTap { node, outcomes };
        match self.origin(node).scope.form {
            Some(form) if tap.needs_form() => self.validate_for(form, tap),
            _ => self.finish_tap(tap),
        }
    }

    pub(super) fn finish_tap(&mut self, tap: PendingTap) {
        let (needs_form, submits) = (tap.needs_form(), tap.submits());
        let PendingTap { node, outcomes } = tap;
        let Some(view) = self.nodes.get(&node).map(|it| it.view.clone()) else {
            return;
        };
        let ViewKind::Button(button) = &view.kind else {
            return;
        };
        // A tap that waited for the check of its form is still a tap.
        self.cause = Cause::User;
        let origin = Origin {
            button: Some(button.identifier.clone()),
            ..self.origin(node)
        };
        if let Some(form) = origin.scope.form
            && submits
            && !self.is_submitted(form)
        {
            self.submit_form(form, &origin);
        }
        if self.layout.legacy.is_none() {
            let tapped = Report::ButtonTapped(Interaction {
                identifier: button.identifier.clone(),
                // Web SDK 2.25.2 leaves it out for a button that needs the form.
                reporting_metadata: button.reporting_metadata.clone().filter(|_| !needs_form),
            });
            self.report(tapped, &origin);
        }
        self.enqueue(&outcomes, &origin);
    }
}
