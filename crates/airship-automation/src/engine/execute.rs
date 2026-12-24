//! Runs what came through every check, and settles the outcome.

use std::sync::Arc;

use super::{
    Engine, News,
    entry::{Stage, is_unseen},
    store,
    turn::takes_turn,
};
use crate::{
    display::{DisplayOutcome, MessageDetails, PreparedMessage, Renderer, Settings},
    embedded::{EmbeddedCall, EmbeddedCallKind, Ticket},
    ledger::ExecutionResult,
    limits::Allowance,
    message::{DisplayType, resolve_actions},
    prepare::{Group, Prepared, Runnable},
    reporter::{InAppReporter, Withheld},
    state::Transition,
};

/// What the display delegate hears about.
#[derive(Clone, Copy)]
enum Hook {
    WillDisplay,
    FinishedDisplay,
}

impl Engine {
    pub(super) fn execute(&mut self, id: &str, prepared: Prepared) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        match prepared.group {
            Group::VariantControl => {
                let (result, reason) = (ExecutionResult::VariantControl, Withheld::VariantControl);
                return self.withhold(id, &prepared, result, reason);
            }
            Group::VariantMiss => {
                let (result, reason) = (ExecutionResult::VariantMiss, Withheld::VariantMiss);
                return self.withhold(id, &prepared, result, reason);
            }
            Group::Treatment | Group::Holdout => {}
        }
        let Some(firing) = &mut entry.record.firing else {
            // Only a damaged store gets here.
            return self.apply(id, Transition::Skip);
        };
        let uncharged = firing.uncharged(&entry.schedule);
        match self.limits.charge(&uncharged, &firing.session_id) {
            Allowance::Allowed => firing.charged.extend(uncharged),
            Allowance::Exceeded => return self.apply(id, Transition::Skip),
            // Preparation finds the same and asks for a new listing.
            Allowance::Unknown => return self.apply(id, Transition::Invalidate),
        }
        if prepared.group == Group::Holdout {
            return self.withhold(id, &prepared, ExecutionResult::Holdout, Withheld::Control);
        }

