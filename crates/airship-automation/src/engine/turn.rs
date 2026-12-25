//! Moves every schedule as far as it can go now, and notes when to look again.

use std::{collections::HashMap, time::Duration};

use super::{
    Confirmation, Engine, HOST_PATIENCE, News,
    entry::{Entry, Stage, Working, is_unseen},
};
use crate::{
    delay::Wait,
    display::MessageDetails,
    ledger::ExecutionResult,
    prepare::{Group, Job, Preparation, Prepared, Runnable},
    schedule::MissBehavior,
    state::{ScheduleState, Transition},
    trigger::{SessionState, TriggerEvent},
};

/// How many schedules of one queue prepare at once.
const PREPARATIONS_PER_QUEUE: usize = 3;
const FIRST_RETRY: Duration = Duration::from_secs(15);
const LAST_RETRY: Duration = Duration::from_secs(5 * 60);
/// How long until the host is asked again about a message it refused.
const REFUSAL: Duration = Duration::from_secs(15);

impl Engine {
    pub(super) fn turn(&mut self) {
        self.wake_ms = None;
        if !self.is_enabled {
            return;
        }
        let now_ms = self.core.clock.now_ms();
        let back_ms = std::mem::replace(&mut self.latest_ms, now_ms) - now_ms;
        if back_ms > 0 {
            self.clamp_times(now_ms);
            self.shift_waits(back_ms);
        }
        if self.session.session_id.is_some()
            && let Some(again_ms) = self.sessions.stay(now_ms)
        {
            self.wake_at(again_ms);
        }
        self.withdraw_from_former_contact();
        self.pass_time();
        if self.session != SessionState::default() {
            // For schedules that were not there yet, or not active, when the session began.
            let state = TriggerEvent::State(self.session.clone());
            self.observe_with_all(&state, self.core.clock.now_ms());
        }
        self.start_preparing();
        self.start_confirming();
    }

    /// Keeps what waits for a point in time from waiting longer once the clock is set back.
    fn shift_waits(&mut self, back_ms: i64) {
        for entry in self.entries.values_mut() {
            if let Stage::Held { until_ms: at_ms }
            | Stage::Ready {
                refused_until_ms: at_ms,
                ..
            } = &mut entry.stage
            {
                *at_ms = at_ms.saturating_sub(back_ms);
            }
        }
    }

    /// Ends schedules that expired and intervals that passed.
    fn pass_time(&mut self) {
        let now_ms = self.core.clock.now_ms();
        let mut due = Vec::new();
        let mut expired = Vec::new();
        for (id, entry) in &mut self.entries {
            let active = entry.schedule.active;
            match entry.record.state {
                ScheduleState::Finished => continue,
                ScheduleState::Executing if !is_unseen(&entry.stage) => continue,
                ScheduleState::Paused => {
                    let interval_ms = millis(entry.schedule.interval);
                    let resumes_ms = entry.record.changed_ms.saturating_add(interval_ms);
                    if resumes_ms <= now_ms {
                        entry.apply(Transition::Resume, &self.ledger, now_ms);
                        self.dirty.records = true;
                    } else {
                        due.push(resumes_ms);
                    }
                }
                _ => {}
            }
            if active.is_past(now_ms) {
                expired.push(id.clone());
            }
            due.extend([active.start_ms, active.end_ms].into_iter().flatten());
        }
        for id in expired {
            self.apply(&id, Transition::Stop);
            self.withdraw_unseen(&id);
        }
        for at_ms in due.into_iter().filter(|at_ms| *at_ms > now_ms) {
            self.wake_at(at_ms);
        }
    }

