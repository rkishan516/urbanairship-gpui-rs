//! Holdout experiments that apply across schedules.

use airship_audience::{Audience, AudienceEvaluator, JsonPredicate};
use airship_core::{Error, Result, seams::ContactInfo};
use serde::Deserialize;
use serde_json::Value;

use crate::{
    schedule::{Schedule, TRANSACTIONAL, date_if_any},
    time_span::TimeSpan,
};

#[derive(Debug, Clone)]
pub(crate) struct Experiment {
    id: String,
    created_ms: i64,
    reporting_metadata: Value,
    /// Those it withholds messages from.
    audience: Option<Audience>,
    exclusions: Vec<Exclusion>,
    active: TimeSpan,
}

/// Messages an experiment leaves alone.
#[derive(Debug, Clone)]
struct Exclusion {
    message_type: Option<JsonPredicate>,
    campaigns: Option<JsonPredicate>,
}

#[derive(Deserialize)]
struct Wire {
    experiment_id: String,
    created: Option<Value>,
    experiment_definition: Definition,
}

#[derive(Deserialize)]
struct Definition {
    experiment_type: String,
    #[serde(rename = "type")]
    resolution: String,
    #[serde(default)]
    reporting_metadata: Value,
    audience_selector: Option<Value>,
    compound_audience: Option<Value>,
    message_exclusions: Option<Vec<ExclusionWire>>,
    time_criteria: Option<TimeSpan>,
}

#[derive(Deserialize)]
struct ExclusionWire {
    message_type: Option<Value>,
    campaigns: Option<Value>,
}

/// What the experiments say about one message.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Enrollment {
    /// Reporting metadata of every experiment that was consulted.
    pub metadata: Vec<Value>,
    pub is_held_out: bool,
}

impl Experiment {
    pub fn parse(json: &Value, listed_ms: i64) -> Result<Self> {
        let invalid = |error: String| Error::InvalidResponse(error);
        let wire = Wire::deserialize(json).map_err(|error| invalid(error.to_string()))?;
        let definition = wire.experiment_definition;
        if definition.experiment_type != "holdout" || definition.resolution != "static" {
            return Err(invalid(format!(
                "unknown experiment type {}/{}",
                definition.experiment_type, definition.resolution
            )));
        }
        let predicate = |json: Option<Value>| {
            json.filter(|json| !json.is_null())
                .map(|json| JsonPredicate::parse(&json))
                .transpose()
        };
        Ok(Self {
            id: wire.experiment_id,
            created_ms: date_if_any(wire.created).unwrap_or(listed_ms),
            reporting_metadata: definition.reporting_metadata,
            audience: Audience::combine(
                definition.audience_selector.map(Audience::from),
                definition.compound_audience.map(Audience::from),
            ),
            exclusions: definition
                .message_exclusions
                .unwrap_or_default()
                .into_iter()
                .map(|exclusion| {
                    Ok(Exclusion {
                        message_type: predicate(exclusion.message_type)?,
                        campaigns: predicate(exclusion.campaigns)?,
                    })
                })
                .collect::<Result<_>>()?,
            active: definition.time_criteria.unwrap_or_default(),
        })
    }

    fn concerns(&self, schedule: &Schedule, now_ms: i64) -> bool {
        let applies = |predicate: &Option<JsonPredicate>, value: &Value| {
            predicate
                .as_ref()
                .is_some_and(|predicate| predicate.matches(value))
        };
        let message_type = schedule.message_type.as_deref().unwrap_or(TRANSACTIONAL);
        let message_type = Value::from(message_type);
        let campaigns = schedule.campaigns.as_ref().unwrap_or(&Value::Null);
        self.active.contains(now_ms)
            && !self.exclusions.iter().any(|exclusion| {
                applies(&exclusion.message_type, &message_type)
                    || applies(&exclusion.campaigns, campaigns)
            })
    }
}

/// Consults the experiments in order, up to the first that withholds the message.
pub(crate) async fn enroll(
    experiments: &[Experiment],
    schedule: &Schedule,
    evaluator: &AudienceEvaluator,
    contact: Option<&ContactInfo>,
    now_ms: i64,
) -> Result<Enrollment> {
    let mut enrollment = Enrollment::default();
    if schedule.bypasses_holdouts || schedule.is_actions() {
        return Ok(enrollment);
    }
    for experiment in experiments {
        if !experiment.concerns(schedule, now_ms) {
            continue;
        }
        let audience = experiment.audience.as_ref();
        let answer = evaluator
            .evaluate(audience, experiment.created_ms, contact)
            .await?;
        enrollment
            .metadata
            .push(experiment.reporting_metadata.clone());
        if answer.is_match {
            tracing::debug!(
                schedule = schedule.id,
                experiment = experiment.id,
                "held out"
            );
            enrollment.is_held_out = true;
            break;
        }
    }
    Ok(enrollment)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_experiment_without_a_usable_date_is_as_old_as_its_listing() {
        const LISTED_MS: i64 = 7;
        let table = [
            (Some(json!("2026-01-01T00:00:01Z")), 1_767_225_601_000),
            (Some(json!("2026-01-01T00:00:01.5")), 1_767_225_601_500),
            (Some(json!("2026-01-01")), 1_767_225_600_000),
            (Some(json!("yesterday")), LISTED_MS),
            (Some(json!("")), LISTED_MS),
            (Some(json!(1_767_225_601)), LISTED_MS),
            (Some(json!({ "at": 1 })), LISTED_MS),
            (Some(json!([])), LISTED_MS),
            (Some(json!(true)), LISTED_MS),
            (Some(json!(null)), LISTED_MS),
            (None, LISTED_MS),
        ];
        for (created, expected) in table {
            let mut json = json!({
                "experiment_id": "holdout-1",
                "experiment_definition": { "experiment_type": "holdout", "type": "static" },
            });
            if let Some(created) = created.clone() {
                json["created"] = created;
            }
            let parsed = Experiment::parse(&json, LISTED_MS).map(|it| it.created_ms);
            assert_eq!(parsed, Ok(expected), "{created:?}");
        }
    }
}
