use std::{cmp::Reverse, collections::BTreeMap, sync::Arc, time::Duration};

use airship_core::seams::RemoteDataInfo;
use serde::{Deserialize, Serialize};
use tokio::task::AbortHandle;

use crate::{
    display::PreparedMessage,
    embedded::Ticket,
    ledger::{ExecutionResult, Ledger, LedgerEvent, LedgerEventKind, LimitSubject},
    prepare::{Firing, Prepared},
    reporter::ReportInfo,
    schedule::Schedule,
    state::{Gate, ScheduleState, Transition},
    trigger::{Progress, SessionState, TriggerEvent},
};

/// The durable part of a schedule's life.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Record {
    pub state: ScheduleState,
    /// When it got into that state.
    pub changed_ms: i64,
    /// Set from the trigger to the end of the execution.
    pub firing: Option<Firing>,
    /// Set while a message is displayed.
    pub execution: Option<ReportInfo>,
    /// The user must not see it again, whatever a later listing says.
    pub is_cancelled: bool,
}

/// What is being done about a schedule right now. Lost, and started over, on restart.
pub(super) enum Stage {
    Rest,
    /// Preparation could not finish. It starts over at this time.
    Held {
        until_ms: i64,
    },
    Preparing {
        _work: Working,
    },
    /// Waits for its delay and its turn. The host refused it if `refused_until_ms` lies ahead.
    Ready {
        prepared: Prepared,
        refused_until_ms: i64,
    },
    /// Its turn has come, if the host and the server still agree.
    Confirming {
        prepared: Prepared,
        /// `refusals_forgotten` of the engine when the host was asked.
        asked_at: u64,
        _work: Working,
    },
    /// On top of the app, or running actions.
    Running {
        message: Option<PreparedMessage>,
        takes_turn: bool,
    },
    Embedded {
        message: PreparedMessage,
        was_in_view: bool,
    },
}

/// Whether it is offered to an embedded view that has not shown it.
pub(super) fn is_unseen(stage: &Stage) -> bool {
    matches!(
        stage,
        Stage::Embedded {
            was_in_view: false,
            ..
        }
    )
}

/// Stops the task when dropped.
pub(super) struct Working(pub AbortHandle);

impl Drop for Working {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) struct Entry {
    pub schedule: Arc<Schedule>,
    pub info: RemoteDataInfo,
    pub is_listed: bool,
    pub record: Record,
    pub progress: BTreeMap<String, Progress>,
    pub stage: Stage,
    /// Changes with the stage, so that a result which arrives late is recognised.
    pub run: u64,
    /// Preparations in a row that could not finish.
    pub failures: u32,
    /// The listing a preparation last found outdated.
    pub outdated: Option<RemoteDataInfo>,
}

impl Entry {
    pub fn new(schedule: Arc<Schedule>, info: RemoteDataInfo, now_ms: i64) -> Self {
        let record = Record {
            state: ScheduleState::Idle,
            changed_ms: now_ms,
            firing: None,
            execution: None,
            is_cancelled: false,
        };
        Self {
            schedule,
            info,
            is_listed: true,
            record,
            progress: BTreeMap::new(),
            stage: Stage::Rest,
            run: 0,
            failures: 0,
            outdated: None,
        }
    }

    /// Moves to the next state if `transition` applies, and drops the work under way.
    pub fn apply(&mut self, transition: Transition, ledger: &Ledger, now_ms: i64) -> bool {
        let gate = Gate {
            is_over: self.is_over(ledger, now_ms),
            has_interval: !self.schedule.interval.is_zero(),
        };
        let record = &mut self.record;
        let Some(next) = record.state.next(transition, gate) else {
            return false;
        };
        if next == record.state && transition == Transition::Update {
            return true;
        }
        if next != record.state {
            tracing::debug!(
                schedule = self.schedule.id,
                "{:?} moves {:?} to {next:?}",
                transition,
                record.state
            );
            record.state = next;
            record.changed_ms = now_ms;
        }
        if next != ScheduleState::Executing {
            record.execution = None;
        }
        if matches!(
            next,
            ScheduleState::Idle | ScheduleState::Paused | ScheduleState::Finished
        ) {
            record.firing = None;
            self.failures = 0;
        }
        self.enter(Stage::Rest);
        true
    }

    pub fn enter(&mut self, stage: Stage) {
        self.stage = stage;
        self.run += 1;
    }

    /// Whether the schedule may never run again as things are.
    pub fn is_over(&self, ledger: &Ledger, now_ms: i64) -> bool {
        self.record.is_cancelled
            || !self.is_listed
            || self.schedule.active.is_past(now_ms)
            || self.is_over_limit(ledger, &[])
    }

    /// Whether the limit is reached once the executions under way are counted too.
    pub fn is_over_limit(&self, ledger: &Ledger, under_way: &[LedgerEvent]) -> bool {
        let subject = LimitSubject {
            schedule_id: self.schedule.id.clone(),
            shared_ids: self.schedule.shared_ids.clone(),
            variant_audience_id: self.variant_id(),
        };
        ledger.is_over_limit(&self.schedule.limit, &subject, under_way)
    }