    fn start_preparing(&mut self) {
        let now_ms = self.core.clock.now_ms();
        let mut working = HashMap::<String, usize>::new();
        for entry in self.entries.values() {
            if matches!(entry.stage, Stage::Preparing { .. }) {
                *working.entry(entry.schedule.queue.clone()).or_default() += 1;
            }
        }
        for id in self.ranked(ScheduleState::Triggered) {
            let entry = &self.entries[&id];
            let starts_ms = match entry.stage {
                Stage::Rest => now_ms,
                Stage::Held { until_ms } => until_ms,
                _ => continue,
            };
            let starts_ms = starts_ms.max(entry.schedule.active.start_ms.unwrap_or(now_ms));
            if starts_ms > now_ms {
                self.wake_at(starts_ms);
                continue;
            }
            let delay = &entry.schedule.delay;
            if let Some(wait) = delay.until_preparation(entry.waited(now_ms), now_ms) {
                self.wake_at(now_ms.saturating_add(millis(wait)));
                continue;
            }
            if entry.is_over(&self.ledger, now_ms) {
                self.apply(&id, Transition::Stop);
                continue;
            }
            let working = working.entry(entry.schedule.queue.clone()).or_default();
            if *working < PREPARATIONS_PER_QUEUE {
                *working += 1;
                self.prepare(&id);
            }
        }
    }

