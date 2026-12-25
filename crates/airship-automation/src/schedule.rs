//! One item of an `in_app_messages` listing.

use std::{sync::Arc, time::Duration};

use airship_audience::{AdditionalAudienceCheckOverrides, Audience};
use airship_core::{Error, Result, clock::parse_iso8601};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    delay::Delay,
    ledger::{LimitConfig, LimitRules, canonical_shared_ids},
    message::InAppMessage,
    time_span::TimeSpan,
    trigger::{Role, Trigger},
};

/// What a schedule that names no message type counts as.
pub(crate) const TRANSACTIONAL: &str = "transactional";

#[derive(Debug, Clone)]
pub struct Schedule {
    pub id: String,
    pub group: Option<String>,
    /// Lower runs first.
    pub priority: i64,
    pub triggers: Vec<Trigger>,
    pub active: TimeSpan,
    pub created_ms: i64,
    /// When it was last edited. Of schedules with one priority the later edit runs first.
    pub updated_ms: i64,
    pub limit: LimitRules,
    /// Groups whose schedules may share a limit with this one.
    pub shared_ids: Vec<String>,
    /// How long to rest after an execution.
    pub interval: Duration,
    /// How long after it ended the schedule is kept, in case the listing extends it.
    pub edit_grace: Duration,
    pub delay: Delay,
    pub audience: Option<Audience>,
    pub miss_behavior: MissBehavior,
    /// What a deferred answer that names no behaviour of its own falls back to.
    pub deferred_miss_behavior: MissBehavior,
    pub content: Content,
    /// Schedules in one queue prepare a few at a time.
    pub queue: String,
    pub campaigns: Option<Value>,
    pub reporting_context: Option<Value>,
    pub product_id: Option<String>,
    pub metadata: Option<Value>,
    pub message_type: Option<String>,
    pub bypasses_holdouts: bool,
    pub frequency_constraint_ids: Vec<String>,
    pub additional_check: Option<AdditionalAudienceCheckOverrides>,
    pub variant: Option<VariantAudience>,
    /// The definition as sent, which tells whether a listing changed it.
    pub raw: Value,
}

impl PartialEq for Schedule {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Message(Arc<InAppMessage>),
    Actions(Value),
    /// The server decides when the schedule is prepared.
    Deferred(Deferred),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Deferred {
    pub url: String,
    #[serde(rename = "type")]
    pub kind: DeferredKind,
    #[serde(default)]
    pub retry_on_timeout: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeferredKind {
    InAppMessage,
    Actions,
}

/// What happens to a schedule that fired for somebody outside its audience.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MissBehavior {
    /// Never runs again.
    Cancel,
    /// Waits for its next trigger.
    Skip,
    /// Like `Skip`, but counts as an execution.
    #[default]
    Penalize,
}

impl MissBehavior {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "cancel" => Some(Self::Cancel),
            "skip" => Some(Self::Skip),
            "penalize" => Some(Self::Penalize),
            _ => None,
        }
    }
}

/// The slice of an experiment that one variant of a message is for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VariantAudience {
    pub id: String,
    pub audience_hash: Value,
    pub audience_subset: Value,
    /// Those who would have seen the variant but are held back to compare against.
    #[serde(default)]
    pub holdout_subset: Option<Value>,
    #[serde(default)]
    pub reporting_context: Option<Value>,
}

#[derive(Deserialize)]
struct Wire {
    id: String,
    triggers: Vec<Value>,
    created: Option<Value>,
    last_updated: Option<Value>,
    group: Option<String>,
    metadata: Option<Value>,
    priority: Option<f64>,
    limit: Option<f64>,
    start: Option<String>,
    end: Option<String>,
    audience: Option<Value>,
    compound_audience: Option<Value>,
    delay: Option<Value>,
    interval: Option<f64>,
    campaigns: Option<Value>,
    reporting_context: Option<Value>,
    product_id: Option<String>,
    bypass_holdout_groups: Option<bool>,
    edit_grace_period: Option<f64>,
    frequency_constraint_ids: Option<Vec<String>>,
    message_type: Option<String>,
    queue: Option<String>,
    additional_audience_check_overrides: Option<AdditionalAudienceCheckOverrides>,
    ledger_config: Option<LedgerWire>,
    limit_config: Option<LimitConfig>,
    variant_audience: Option<VariantAudience>,
    #[serde(rename = "type")]
    kind: String,
    actions: Option<Value>,
    message: Option<Value>,
    deferred: Option<Value>,
}

#[derive(Deserialize)]
struct LedgerWire {
    shared_id: Option<String>,
    shared_ids: Option<Vec<String>>,
}

