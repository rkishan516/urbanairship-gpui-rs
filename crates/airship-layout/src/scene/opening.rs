//! What triggers do before the scene is reported as displayed, as measured on
//! Web SDK 2.25.2.
//!
//! | trigger | turns a page | "next" that dismisses at the end | dismisses |
//! |---|---|---|---|
//! | matches first, stands before the pager | never | dismisses | after the display |
//! | matches first, stands around or after the pager | at once | dismisses | after the display |
//! | matches first, in a page | after the display | turns the page | after the display |
//! | set off by something else | after the display | turns the page | after the display |
//!
//! The first look is at the state before a controller gives it values. Those count as something else.

use super::outcome::{Origin, Step, Work};
use super::{SceneState, Trigger};
use crate::model::{AtBoundary, Outcome, PagerStep};

/// Lasts until the display is reported.
#[derive(Debug, Clone, Default)]
pub(super) struct Opening {
    /// The triggers looked at the state for the first time.
    has_begun: bool,
    after_display: Vec<Work>,
}

#[derive(Clone, Copy, PartialEq)]
enum PagerCommands {
    Dropped,
    AtOnce,
    AfterDisplay,
}

impl SceneState {
    /// Queues what the triggers do that fire together.
    pub(super) fn fire(&mut self, triggers: &[usize]) {
        for index in triggers {
            let trigger = &self.triggers[*index];
            let Some(it) = self.nodes.get(&trigger.node) else {
                continue;
            };
            let view = it.view.clone();
            let outcomes = &view.common.state_triggers[trigger.index].on_trigger;
            let origin = self.origin(trigger.node);
            if self.opening.is_some() {
                let commands = self.pager_commands_of(trigger, &origin);
                self.fire_at_open(outcomes, commands, &origin);
            } else {
                self.enqueue(outcomes, &origin);
            }
        }
    }

    /// No trigger has looked at the state yet.
    pub(super) fn is_first_look(&self) -> bool {
        self.opening.as_ref().is_some_and(|it| !it.has_begun)
    }

    /// The triggers have looked at the state for the first time.
    pub(super) fn begin_opening(&mut self) {
        if let Some(opening) = &mut self.opening {
            opening.has_begun = true;
        }
    }

    /// The display is reported. What waited for that comes now.
    pub(super) fn finish_opening(&mut self) {
        if let Some(opening) = self.opening.take() {
            self.queue.extend(opening.after_display);
        }
    }

    fn pager_commands_of(&self, trigger: &Trigger, origin: &Origin) -> PagerCommands {
        let Some(pager) = origin.scope.pager.filter(|_| self.is_first_look()) else {
            return PagerCommands::AfterDisplay;
        };
        let is_around = || {
            self.up_from(self.pagers[pager].node)
                .any(|it| it == trigger.node)
        };
        if origin.scope.page.is_some() {
            PagerCommands::AfterDisplay
        } else if trigger.precedes_pager && !is_around() {
            PagerCommands::Dropped
        } else {
            PagerCommands::AtOnce
        }
    }

    fn fire_at_open(&mut self, outcomes: &[Outcome], commands: PagerCommands, origin: &Origin) {
        for outcome in outcomes {
            let (outcome, waits) = match outcome {
                Outcome::Dismiss { .. } => (outcome.clone(), true),
                Outcome::PagerStep {
                    direction: PagerStep::Next,
                    at_boundary: AtBoundary::Dismiss,
                } if commands != PagerCommands::AfterDisplay => {
                    (Outcome::Dismiss { cancel: false }, true)
                }
                Outcome::PagerStep { .. }
                | Outcome::PagerJump { .. }
                | Outcome::PagerPlayback { .. } => match commands {
                    PagerCommands::Dropped => continue,
                    PagerCommands::AtOnce => (outcome.clone(), false),
                    PagerCommands::AfterDisplay => (outcome.clone(), true),
                },
                _ => (outcome.clone(), false),
            };
            let work = Work {
                step: Step::Run(outcome),
                origin: origin.clone(),
            };
            match &mut self.opening {
                Some(opening) if waits => opening.after_display.push(work),
                _ => self.queue.push_back(work),
            }
        }
    }
}
