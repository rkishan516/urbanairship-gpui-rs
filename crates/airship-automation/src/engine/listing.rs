//! Brings the schedules in line with what the server lists.

use std::{collections::HashSet, sync::Arc, time::Duration};

use airship_audience::AdditionalAudienceCheckConfig;
use airship_core::seams::{RemoteDataInfo, RemoteDataSnapshot};
use serde_json::{Map, Value};

use super::{
    Engine,
    contact::settled,
    entry::{Entry, Stage},
    recent::{Doer, Recent},
};
use crate::{
    experiments::Experiment,
    limits::FrequencyConstraint,
    schedule::Schedule,
    state::{ScheduleState, Transition},
};

const PAYLOAD: &str = "in_app_messages";
/// How long the history of a schedule without an end outlives its listing.
const ENDLESS_GRACE: Duration = Duration::from_secs(365 * 24 * 60 * 60);

impl Engine {
    pub(super) fn apply_listing(&mut self, snapshot: &RemoteDataSnapshot) {
        if !snapshot.is_loaded {
            return;
        }
        self.experiments = experiments(snapshot).into();
        self.additional_check = additional_check(snapshot);
        self.limits.set_constraints(
            items(snapshot, PAYLOAD, "frequency_constraints")
                .filter_map(|(json, _, _)| {
                    FrequencyConstraint::parse(json)
                        .inspect_err(|error| tracing::warn!(error, "skipped a constraint"))
                        .ok()
                })
                .collect(),
        );

        let (present, identity) = (self.present_doer(), self.identity.clone());
        let is_present = |doer: &Doer| *doer == present || settled(&*identity, doer) == present;
        let recent_events = self.recent_events.for_listing(
            snapshot.is_confirmed,
            is_present,
            self.core.clock.now_ms(),
        );
        let mut listed = HashSet::new();
        for (json, info, timestamp_ms) in items(snapshot, PAYLOAD, PAYLOAD) {
            let Some(schedule) = self.parse(json, timestamp_ms) else {
                continue;
            };
            if !listed.insert(schedule.id.clone()) {
                tracing::warn!(id = schedule.id, "a schedule is listed twice");
            } else if self.entries.contains_key(&schedule.id) {
                self.update(schedule, info);
            } else {
                self.insert(schedule, info, &recent_events);
            }
        }
        self.unlist_all_but(&listed);
        if snapshot.of_type(PAYLOAD).next().is_some() {
            self.forget_expired();
        }
        self.dirty.definitions = true;
        self.dirty.records = true;
        self.dirty.progress = true;
    }

    fn parse(&self, json: &Value, timestamp_ms: i64) -> Option<Arc<Schedule>> {
        let known = json
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| self.entries.get(id));
        if let Some(entry) = known.filter(|entry| entry.schedule.raw == *json) {
            return Some(entry.schedule.clone());
        }
        let created_ms = known.map_or(timestamp_ms, |entry| entry.schedule.created_ms);
        Schedule::parse(json, created_ms)
            .inspect_err(|error| tracing::warn!(%error, "skipped a schedule"))
            .ok()
            .map(Arc::new)
    }

    fn insert(&mut self, schedule: Arc<Schedule>, info: &RemoteDataInfo, recent_events: &[Recent]) {
        let now_ms = self.core.clock.now_ms();
        let mut entry = Entry::new(schedule, info.clone(), now_ms);
        entry.apply(Transition::Update, &self.ledger, now_ms);
        for Recent { event, at_ms, .. } in recent_events {
            entry.observe(event, *at_ms, &self.session, &self.ledger, now_ms);
        }
        self.entries.insert(entry.schedule.id.clone(), entry);
    }

    fn update(&mut self, schedule: Arc<Schedule>, info: &RemoteDataInfo) {
        let now_ms = self.core.clock.now_ms();
        let id = schedule.id.clone();
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        let is_edited = entry.schedule.raw != schedule.raw;
        let is_outdated = is_edited || entry.info != *info;
        let is_back = !std::mem::replace(&mut entry.is_listed, true);
        entry.schedule = schedule;
        entry.info = info.clone();
        if is_edited {
            entry.prune_progress();
        }
        if is_edited || is_back {
            entry.apply(Transition::Update, &self.ledger, now_ms);
        }
        if is_outdated {
            entry.apply(Transition::Invalidate, &self.ledger, now_ms);
            // What held the preparation up may have been the old listing.
            if let Stage::Held { until_ms } = &mut entry.stage {
                *until_ms = now_ms;
            }
        }
        if is_edited {
            self.withdraw_unseen(&id);
        }
    }

    fn unlist_all_but(&mut self, listed: &HashSet<String>) {
        let now_ms = self.core.clock.now_ms();
        let mut gone = Vec::new();
        for (id, entry) in &mut self.entries {
            if entry.is_listed && !listed.contains(id) {
                entry.is_listed = false;
                entry.apply(Transition::Stop, &self.ledger, now_ms);
                gone.push(id.clone());
            }
        }
        for id in gone {
            self.withdraw_unseen(&id);
        }
    }

    fn forget_expired(&mut self) {
        let now_ms = self.core.clock.now_ms();
        self.entries.retain(|_, entry| {
            let schedule = &entry.schedule;
            let ended_ms = schedule.active.end_ms.unwrap_or(entry.record.changed_ms);
            let grace = match schedule.active.end_ms {
                Some(_) => schedule.edit_grace,
                None => ENDLESS_GRACE,
            };
            let grace_ms = i64::try_from(grace.as_millis()).unwrap_or(i64::MAX);
            let kept_until_ms = ended_ms
                .max(entry.record.changed_ms)
                .saturating_add(grace_ms);
            entry.is_listed
                || entry.record.state != ScheduleState::Finished
                || now_ms < kept_until_ms
        });
        let schedules: HashSet<_> = self.entries.keys().map(String::as_str).collect();
        let groups = self
            .entries
            .values()
            .flat_map(|entry| entry.schedule.shared_ids.iter().map(String::as_str))
            .collect();
        self.ledger.retain(&schedules, &groups);
        self.history.retain(&schedules);
    }
}

fn experiments(snapshot: &RemoteDataSnapshot) -> Vec<Experiment> {
    items(snapshot, "experiments", "experiments")
        .filter_map(|(json, _, timestamp_ms)| {
            Experiment::parse(json, timestamp_ms)
                .inspect_err(|error| tracing::warn!(%error, "skipped an experiment"))
                .ok()
        })
        .collect()
}

/// `additional_audience_check` of the app config, where web members replace common ones.
fn additional_check(snapshot: &RemoteDataSnapshot) -> Option<AdditionalAudienceCheckConfig> {
    let mut merged = Map::new();
    for payload_type in ["app_config", "app_config:web"] {
        for payload in snapshot.of_type(payload_type) {
            if let Some(Value::Object(check)) = payload.data.get("additional_audience_check") {
                merged.extend(check.clone());
            }
        }
    }
    if merged.is_empty() {
        return None;
    }
    serde_json::from_value(merged.into())
        .inspect_err(|error| tracing::warn!(%error, "skipped the additional audience check"))
        .ok()
}

/// The items of one list in every payload of a type, with where and when they were published.
fn items<'a>(
    snapshot: &'a RemoteDataSnapshot,
    payload_type: &'a str,
    key: &'a str,
) -> impl Iterator<Item = (&'a Value, &'a RemoteDataInfo, i64)> {
    snapshot.of_type(payload_type).flat_map(move |payload| {
        let list = payload.data.get(key).and_then(Value::as_array);
        list.into_iter()
            .flatten()
            .map(|item| (item, &payload.info, payload.timestamp_ms))
    })
}