    fn prepare(&mut self, id: &str) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let Some(firing) = entry.record.firing.clone() else {
            // Only a damaged store gets here.
            return self.apply(id, Transition::Skip);
        };
        let job = Job {
            schedule: entry.schedule.clone(),
            info: entry.info.clone(),
            firing,
            is_known_outdated: entry.outdated.as_ref() == Some(&entry.info),
            experiments: self.experiments.clone(),
            additional_check: self.additional_check.clone(),
        };
        entry.enter(Stage::Rest);
        let ticket = entry.ticket();
        let preparer = self.preparer.clone();
        let otherwise = News::Prepared {
            contact: None,
            preparation: Preparation::Held(None),
        };
        let work = self.spawn(ticket, otherwise, async move {
            let (contact, preparation) = preparer.prepare(job).await;
            News::Prepared {
                contact,
                preparation,
            }
        });
        if let Some(entry) = self.entries.get_mut(id) {
            entry.stage = Stage::Preparing {
                _work: Working(work),
            };
        }
    }

    /// The answer is about a contact who left meanwhile, so it says nothing.
    pub(super) fn prepare_for_next_contact(&mut self, id: &str) {
        let now_ms = self.core.clock.now_ms();
        if let Some(entry) = self.entries.get_mut(id) {
            let is_first_time = entry.failures == 0;
            hold(entry, is_first_time.then_some(Duration::ZERO), now_ms);
        }
    }

    pub(super) fn on_prepared(&mut self, id: &str, preparation: Preparation) {
        let now_ms = self.core.clock.now_ms();
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        self.dirty.records = true;
        match preparation {
            Preparation::Ready(prepared) => {
                entry.failures = 0;
                entry.apply(Transition::Prepare, &self.ledger, now_ms);
                if entry.record.state == ScheduleState::Prepared {
                    entry.enter(Stage::Ready {
                        prepared: *prepared,
                        refused_until_ms: 0,
                    });
                }
            }
            Preparation::Skipped | Preparation::Missed(MissBehavior::Skip) => {
                entry.apply(Transition::Skip, &self.ledger, now_ms);
            }
            Preparation::Missed(MissBehavior::Penalize) => {
                entry.record_execution(&self.ledger, ExecutionResult::AudienceMiss, false, now_ms);
                entry.apply(Transition::Skip, &self.ledger, now_ms);
            }
            Preparation::Missed(MissBehavior::Cancel) => {
                entry.record_execution(&self.ledger, ExecutionResult::AudienceMiss, true, now_ms);
                entry.record.is_cancelled = true;
                entry.apply(Transition::Cancel, &self.ledger, now_ms);
            }
            Preparation::Outdated => {
                entry.outdated = Some(entry.info.clone());
                hold(entry, None, now_ms);
            }
            Preparation::Held(after) => hold(entry, after, now_ms),
        }
    }

    /// Picks what runs next.
    fn start_confirming(&mut self) {
        let now_ms = self.core.clock.now_ms();
        for id in self.ranked(ScheduleState::Prepared) {
            let entry = &self.entries[&id];
            let Stage::Ready {
                prepared,
                refused_until_ms,
            } = &entry.stage
            else {
                continue;
            };
            let opens_ms = if *refused_until_ms > now_ms {
                Some(*refused_until_ms)
            } else if self.must_wait(entry, prepared)
                || takes_turn(prepared) && self.is_turn_taken(entry)
            {
                None
            } else {
                let turn_ms = self
                    .next_turn_ms()
                    .filter(|_| takes_turn(prepared))
                    .unwrap_or(now_ms);
                self.delay_ends_ms(entry, now_ms)
                    .map(|ends_ms| ends_ms.max(turn_ms))
            };
            match opens_ms {
                None => {}
                Some(opens_ms) if opens_ms > now_ms => self.wake_at(opens_ms),
                Some(_) if entry.is_over(&self.ledger, now_ms) => {
                    self.apply(&id, Transition::Stop);
                }
                Some(_) => self.confirm(&id),
            }
        }
    }

    /// Whether something other than time and other messages keeps this one back.
    fn must_wait(&self, entry: &Entry, prepared: &Prepared) -> bool {
        let is_paused = match &prepared.content {
            Runnable::Message(message) if message.embedded_id().is_none() => {
                self.controls.get().holds_messages
            }
            _ => false,
        };
        is_paused || entry.schedule.limit.counts_shared && self.may_reach_limit(entry)
    }

    /// Whether related schedules may use the shared limit up before this one gets to run.
    fn may_reach_limit(&self, entry: &Entry) -> bool {
        let now_ms = self.core.clock.now_ms();
        let under_way: Vec<_> = self
            .entries
            .values()
            .filter_map(|other| other.execution_under_way(now_ms))
            .collect();
        !under_way.is_empty() && entry.is_over_limit(&self.ledger, &under_way)
    }

    /// Whether a message is on screen, about to be, or better placed than this one.
    fn is_turn_taken(&self, entry: &Entry) -> bool {
        self.entries.values().any(|other| match &other.stage {
            Stage::Confirming { prepared, .. } => takes_turn(prepared),
            Stage::Running { takes_turn, .. } => *takes_turn,
            Stage::Preparing { .. } => {
                other.schedule.queue == entry.schedule.queue
                    && !other.schedule.is_actions()
                    && other.rank() < entry.rank()
            }
            _ => false,
        })
    }

    fn next_turn_ms(&self) -> Option<i64> {
        let interval_ms = millis(self.controls.get().interval);
        Some(self.last_display_ended_ms?.saturating_add(interval_ms))
    }

    /// `None` while the user is not where the message belongs.
    fn delay_ends_ms(&self, entry: &Entry, now_ms: i64) -> Option<i64> {
        let delay = &entry.schedule.delay;
        match delay.until_execution(entry.waited(now_ms), &self.surroundings, now_ms) {
            Wait::Over => Some(now_ms),
            Wait::For(wait) => Some(now_ms.saturating_add(millis(wait))),
            Wait::ForSurroundings => None,
        }
    }

    /// Asks the server and the host for their consent.
    fn confirm(&mut self, id: &str) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let Stage::Ready { prepared, .. } = std::mem::replace(&mut entry.stage, Stage::Rest) else {
            return;
        };
        let info = entry.info.clone();
        let details = match &prepared.content {
            Runnable::Message(message) => Some(MessageDetails::new(&entry.schedule, message)),
            Runnable::Actions(_) => None,
        };
        entry.enter(Stage::Rest);
        let ticket = entry.ticket();
        let feed = self.feed.clone();
        let delegate = self.controls.get().delegate;
        let clock = self.core.clock.clone();
        let otherwise = News::Confirmed(Confirmation::Refused);
        let work = self.spawn(ticket, otherwise, async move {
            if !feed.is_current(&info).await {
                feed.mark_outdated(&info).await;
                return News::Confirmed(Confirmation::Outdated);
            }
            let (Some(delegate), Some(details)) = (delegate, details) else {
                return News::Confirmed(Confirmation::Go);
            };
            let is_ready = tokio::select! {
                is_ready = delegate.is_ready_to_display(&details) => is_ready,
                () = clock.sleep(HOST_PATIENCE) => {
                    tracing::warn!(message = details.id, "the display delegate did not answer");
                    false
                }
            };
            News::Confirmed(if is_ready {
                Confirmation::Go
            } else {
                Confirmation::Refused
            })
        });
        if let Some(entry) = self.entries.get_mut(id) {
            entry.stage = Stage::Confirming {
                prepared,
                asked_at: self.refusals_forgotten,
                _work: Working(work),
            };
        }
    }

    pub(super) fn on_confirmed(&mut self, id: &str, confirmation: Confirmation) {
        let now_ms = self.core.clock.now_ms();
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let Stage::Confirming {
            prepared, asked_at, ..
        } = std::mem::replace(&mut entry.stage, Stage::Rest)
        else {
            return;
        };
        match confirmation {
            Confirmation::Outdated => {
                self.apply(id, Transition::Invalidate);
                if let Some(entry) = self.entries.get_mut(id) {
                    hold(entry, None, now_ms);
                }
            }
            Confirmation::Refused => entry.enter(Stage::Ready {
                prepared,
                refused_until_ms: if asked_at == self.refusals_forgotten {
                    now_ms.saturating_add(millis(REFUSAL))
                } else {
                    0
                },
            }),
            Confirmation::Go => {
                let entry = &self.entries[id];
                let is_still_due = !self.must_wait(entry, &prepared)
                    && !entry.is_over(&self.ledger, now_ms)
                    && self
                        .delay_ends_ms(entry, now_ms)
                        .is_some_and(|at_ms| at_ms <= now_ms);
                if is_still_due {
                    self.execute(id, prepared);
                } else if let Some(entry) = self.entries.get_mut(id) {
                    entry.enter(Stage::Ready {
                        prepared,
                        refused_until_ms: 0,
                    });
                }
            }
        }
    }

    pub(super) fn apply(&mut self, id: &str, transition: Transition) {
        let now_ms = self.core.clock.now_ms();
        if let Some(entry) = self.entries.get_mut(id) {
            self.dirty.records |= entry.apply(transition, &self.ledger, now_ms);
        }
    }

    /// Ids of the schedules in one state, the one to run first in front.
    fn ranked(&self, state: ScheduleState) -> Vec<String> {
        let mut ids: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.record.state == state)
            .map(|(id, entry)| (entry.rank(), id.clone()))
            .collect();
        ids.sort();
        ids.into_iter().map(|(_, id)| id).collect()
    }
}

/// Whether showing it keeps other messages waiting.
pub(super) fn takes_turn(prepared: &Prepared) -> bool {
    match &prepared.content {
        Runnable::Message(message) => {
            prepared.group == Group::Treatment
                && message.embedded_id().is_none()
                && !message.is_immediate()
        }
        Runnable::Actions(_) => false,
    }
}

/// Tries again after a while, unless a new listing comes first.
fn hold(entry: &mut Entry, after: Option<Duration>, now_ms: i64) {
    if entry.record.state != ScheduleState::Triggered {
        return;
    }
    let doubled = FIRST_RETRY * 2u32.saturating_pow(entry.failures.min(8));
    let wait = after.unwrap_or(doubled.min(LAST_RETRY));
    entry.failures += 1;
    entry.enter(Stage::Held {
        until_ms: now_ms.saturating_add(millis(wait)),
    });
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}
