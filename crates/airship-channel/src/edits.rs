//! Pending audience edits and the rules for collapsing them.

use std::collections::{BTreeMap, BTreeSet};

use airship_core::{Error, clock::iso8601};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The tag group that holds a channel's own tags.
pub const DEVICE_GROUP: &str = "device";

/// The kinds of channel a contact subscription applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    App,
    Web,
    Email,
    Sms,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Web => "web",
            Self::Email => "email",
            Self::Sms => "sms",
        }
    }
}

impl std::str::FromStr for Scope {
    type Err = Error;

    fn from_str(name: &str) -> Result<Self, Error> {
        match name {
            "app" => Ok(Self::App),
            "web" => Ok(Self::Web),
            "email" => Ok(Self::Email),
            "sms" => Ok(Self::Sms),
            _ => Err(Error::Validation(format!("unknown scope {name:?}"))),
        }
    }
}

/// What happens to one tag group. Tags are in the order in which the app named them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TagGroupMutation {
    /// The group first ends up with exactly these tags.
    pub set: Option<Vec<String>>,
    /// What the app added and removed after that.
    pub change: TagGroupChange,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagGroupChange {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

impl TagGroupMutation {
    fn then(&mut self, later: Self) {
        if later.set.is_some() {
            *self = later;
            return;
        }
        let TagGroupChange { add, remove } = &mut self.change;
        add.retain(|tag| !later.change.remove.contains(tag));
        remove.retain(|tag| !later.change.add.contains(tag));
        append(add, later.change.add);
        append(remove, later.change.remove);
    }
}

fn append(tags: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    for tag in more {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
}

/// Without the repetitions. The first place of a tag counts.
pub(crate) fn distinct(tags: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut distinct = Vec::new();
    append(&mut distinct, tags);
    distinct
}

/// The net effect of a series of tag edits, by group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TagMutations(pub BTreeMap<String, TagGroupMutation>);

impl TagMutations {
    pub(crate) fn push(&mut self, group: String, mutation: TagGroupMutation) {
        self.0.entry(group).or_default().then(mutation);
    }

    /// The tags of `group` after these edits.
    pub(crate) fn apply_to(&self, group: &str, tags: &BTreeSet<String>) -> BTreeSet<String> {
        let mut tags = tags.clone();
        if let Some(TagGroupMutation { set, change }) = self.0.get(group) {
            if let Some(set) = set {
                tags = set.iter().cloned().collect();
            }
            tags.extend(change.add.iter().cloned());
            tags.retain(|tag| !change.remove.contains(tag));
        }
        tags
    }

    /// The `tags` section of a request. Sections without groups are left out.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut sections = Map::new();
        let mut put = |section: &str, group: &String, tags: &[String]| {
            let groups = sections.entry(section).or_insert_with(|| json!({}));
            groups[group] = json!(tags);
        };
        for (group, TagGroupMutation { set, change }) in &self.0 {
            if !change.add.is_empty() {
                put("add", group, &change.add);
            }
            if !change.remove.is_empty() {
                put("remove", group, &change.remove);
            }
            if let Some(set) = set {
                put("set", group, set);
            }
        }
        sections
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttributeMutation {
    pub key: String,
    /// The value in wire form, or `None` to remove the attribute.
    pub value: Option<Value>,
    pub timestamp_ms: i64,
}

impl AttributeMutation {
    pub(crate) fn to_json(&self) -> Value {
        let timestamp = iso8601(self.timestamp_ms);
        match &self.value {
            Some(value) => json!({
                "action": "set", "key": self.key, "value": value, "timestamp": timestamp,
            }),
            None => json!({ "action": "remove", "key": self.key, "timestamp": timestamp }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionAction {
    Subscribe,
    Unsubscribe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionMutation {
    pub action: SubscriptionAction,
    pub list_id: String,
    /// Set for contacts, absent for channels.
    pub scope: Option<Scope>,
    pub timestamp_ms: i64,
}

impl SubscriptionMutation {
    pub(crate) fn same_target(&self, other: &Self) -> bool {
        self.list_id == other.list_id && self.scope == other.scope
    }

    fn to_json(&self) -> Value {
        let mut body = json!({
            "action": self.action,
            "list_id": self.list_id,
            "timestamp": iso8601(self.timestamp_ms),
        });
        if let Some(scope) = self.scope {
            body["scope"] = json!(scope);
        }
        body
    }
}

/// Tag, attribute and subscription edits for one channel or contact, already collapsed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudienceEdits {
    pub tags: TagMutations,
    pub attributes: Vec<AttributeMutation>,
    pub subscriptions: Vec<SubscriptionMutation>,
}

/// How long the server may take to act on an edit it accepted.
const REPORTING_LAG_MS: u64 = 10 * 60 * 1000;

/// Accepted edits the server may not act on yet, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct RecentEdits(Vec<(i64, AudienceEdits)>);

impl RecentEdits {
    pub fn accept(&mut self, edits: AudienceEdits, now_ms: i64) {
        self.0.retain(|(at_ms, _)| is_recent(*at_ms, now_ms));
        self.0.push((now_ms, edits));
    }

    pub fn iter(&self, now_ms: i64) -> impl Iterator<Item = &AudienceEdits> {
        self.0
            .iter()
            .filter(move |(at_ms, _)| is_recent(*at_ms, now_ms))
            .map(|(_, edits)| edits)
    }
}

/// A small correction of the clock is tolerated in both directions.
pub(crate) fn is_recent(at_ms: i64, now_ms: i64) -> bool {
    at_ms.abs_diff(now_ms) < REPORTING_LAG_MS
}

impl AudienceEdits {
    pub fn is_empty(&self) -> bool {
        self.tags.0.is_empty() && self.attributes.is_empty() && self.subscriptions.is_empty()
    }

    /// Applies `later` on top. The last edit of a tag, attribute or list wins.
    pub(crate) fn merge(&mut self, later: Self) {
        for (group, mutation) in later.tags.0 {
            self.tags.push(group, mutation);
        }
        for attribute in later.attributes {
            self.attributes.retain(|a| a.key != attribute.key);
            self.attributes.push(attribute);
        }
        for subscription in later.subscriptions {
            self.subscriptions.retain(|s| !s.same_target(&subscription));
            self.subscriptions.push(subscription);
        }
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut body = Map::new();
        let tags = self.tags.to_json();
        if !tags.is_empty() {
            body.insert("tags".into(), tags.into());
        }
        if !self.attributes.is_empty() {
            let attributes = self.attributes.iter().map(AttributeMutation::to_json);
            body.insert("attributes".into(), attributes.collect());
        }
        if !self.subscriptions.is_empty() {
            let subscriptions = self.subscriptions.iter().map(SubscriptionMutation::to_json);
            body.insert("subscription_lists".into(), subscriptions.collect());
        }
        Value::Object(body)
    }
}
