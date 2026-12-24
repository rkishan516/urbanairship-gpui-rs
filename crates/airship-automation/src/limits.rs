//! How often the schedules that share a constraint may run together.

use std::{collections::BTreeMap, sync::Arc};

use airship_core::{CoreContext, StorageExt};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEY: &str = "automation.occurrences";

/// At most `count` executions within `range_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FrequencyConstraint {
    pub id: String,
    pub count: usize,
    pub range_ms: i64,
}

#[derive(Deserialize)]
struct Wire {
    id: String,
    boundary: usize,
    range: f64,
    period: String,
}

impl FrequencyConstraint {
    pub fn parse(json: &Value) -> Result<Self, String> {
        let wire = Wire::deserialize(json).map_err(|error| error.to_string())?;
        let seconds = match wire.period.as_str() {
            "seconds" => 1,
            "minutes" => 60,
            "hours" => 60 * 60,
            "days" => 24 * 60 * 60,
            "weeks" => 7 * 24 * 60 * 60,
            "months" => 30 * 24 * 60 * 60,
            "years" => 365 * 24 * 60 * 60,
            other => return Err(format!("unknown period {other:?}")),
        };
        Ok(Self {
            id: wire.id,
            count: wire.boundary,
            range_ms: (wire.range * f64::from(seconds) * 1000.0) as i64,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Allowance {
    Allowed,
    Exceeded,
    /// Names a constraint that the listing does not define, so the listing must be stale.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Tracked {
    constraint: FrequencyConstraint,
    /// Oldest first.
    occurrences: Vec<i64>,
    /// Kept for its history, in case a later listing has it again.
    #[serde(default)]
    is_unlisted: bool,
    /// The trigger session of the newest occurrence. A crash may hit before the schedule
    /// itself notes the charge.
    #[serde(default)]
    last_session: Option<String>,
}

impl Tracked {
    fn is_exceeded(&self, now_ms: i64) -> bool {
        let Some(newest_that_matters) = self.constraint.count.checked_sub(1) else {
            return true;
        };
        self.occurrences
            .iter()
            .rev()
            .nth(newest_that_matters)
            .is_some_and(|occurred_ms| now_ms - occurred_ms <= self.constraint.range_ms)
    }
}

#[derive(Clone)]
pub(crate) struct FrequencyLimits {
    core: CoreContext,
    tracked: Arc<Mutex<BTreeMap<String, Tracked>>>,
}

impl FrequencyLimits {
    pub fn load(core: CoreContext) -> Self {
        let tracked = core.storage.read(KEY).unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read frequency limits");
            None
        });
        Self {
            core,
            tracked: Arc::new(Mutex::new(tracked.unwrap_or_default())),
        }
    }

    /// Replaces the constraints. History stays as long as the range does, also that of a
    /// constraint which is gone.
    pub fn set_constraints(&self, constraints: Vec<FrequencyConstraint>) {
        let now_ms = self.core.clock.now_ms();
        let mut tracked = self.tracked.lock();
        let mut updated: BTreeMap<_, _> = constraints
            .into_iter()
            .map(|constraint| {
                let old = tracked
                    .get(&constraint.id)
                    .filter(|old| old.constraint.range_ms == constraint.range_ms);
                let last_session = old.and_then(|old| old.last_session.clone());
                let mut occurrences = old.map(|old| old.occurrences.clone()).unwrap_or_default();
                forget_old(&mut occurrences, constraint.range_ms, now_ms);
                let tracked = Tracked {
                    constraint,
                    occurrences,
                    is_unlisted: false,
                    last_session,
                };
                (tracked.constraint.id.clone(), tracked)
            })
            .collect();
        for (id, old) in tracked.iter() {
            let mut old = old.clone();
            forget_old(&mut old.occurrences, old.constraint.range_ms, now_ms);
            old.is_unlisted = true;
            if !old.occurrences.is_empty() {
                updated.entry(id.clone()).or_insert(old);
            }
        }
        if *tracked != updated {
            *tracked = updated;
            self.save(&tracked);
        }
    }

    pub fn check(&self, ids: &[String]) -> Allowance {
        allowance(&self.tracked.lock(), ids, self.core.clock.now_ms())
    }

    /// Counts the execution of a trigger session against every constraint, if all of them
    /// allow it.
    pub fn charge(&self, ids: &[String], session_id: &str) -> Allowance {
        let now_ms = self.core.clock.now_ms();
        let mut tracked = self.tracked.lock();
        let allowance = allowance(&tracked, ids, now_ms);
        if allowance == Allowance::Allowed && !ids.is_empty() {
            for id in ids {
                if let Some(tracked) = tracked.get_mut(id) {
                    tracked.occurrences.push(now_ms);
                    tracked.last_session = Some(session_id.to_owned());
                }
            }
            self.save(&tracked);
        }
        allowance
    }

    /// The constraints whose newest occurrence belongs to this trigger session.
    pub fn charged_by(&self, session_id: &str) -> Vec<String> {
        let tracked = self.tracked.lock();
        let charged = tracked
            .iter()
            .filter(|(_, tracked)| tracked.last_session.as_deref() == Some(session_id));
        charged.map(|(id, _)| id.clone()).collect()
    }

    /// Occurrences cannot lie ahead. They do when the clock was set back.
    pub fn clamp_times(&self, now_ms: i64) {
        let mut tracked = self.tracked.lock();
        let occurrences = tracked.values_mut().flat_map(|t| &mut t.occurrences);
        let mut has_changed = false;
        for occurred_ms in occurrences.filter(|occurred_ms| **occurred_ms > now_ms) {
            *occurred_ms = now_ms;
            has_changed = true;
        }
        if has_changed {
            self.save(&tracked);
        }
    }

    fn save(&self, tracked: &BTreeMap<String, Tracked>) {
        if let Err(error) = self.core.storage.write(KEY, tracked) {
            tracing::warn!(%error, "cannot save frequency limits");
        }
    }
}

fn forget_old(occurrences: &mut Vec<i64>, range_ms: i64, now_ms: i64) {
    occurrences.retain(|occurred_ms| now_ms - occurred_ms <= range_ms);
}

fn allowance(tracked: &BTreeMap<String, Tracked>, ids: &[String], now_ms: i64) -> Allowance {
    let mut allowance = Allowance::Allowed;
    for id in ids {
        match tracked.get(id).filter(|tracked| !tracked.is_unlisted) {
            None => return Allowance::Unknown,
            Some(tracked) if tracked.is_exceeded(now_ms) => allowance = Allowance::Exceeded,
            Some(_) => {}
        }
    }
    allowance
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use airship_core::testing::{harness, harness_with, test_config};
    use serde_json::json;

    use super::*;

    fn constraint(id: &str, count: usize, seconds: i64) -> FrequencyConstraint {
        FrequencyConstraint::parse(
            &json!({"id": id, "boundary": count, "range": seconds, "period": "seconds"}),
        )
        .unwrap()
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn periods() {
        let ms = |period: &str| {
            let json = json!({"id": "a", "boundary": 1, "range": 2, "period": period});
            FrequencyConstraint::parse(&json).map(|c| c.range_ms / 1000)
        };
        assert_eq!(ms("minutes"), Ok(120));
        assert_eq!(ms("months"), Ok(2 * 30 * 86_400));
        assert_eq!(ms("years"), Ok(2 * 365 * 86_400));
        assert!(ms("moons").is_err());
    }

    #[tokio::test]
    async fn allows_so_many_within_the_range() {
        let harness = harness();
        let limits = FrequencyLimits::load(harness.context.clone());
        limits.set_constraints(vec![constraint("a", 2, 10)]);
        let a = ids(&["a"]);
        assert_eq!(limits.charge(&a, "s"), Allowance::Allowed);
        harness.clock.advance(Duration::from_secs(4));
        assert_eq!(limits.charge(&a, "s"), Allowance::Allowed);
        assert_eq!(limits.charge(&a, "s"), Allowance::Exceeded);
        harness.clock.advance(Duration::from_secs(6));
        assert_eq!(limits.check(&a), Allowance::Exceeded);
        harness.clock.advance(Duration::from_millis(1));
        assert_eq!(limits.charge(&a, "s"), Allowance::Allowed);
        assert_eq!(limits.check(&a), Allowance::Exceeded);
    }

    #[tokio::test]
    async fn charges_all_constraints_or_none() {
        let limits = FrequencyLimits::load(harness().context);
        limits.set_constraints(vec![constraint("a", 1, 10), constraint("b", 2, 10)]);
        assert_eq!(limits.charge(&ids(&["a"]), "s"), Allowance::Allowed);
        assert_eq!(limits.charge(&ids(&["a", "b"]), "s"), Allowance::Exceeded);
        assert_eq!(limits.charge(&ids(&["b"]), "s"), Allowance::Allowed);
        assert_eq!(limits.check(&ids(&["b"])), Allowance::Allowed);
        assert_eq!(limits.check(&ids(&["a", "gone"])), Allowance::Unknown);
    }

    #[tokio::test]
    async fn history_survives_a_listing_without_the_constraint() {
        let harness = harness();
        let limits = FrequencyLimits::load(harness.context);
        limits.set_constraints(vec![constraint("a", 1, 10)]);
        let a = ids(&["a"]);
        limits.charge(&a, "s");
        limits.set_constraints(Vec::new());
        assert_eq!(limits.check(&a), Allowance::Unknown);
        harness.clock.advance(Duration::from_secs(10));
        limits.set_constraints(vec![constraint("a", 1, 10)]);
        assert_eq!(limits.check(&a), Allowance::Exceeded);

        // Nothing is left of it once the range has passed.
        limits.set_constraints(Vec::new());
        harness.clock.advance(Duration::from_secs(1));
        limits.set_constraints(Vec::new());
        assert!(limits.tracked.lock().is_empty());
    }

    #[tokio::test]
    async fn history_survives_restarts_and_new_counts_but_not_new_ranges() {
        let harness = harness();
        let limits = FrequencyLimits::load(harness.context);
        limits.set_constraints(vec![constraint("a", 1, 10), constraint("b", 1, 10)]);
        limits.charge(&ids(&["a", "b"]), "s");

        let again = harness_with(test_config(), harness.storage);
        let limits = FrequencyLimits::load(again.context);
        assert_eq!(limits.check(&ids(&["a"])), Allowance::Exceeded);
        limits.set_constraints(vec![constraint("a", 2, 10), constraint("b", 1, 11)]);
        assert_eq!(limits.charge(&ids(&["a"]), "s"), Allowance::Allowed);
        assert_eq!(limits.check(&ids(&["a"])), Allowance::Exceeded);
        assert_eq!(limits.check(&ids(&["b"])), Allowance::Allowed);
    }
}