        let takes_turn = takes_turn(&prepared);
        self.apply(id, Transition::Execute);
        let renderer = self.renderer.clone();
        let message = match prepared.content {
            Runnable::Message(message) => message,
            Runnable::Actions(actions) => {
                let work = async move {
                    renderer.run_actions(actions).await;
                    DisplayOutcome::Finished
                };
                return self.run(id, None, takes_turn, work);
            }
        };
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        entry.record.execution = Some(prepared.report.clone());
        let prepared = PreparedMessage {
            details: MessageDetails::new(&entry.schedule, &message),
            priority: entry.schedule.priority,
            message,
            reporter: InAppReporter::new(
                self.core.clone(),
                prepared.report,
                self.history.clone(),
                self.outbox.clone(),
            ),
        };
        if let Some(embedded_id) = prepared.message.embedded_id() {
            let embedded_id = embedded_id.to_owned();
            entry.enter(Stage::Embedded {
                message: prepared.clone(),
                was_in_view: false,
            });
            let ticket = entry.ticket();
            self.board.add(&embedded_id, ticket, prepared);
        } else {
            self.call_hook(Hook::WillDisplay, prepared.details.clone());
            let work = show(renderer, self.controls.get(), prepared.clone());
            self.run(id, Some(prepared), takes_turn, work);
        }
    }

    /// Counts and reports the execution without showing anything.
    fn withhold(
        &mut self,
        id: &str,
        prepared: &Prepared,
        result: ExecutionResult,
        reason: Withheld,
    ) {
        self.apply(id, Transition::Execute);
        prepared.report.withheld(&self.outbox, reason);
        if let Some(entry) = self.entries.get(id) {
            entry.record_execution(&self.ledger, result, false, self.core.clock.now_ms());
        }
        self.apply(id, Transition::Complete);
    }

    fn run(
        &mut self,
        id: &str,
        message: Option<PreparedMessage>,
        takes_turn: bool,
        work: impl Future<Output = DisplayOutcome> + Send + 'static,
    ) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        entry.enter(Stage::Running {
            message,
            takes_turn,
        });
        let ticket = entry.ticket();
        // First, so that an execution cut short by a crash is known as such.
        store::save(&self.core, &self.entries, &mut self.dirty);
        let otherwise = News::Ended(DisplayOutcome::NotDisplayable(
            "the display panicked".into(),
        ));
        self.spawn(ticket, otherwise, async move { News::Ended(work.await) });
    }

    pub(super) fn on_ended(&mut self, id: &str, outcome: DisplayOutcome) {
        let now_ms = self.core.clock.now_ms();
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let (message, takes_turn) = match std::mem::replace(&mut entry.stage, Stage::Rest) {
            Stage::Embedded { message, .. } => (Some(message), false),
            Stage::Running {
                message,
                takes_turn,
            } => (message, takes_turn),
            _ => return,
        };
        self.dirty.records = true;
        let was_shown = !matches!(outcome, DisplayOutcome::NotDisplayable(_));
        match outcome {
            DisplayOutcome::Finished => {
                entry.record_execution(&self.ledger, ExecutionResult::Succeeded, false, now_ms);
                entry.apply(Transition::Complete, &self.ledger, now_ms);
            }
            DisplayOutcome::Cancelled => {
                entry.record_execution(&self.ledger, ExecutionResult::Succeeded, true, now_ms);
                entry.record.is_cancelled = true;
                entry.apply(Transition::Cancel, &self.ledger, now_ms);
            }
            DisplayOutcome::NotDisplayable(reason) => {
                tracing::warn!(schedule = id, reason, "a message could not be displayed");
                entry.apply(Transition::Cancel, &self.ledger, now_ms);
            }
        }
        if was_shown && takes_turn {
            self.last_display_ended_ms = Some(now_ms);
        }
        if let Some(message) = message {
            if let Some(actions) = message.message.actions.as_ref().filter(|_| was_shown) {
                let actions = resolve_actions(actions);
                let renderer = self.renderer.clone();
                self.spawn_aside(async move { renderer.run_actions(actions).await });
            }
            self.call_hook(Hook::FinishedDisplay, message.details);
        }
        self.forget_refusals();
    }

    pub(super) fn on_embedded_call(&mut self, call: EmbeddedCall) {
        let EmbeddedCall { ticket, kind } = call;
        let id = &ticket.schedule_id;
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        if entry.ticket() != ticket {
            return;
        }
        let Stage::Embedded {
            message,
            was_in_view,
        } = &mut entry.stage
        else {
            return;
        };
        let embedded_id = message.message.embedded_id().unwrap_or_default().to_owned();
        let details = message.details.clone();
        let is_first_view = !std::mem::replace(was_in_view, true);
        match kind {
            EmbeddedCallKind::Displayed => {
                self.board.hold_in_view(&embedded_id, &ticket);
                if is_first_view {
                    self.call_hook(Hook::WillDisplay, details);
                }
            }
            EmbeddedCallKind::Dismissed(outcome) => {
                self.board.remove(&embedded_id, &ticket);
                self.on_ended(id, outcome);
            }
        }
    }

    /// Takes an embedded message back to prepare it again, or for good if its schedule is over.
    pub(super) fn withdraw(&mut self, id: &str) {
        let Some(entry) = self.entries.get(id) else {
            return;
        };
        if let Stage::Embedded { message, .. } = &entry.stage {
            let embedded_id = message.message.embedded_id().unwrap_or_default();
            self.board.remove(embedded_id, &entry.ticket());
            self.apply(id, Transition::Retry);
        }
    }

    pub(super) fn withdraw_unseen(&mut self, id: &str) {
        let entry = self.entries.get(id);
        if entry.is_some_and(|entry| is_unseen(&entry.stage)) {
            self.withdraw(id);
        }
    }

    /// Lets the host know, without waiting for it.
    fn call_hook(&self, hook: Hook, message: MessageDetails) {
        let Some(delegate) = self.controls.get().delegate else {
            return;
        };
        let call = async move {
            match hook {
                Hook::WillDisplay => delegate.will_display(&message).await,
                Hook::FinishedDisplay => delegate.finished_display(&message).await,
            }
        };
        let _ = self.hooks.send(Box::pin(call));
    }

    /// Runs `work` without waiting for it.
    pub(super) fn spawn_aside(&mut self, work: impl Future<Output = ()> + Send + 'static) {
        let nobody = Ticket {
            schedule_id: String::new(),
            run: 0,
        };
        self.spawn(nobody, News::Nothing, async move {
            work.await;
            News::Nothing
        });
    }
}

async fn show(
    renderer: Arc<dyn Renderer>,
    settings: Settings,
    message: PreparedMessage,
) -> DisplayOutcome {
    if message.message.display_type != DisplayType::Custom {
        renderer.display(message).await
    } else if let Some(custom) = settings.custom {
        custom.display(message).await
    } else {
        DisplayOutcome::NotDisplayable("there is no custom message delegate".into())
    }
}
