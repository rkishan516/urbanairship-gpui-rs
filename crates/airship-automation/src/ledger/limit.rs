//! Decides which ledger events count towards a schedule's limit.

use serde::Deserialize;

use crate::{
    ledger::{ExecutionResult, LedgerEvent, LedgerEventKind},
    time_span::TimeSpan,
};

/// `limit` and `limit_config` of a schedule.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitRules {
    /// `None` is unlimited.
    pub limit: Option<u64>,
    /// Whether events of schedules in the same shared groups count too.
    pub counts_shared: bool,
    exclude: Vec<ExclusionRule>,
}

impl Default for LimitRules {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl LimitRules {
    /// An absent limit means one execution, and zero means no limit.
    pub(crate) fn new(limit: Option<u64>, config: Option<LimitConfig>) -> Self {
        let limit = Some(limit.unwrap_or(1)).filter(|limit| *limit > 0);
        let (counts_shared, exclude) = match config {
            Some(LimitConfig::Shared { exclude }) => (true, exclude.any_of),
            Some(LimitConfig::Own { exclude }) => {
                let own = |rule: OwnRule| ExclusionRule {
                    source: Source::OwnSchedule,
                    matching: rule.matching,
                };
                (false, exclude.any_of.into_iter().map(own).collect())
            }
            Some(LimitConfig::Unknown) | None => (false, Vec::new()),
        };
        Self {
            limit,
            counts_shared,
            exclude,
        }
    }

    pub(super) fn is_reached<'a>(
        &self,
        subject: &LimitSubject,
        events: impl Iterator<Item = &'a LedgerEvent>,
    ) -> bool {
        let Some(limit) = self.limit else {
            return false;
        };
        let total: u64 = self
            .counted(subject, events)
            .map(LedgerEvent::occurrences)
            .fold(0, u64::saturating_add);
        total >= limit
    }

    fn counted<'a>(
        &self,
        subject: &LimitSubject,
        events: impl Iterator<Item = &'a LedgerEvent>,
    ) -> impl Iterator<Item = &'a LedgerEvent> {
        events.filter(move |event| {
            let is_own = event.schedule_id == subject.schedule_id;
            let is_related = is_own
                || self.counts_shared
                    && (subject.shared_ids.contains(&event.schedule_id)
                        || subject.is_in_groups_of(event));
            is_related
                && event.is_execution()
                && !self.exclude.iter().any(|rule| rule.matches(event, subject))
        })
    }
}

/// The schedule a limit is checked for.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LimitSubject {
    pub schedule_id: String,
    pub shared_ids: Vec<String>,
    pub variant_audience_id: Option<String>,
}