impl Schedule {
    /// `listed_ms` stands in for a missing creation date.
    pub(crate) fn parse(json: &Value, listed_ms: i64) -> Result<Self> {
        let wire = Wire::deserialize(json).map_err(invalid)?;
        let date = |value: Option<String>| {
            value
                .map(|value| date_ms(&value).ok_or_else(|| invalid(format!("bad date {value:?}"))))
                .transpose()
        };
        let created_ms = date_if_any(wire.created).unwrap_or(listed_ms);
        let triggers = wire
            .triggers
            .iter()
            .map(|trigger| Trigger::parse(trigger, Role::Execution))
            .collect::<Result<_>>()?;
        let content = match wire.kind.as_str() {
            "in_app_message" => Content::Message(Arc::new(member(wire.message, "message")?)),
            "actions" => Content::Actions(member(wire.actions, "actions")?),
            "deferred" => Content::Deferred(member(wire.deferred, "deferred")?),
            other => return Err(invalid(format!("unknown schedule type {other:?}"))),
        };
        let miss_behavior = |audience: &Option<Value>| {
            let name = audience.as_ref()?.get("miss_behavior")?.as_str()?;
            MissBehavior::parse(name)
        };
        let deferred_miss_behavior = miss_behavior(&wire.audience);
        let ledger = wire.ledger_config;
        Ok(Self {
            triggers,
            active: TimeSpan {
                start_ms: date(wire.start)?,
                end_ms: date(wire.end)?,
            },
            created_ms,
            updated_ms: date_if_any(wire.last_updated).unwrap_or(created_ms),
            priority: wire.priority.unwrap_or(0.0) as i64,
            limit: LimitRules::new(
                wire.limit.map(|limit| limit.max(0.0) as u64),
                wire.limit_config,
            ),
            shared_ids: ledger.map_or_else(Vec::new, |ledger| {
                let many = ledger.shared_ids.unwrap_or_default();
                canonical_shared_ids(many.into_iter().chain(ledger.shared_id))
            }),
            interval: duration(wire.interval),
            edit_grace: duration(wire.edit_grace_period.map(|days| days * 86_400.0)),
            delay: match present(wire.delay) {
                Some(delay) => Delay::parse(&delay)?,
                None => Delay::default(),
            },
            miss_behavior: miss_behavior(&wire.compound_audience)
                .or(deferred_miss_behavior)
                .unwrap_or_default(),
            deferred_miss_behavior: deferred_miss_behavior.unwrap_or_default(),
            audience: Audience::combine(
                wire.audience.map(Audience::from),
                wire.compound_audience.map(Audience::from),
            ),
            content,
            queue: wire.queue.unwrap_or_default(),
            campaigns: wire.campaigns,
            reporting_context: wire.reporting_context,
            product_id: wire.product_id,
            metadata: wire.metadata,
            message_type: wire.message_type,
            bypasses_holdouts: wire.bypass_holdout_groups.unwrap_or(false),
            frequency_constraint_ids: wire.frequency_constraint_ids.unwrap_or_default(),
            additional_check: wire.additional_audience_check_overrides,
            variant: wire.variant_audience,
            group: wire.group,
            id: wire.id,
            raw: json.clone(),
        })
    }

    /// Whether the schedule runs actions rather than showing something.
    pub fn is_actions(&self) -> bool {
        match &self.content {
            Content::Actions(_) => true,
            Content::Deferred(deferred) => deferred.kind == DeferredKind::Actions,
            Content::Message(_) => false,
        }
    }
}

fn member<T: serde::de::DeserializeOwned>(value: Option<Value>, name: &str) -> Result<T> {
    let value = present(value).ok_or_else(|| invalid(format!("`{name}` is missing")))?;
    serde_json::from_value(value).map_err(|error| invalid(format!("{name}: {error}")))
}

/// For a date that its owner can do without: whatever is no date counts as missing.
pub(crate) fn date_if_any(value: Option<Value>) -> Option<i64> {
    date_ms(value?.as_str()?)
}

/// A date without a time is its midnight in UTC.
fn date_ms(text: &str) -> Option<i64> {
    parse_iso8601(text).or_else(|| parse_iso8601(&format!("{text}T00:00:00Z")))
}

fn present(value: Option<Value>) -> Option<Value> {
    value.filter(|value| !value.is_null())
}

fn duration(seconds: Option<f64>) -> Duration {
    Duration::try_from_secs_f64(seconds.unwrap_or(0.0).max(0.0)).unwrap_or(Duration::ZERO)
}

