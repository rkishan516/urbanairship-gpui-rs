use airship_audience::JsonPredicate;
use airship_core::{Error, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::url_pattern::UrlPattern;

/// Fires once its goal is reached, then starts over.
#[derive(Debug, Clone)]
pub struct Trigger {
    pub id: String,
    /// As sent, such as `custom_event_count` or `chain`.
    pub trigger_type: String,
    pub goal: f64,
    pub(super) kind: TriggerKind,
}

#[derive(Debug, Clone)]
pub(super) enum TriggerKind {
    /// Counts matching events. A type this SDK does not know never matches any.
    Event {
        predicate: Option<JsonPredicate>,
        path: Option<UrlPattern>,
        hash: Option<UrlPattern>,
    },
    Compound {
        rule: Rule,
        children: Vec<Child>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    Any,
    All,
    /// All children, each only counting once those before it reached their goal.
    InOrder,
}

#[derive(Debug, Clone)]
pub(super) struct Child {
    pub trigger: Trigger,
    /// Keeps its count when the parent's goes up.
    pub is_sticky: bool,
    pub reset_on_increment: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Execution,
    /// Gives up on a schedule that already fired and is still waiting.
    Cancellation,
}

impl Trigger {
    pub(crate) fn parse(json: &Value, role: Role) -> Result<Self> {
        let trigger_type = json
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("a trigger has no type"))?;
        let goal = json
            .get("goal")
            .and_then(Value::as_f64)
            .ok_or_else(|| invalid("a trigger has no goal"))?;
        let rule = match trigger_type {
            "or" => Some(Rule::Any),
            "and" => Some(Rule::All),
            "chain" => Some(Rule::InOrder),
            _ => None,
        };
        let kind = match rule {
            Some(rule) => TriggerKind::Compound {
                rule,
                children: json
                    .get("children")
                    .and_then(Value::as_array)
                    .ok_or_else(|| invalid("a compound trigger has no children"))?
                    .iter()
                    .map(|child| Child::parse(child, role))
                    .collect::<Result<_>>()?,
            },
            None => TriggerKind::Event {
                predicate: present(json, "predicate")
                    .map(JsonPredicate::parse)
                    .transpose()?,
                path: pattern(json, "path_groups")?,
                hash: pattern(json, "hash_groups")?,
            },
        };
        let id = json.get("id").and_then(Value::as_str);
        Ok(Self {
            id: id.map_or_else(|| stable_id(json, role), str::to_owned),
            trigger_type: trigger_type.to_owned(),
            goal,
            kind,
        })
    }
}

impl Child {
    fn parse(json: &Value, role: Role) -> Result<Self> {
        let is_set = |key| json.get(key) == Some(&Value::Bool(true));
        let trigger = json
            .get("trigger")
            .ok_or_else(|| invalid("a compound child has no trigger"))?;
        Ok(Self {
            trigger: Trigger::parse(trigger, role)?,
            is_sticky: is_set("is_sticky"),
            reset_on_increment: is_set("reset_on_increment"),
        })
    }
}

/// Progress is stored by id, so a trigger sent without one needs the same id every time.
fn stable_id(json: &Value, role: Role) -> String {
    let digest = Sha256::digest(format!("{role:?}:{json}"));
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn pattern(json: &Value, key: &str) -> Result<Option<UrlPattern>> {
    present(json, key)
        .map(|value| {
            let pattern = value
                .as_str()
                .ok_or_else(|| invalid("a url pattern is not a string"))?;
            UrlPattern::parse(pattern)
        })
        .transpose()
}

fn present<'a>(json: &'a Value, key: &str) -> Option<&'a Value> {
    json.get(key).filter(|value| !value.is_null())
}

fn invalid(message: &str) -> Error {
    Error::InvalidResponse(message.to_owned())
}