impl LimitSubject {
    fn is_in_groups_of(&self, event: &LedgerEvent) -> bool {
        event
            .shared_ids
            .iter()
            .any(|id| self.shared_ids.contains(id))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum LimitConfig {
    #[serde(rename = "self")]
    Own {
        #[serde(default)]
        exclude: AnyOf<OwnRule>,
    },
    Shared {
        #[serde(default)]
        exclude: AnyOf<ExclusionRule>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct AnyOf<T> {
    #[serde(rename = "or", default = "Vec::new")]
    any_of: Vec<T>,
}

impl<T> Default for AnyOf<T> {
    fn default() -> Self {
        Self { any_of: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct OwnRule {
    #[serde(rename = "match")]
    matching: Option<EventMatch>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct ExclusionRule {
    source: Source,
    #[serde(rename = "match")]
    matching: Option<EventMatch>,
}

impl ExclusionRule {
    fn matches(&self, event: &LedgerEvent, subject: &LimitSubject) -> bool {
        let from_source = match &self.source {
            Source::OwnSchedule => event.schedule_id == subject.schedule_id,
            Source::OtherSchedules => event.schedule_id != subject.schedule_id,
            Source::Schedule { schedule_id } => event.schedule_id == *schedule_id,
            Source::Any => true,
            Source::Unknown => false,
        };
        from_source
            && self
                .matching
                .as_ref()
                .is_none_or(|matching| matching.matches(event, subject))
    }
}

/// Here and below, an unknown variant matches nothing, so a rule from the future excludes nothing.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Source {
    #[serde(alias = "self")]
    OwnSchedule,
    OtherSchedules,
    Schedule {
        schedule_id: String,
    },
    Any,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum EventMatch {
    Triggered {
        #[serde(flatten)]
        common: CommonMatch,
    },
    Execution {
        #[serde(flatten)]
        common: CommonMatch,
        results: Option<Vec<ExecutionResult>>,
        cancel: Option<bool>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct CommonMatch {
    time_bounds: Option<TimeSpan>,
    shared_group: Option<SharedGroupMatch>,
    variant_audience: Option<VariantMatch>,
    trigger_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SharedGroupMatch {
    Current,
    NotCurrent,
    Id {
        shared_id: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum VariantMatch {
    Current,
    NotCurrent,
    Id {
        variant_audience_id: String,
    },
    #[serde(other)]
    Unknown,
}

impl EventMatch {
    fn matches(&self, event: &LedgerEvent, subject: &LimitSubject) -> bool {
        match (self, &event.kind) {
            (Self::Triggered { common }, LedgerEventKind::Triggered) => {
                common.matches(event, subject)
            }
            (
                Self::Execution {
                    common,
                    results,
                    cancel,
                },
                LedgerEventKind::Execution {
                    result,
                    cancel: did_cancel,
                },
            ) => {
                let named = |results: &Vec<ExecutionResult>| {
                    !matches!(result, ExecutionResult::Other(_)) && results.contains(result)
                };
                common.matches(event, subject)
                    && results.as_ref().is_none_or(named)
                    && cancel.is_none_or(|cancel| cancel == *did_cancel)
            }
            _ => false,
        }
    }
}

impl CommonMatch {
    fn matches(&self, event: &LedgerEvent, subject: &LimitSubject) -> bool {
        // An event without groups belongs with the schedule only if that has none either.
        let shares_group = if event.shared_ids.is_empty() {
            subject.shared_ids.is_empty()
        } else {
            subject.is_in_groups_of(event)
        };
        let in_group = self.shared_group.as_ref().is_none_or(|group| match group {
            SharedGroupMatch::Current => shares_group,
            SharedGroupMatch::NotCurrent => !shares_group,
            SharedGroupMatch::Id { shared_id } => event.shared_ids.contains(shared_id),
            SharedGroupMatch::Unknown => false,
        });
        let in_variant = self.variant_audience.as_ref().is_none_or(|variant| {
            let current = subject.variant_audience_id.as_ref();
            event
                .variant_audience_id
                .as_ref()
                .is_some_and(|recorded| match variant {
                    VariantMatch::Current => Some(recorded) == current,
                    VariantMatch::NotCurrent => Some(recorded) != current,
                    VariantMatch::Id {
                        variant_audience_id,
                    } => recorded == variant_audience_id,
                    VariantMatch::Unknown => false,
                })
        });
        self.time_bounds
            .is_none_or(|span| span.contains(event.timestamp_ms))
            && in_group
            && in_variant
            && self
                .trigger_id
                .as_ref()
                .is_none_or(|id| Some(id) == event.trigger_id.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn event(schedule_id: &str, more: Value) -> LedgerEvent {
        let mut event = json!({"schedule_id": schedule_id, "timestamp": 1000,
            "type": "execution", "result": "succeeded"});
        let more = more.as_object().expect("an object").clone();
        event.as_object_mut().expect("an object").extend(more);
        serde_json::from_value(event).expect("a ledger event")
    }

    fn subject() -> LimitSubject {
        LimitSubject {
            schedule_id: "me".into(),
            shared_ids: vec!["group".into()],
            variant_audience_id: Some("v".into()),
        }
    }

    /// How many of the events count under this `limit_config`.
    fn count(config: Value, events: &[LedgerEvent]) -> usize {
        let config = serde_json::from_value(config).expect("a limit config");
        let rules = LimitRules::new(None, Some(config));
        rules.counted(&subject(), events.iter()).count()
    }

    #[test]
    fn limits() {
        let events = [event("me", json!({"count": 2})), event("me", json!({}))];
        let is_reached = |limit| LimitRules::new(limit, None).is_reached(&subject(), events.iter());
        assert!(is_reached(None), "one is the default");
        assert!(
            is_reached(Some(3)),
            "a folded event counts for all it stands for"
        );
        assert!(!is_reached(Some(4)));
        assert!(!is_reached(Some(0)), "zero is unlimited");
    }

    #[test]
    fn who_counts() {
        let events = [
            event("me", json!({})),
            event("me", json!({"type": "triggered"})),
            event("group", json!({})),
            event("sibling", json!({"shared_ids": ["group"]})),
            event("stranger", json!({"shared_ids": ["elsewhere"]})),
        ];
        assert_eq!(count(json!({"type": "self"}), &events), 1);
        assert_eq!(count(json!({"type": "shared"}), &events), 3);
        assert_eq!(count(json!({"type": "from the future"}), &events), 1);
    }

    #[test]
    fn exclusions_by_source() {
        let events = [
            event("me", json!({})),
            event("a", json!({"shared_ids": ["group"]})),
            event("b", json!({"shared_ids": ["group"]})),
        ];
        for (source, counted) in [
            (json!({"type": "own_schedule"}), 2),
            (json!({"type": "other_schedules"}), 1),
            (json!({"type": "schedule", "schedule_id": "a"}), 2),
            (json!({"type": "any"}), 0),
            (json!({"type": "from the future"}), 3),
        ] {
            let config = json!({"type": "shared", "exclude": {"or": [{ "source": source }]}});
            assert_eq!(count(config, &events), counted, "{source}");
        }
    }

    #[test]
    fn exclusions_by_match() {
        let events = [
            event(
                "me",
                json!({"result": "interrupted", "trigger_id": "t",
                "shared_ids": ["group"], "variant_audience_id": "v"}),
            ),
            event(
                "me",
                json!({"result": "audience_miss", "cancel": true, "timestamp": 5000,
                "shared_ids": ["left behind"], "variant_audience_id": "w"}),
            ),
            event("me", json!({"result": "invented later"})),
        ];
        for (matching, excluded) in [
            (json!({"type": "execution"}), 3),
            (json!({"type": "triggered"}), 0),
            (json!({"type": "from the future"}), 0),
            (
                json!({"type": "execution", "results": ["interrupted", "invented later"]}),
                1,
            ),
            (json!({"type": "execution", "cancel": true}), 1),
            (json!({"type": "execution", "cancel": false}), 2),
            (json!({"type": "execution", "trigger_id": "t"}), 1),
            (
                json!({"type": "execution", "shared_group": {"type": "current"}}),
                1,
            ),
            (
                json!({"type": "execution", "shared_group": {"type": "not_current"}}),
                2,
            ),
            (
                json!({"type": "execution",
                    "shared_group": {"type": "id", "shared_id": "left behind"}}),
                1,
            ),
            (
                json!({"type": "execution", "variant_audience": {"type": "current"}}),
                1,
            ),
            (
                json!({"type": "execution", "variant_audience": {"type": "not_current"}}),
                1,
            ),
        ] {
            let config = json!({"type": "self", "exclude": {"or": [{ "match": matching }]}});
            assert_eq!(count(config, &events), 3 - excluded, "{matching}");
        }
    }
}