fn invalid(error: impl ToString) -> Error {
    Error::InvalidResponse(error.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn with(extra: Value) -> Value {
        let mut schedule = json!({
            "id": "s", "type": "actions", "actions": {"add_tags_action": "x"},
            "created": "2025-12-01T00:00:00Z",
            "triggers": [{"type": "foreground", "goal": 1}],
        });
        let extra = extra.as_object().unwrap().clone();
        schedule.as_object_mut().unwrap().extend(extra);
        schedule
    }

    fn parse(extra: Value) -> Schedule {
        Schedule::parse(&with(extra), 7).unwrap()
    }

    #[test]
    fn defaults() {
        let schedule = parse(json!({"created": null}));
        assert_eq!(schedule.priority, 0);
        assert_eq!(schedule.limit.limit, Some(1));
        assert_eq!(schedule.created_ms, 7);
        assert_eq!(schedule.updated_ms, 7);
        assert_eq!(schedule.interval, Duration::ZERO);
        assert_eq!(schedule.miss_behavior, MissBehavior::Penalize);
        assert_eq!(schedule.message_type, None);
        assert_eq!(schedule.active, TimeSpan::default());
        assert!(!schedule.bypasses_holdouts);
        assert!(schedule.is_actions());
    }

    #[test]
    fn everything_set() {
        let schedule = parse(json!({
            "type": "in_app_message",
            "message": {"name": "Hi", "display_type": "modal", "display": {"a": 1}},
            "group": "g", "priority": -2, "limit": 0, "interval": 60, "edit_grace_period": 2,
            "start": "2026-01-01T00:00:00Z", "end": "2026-02-01T00:00:00Z",
            "ledger_config": {"shared_ids": ["b", "a", "b"]},
            "queue": "q", "message_type": "commercial", "bypass_holdout_groups": true,
            "frequency_constraint_ids": ["f"], "product_id": "p",
            "campaigns": {"categories": ["c"]}, "reporting_context": {"r": 1},
            "additional_audience_check_overrides": {"bypass": true},
            "min_sdk_version": "99.0", "a_later_addition": {},
        }));
        assert!(matches!(&schedule.content, Content::Message(m) if m.name == "Hi"));
        assert_eq!(schedule.priority, -2);
        assert_eq!(schedule.limit.limit, None);
        assert_eq!(schedule.interval, Duration::from_secs(60));
        assert_eq!(schedule.edit_grace, Duration::from_secs(2 * 86_400));
        assert_eq!(schedule.shared_ids, ["a", "b"]);
        assert_eq!(schedule.queue, "q");
        assert_eq!(schedule.additional_check.unwrap().bypass, Some(true));
        assert!(schedule.active.contains(1_767_225_600_000));
        assert!(!schedule.active.contains(1_767_225_599_999));
        assert!(!schedule.active.contains(1_769_904_000_000));
    }

    #[test]
    fn odd_dates_of_creation_and_edit_are_no_reason_to_refuse() {
        let dates = |created: &Value, last_updated: &Value| {
            let schedule = parse(json!({"created": created, "last_updated": last_updated}));
            (schedule.created_ms, schedule.updated_ms)
        };
        let (day, day_ms) = (json!("2026-01-01"), 1_767_225_600_000);
        assert_eq!(parse(json!({"end": day})).active.end_ms, Some(day_ms));
        assert_eq!(dates(&day, &Value::Null), (day_ms, day_ms));
        assert_eq!(dates(&Value::Null, &day), (7, day_ms));
        for no_date in [
            json!("yesterday"),
            json!(""),
            json!(day_ms),
            json!({"date": day}),
            json!(true),
        ] {
            assert_eq!(dates(&day, &no_date), (day_ms, day_ms), "{no_date}");
            assert_eq!(dates(&no_date, &day), (7, day_ms), "{no_date}");
        }
    }

    #[test]
    fn miss_behavior_of_the_compound_audience_wins() {
        let miss = |json| {
            let schedule = parse(json);
            (schedule.miss_behavior, schedule.deferred_miss_behavior)
        };
        use MissBehavior::*;
        let audience = json!({"new_user": true, "miss_behavior": "Skip"});
        assert_eq!(miss(json!({"audience": audience})), (Skip, Skip));
        let compound =
            json!({"selector": {"type": "or", "selectors": []}, "miss_behavior": "cancel"});
        assert_eq!(
            miss(json!({"audience": audience, "compound_audience": compound})),
            (Cancel, Skip)
        );
        assert_eq!(
            miss(json!({"audience": {"miss_behavior": "shrug"}})),
            (Penalize, Penalize)
        );
    }

    #[test]
    fn what_cannot_be_honoured_is_refused() {
        for broken in [
            json!({"type": "hologram"}),
            json!({"actions": null}),
            json!({"end": "soon"}),
            json!({"triggers": [{"type": "foreground"}]}),
            json!({"type": "deferred", "deferred": {"type": "in_app_message"}}),
            json!({"type": "in_app_message", "message": {"display_type": "smell"}}),
            json!({"delay": {"app_state": "asleep"}}),
        ] {
            assert!(
                Schedule::parse(&with(broken.clone()), 0).is_err(),
                "{broken}"
            );
        }
    }
}