    /// What the execution under way will most likely add to the ledger.
    pub fn execution_under_way(&self, now_ms: i64) -> Option<LedgerEvent> {
        let is_under_way = matches!(
            self.stage,
            Stage::Confirming { .. } | Stage::Running { .. } | Stage::Embedded { .. }
        );
        let kind = LedgerEventKind::Execution {
            result: ExecutionResult::Succeeded,
            cancel: false,
        };
        is_under_way.then(|| self.ledger_event(kind, now_ms))
    }

    fn variant_id(&self) -> Option<String> {
        Some(self.schedule.variant.as_ref()?.id.clone())
    }

    pub fn ticket(&self) -> Ticket {
        Ticket {
            schedule_id: self.schedule.id.clone(),
            run: self.run,
        }
    }

    /// The order in which schedules get their turn.
    pub fn rank(&self) -> (i64, i64, Reverse<i64>) {
        let Schedule {
            priority,
            updated_ms,
            ..
        } = *self.schedule;
        (priority, self.fired_ms(), Reverse(updated_ms))
    }

    fn fired_ms(&self) -> i64 {
        self.record.firing.as_ref().map_or(0, |firing| firing.at_ms)
    }

    pub fn waited(&self, now_ms: i64) -> Duration {
        Duration::from_millis(u64::try_from(now_ms - self.fired_ms()).unwrap_or(0))
    }

    /// Shows `event`, which may have happened a while ago, to the triggers that count now.
    /// Returns whether any count moved.
    pub fn observe(
        &mut self,
        event: &TriggerEvent,
        happened_ms: i64,
        session: &SessionState,
        ledger: &Ledger,
        now_ms: i64,
    ) -> bool {
        if event.reporting_schedule() == Some(&self.schedule.id) {
            return false;
        }
        let schedule = self.schedule.clone();
        let is_waiting = match self.record.state {
            ScheduleState::Idle if schedule.active.contains(now_ms) => false,
            ScheduleState::Triggered | ScheduleState::Prepared => true,
            _ => return false,
        };
        let triggers = if is_waiting {
            &schedule.delay.cancellation_triggers
        } else {
            &schedule.triggers
        };
        let mut has_moved = false;
        let mut fired = None;
        for trigger in triggers {
            let progress = self.progress.entry(trigger.id.clone()).or_default();
            let before = progress.clone();
            if trigger.advance(event, progress) && fired.is_none() {
                fired = Some(trigger);
            }
            has_moved |= fired.is_some() || *progress != before;
        }
        let Some(trigger) = fired else {
            return has_moved;
        };
        if is_waiting {
            self.apply(Transition::CancelDelay, ledger, now_ms);
            return true;
        }
        self.apply(Transition::Trigger, ledger, now_ms);
        if self.record.state == ScheduleState::Triggered {
            self.record.firing = Some(Firing::new(trigger, event, happened_ms));
            for trigger in &schedule.delay.cancellation_triggers {
                let progress = trigger.progress_from(session);
                self.progress.insert(trigger.id.clone(), progress);
            }
            ledger.record(self.ledger_event(LedgerEventKind::Triggered, happened_ms));
        }
        true
    }

    pub fn record_execution(
        &self,
        ledger: &Ledger,
        result: ExecutionResult,
        cancel: bool,
        now_ms: i64,
    ) {
        let kind = LedgerEventKind::Execution { result, cancel };
        let firing = self.record.firing.as_ref();
        ledger.record(LedgerEvent {
            session_id: firing.map(|firing| firing.session_id.clone()),
            ..self.ledger_event(kind, now_ms)
        });
    }

    /// Catches up with an `execution` that is in the ledger although the schedule missed it.
    pub fn conclude(&mut self, execution: &LedgerEventKind, ledger: &Ledger, now_ms: i64) {
        let is_final = matches!(execution, LedgerEventKind::Execution { cancel: true, .. });
        self.record.is_cancelled |= is_final;
        let transition = match self.record.state {
            _ if is_final => Transition::Cancel,
            ScheduleState::Executing => Transition::Complete,
            _ => Transition::Skip,
        };
        self.apply(transition, ledger, now_ms);
    }

    fn ledger_event(&self, kind: LedgerEventKind, now_ms: i64) -> LedgerEvent {
        let firing = self.record.firing.as_ref();
        LedgerEvent {
            schedule_id: self.schedule.id.clone(),
            shared_ids: self.schedule.shared_ids.clone(),
            trigger_id: firing.map(|firing| firing.trigger_id.clone()),
            session_id: None,
            variant_audience_id: self.variant_id(),
            timestamp_ms: now_ms,
            count: None,
            kind,
        }
    }

    /// Drops the counts of triggers the definition no longer has.
    pub fn prune_progress(&mut self) {
        let schedule = self.schedule.clone();
        let triggers = || {
            let cancelling = &schedule.delay.cancellation_triggers;
            schedule.triggers.iter().chain(cancelling)
        };
        self.progress
            .retain(|id, _| triggers().any(|trigger| trigger.id == *id));
        for trigger in triggers() {
            if let Some(progress) = self.progress.get_mut(&trigger.id) {
                trigger.prune(progress);
            }
        }
    }
}
