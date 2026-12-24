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

/// What happens to one tag group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TagGroupMutation {
    /// The group ends up with exactly these tags.
    Set(BTreeSet<String>),
    Change {
        add: BTreeSet<String>,
        remove: BTreeSet<String>,
    },
}

impl TagGroupMutation {
    fn then(&mut self, later: Self) {
        match (self, later) {
            (Self::Set(tags), Self::Change { add, remove }) => {
                tags.extend(add);
                tags.retain(|tag| !remove.contains(tag));
            }
            (
                Self::Change { add, remove },
                Self::Change {
                    add: add_later,
                    remove: remove_later,
                },
            ) => {
                add.retain(|tag| !remove_later.contains(tag));
                remove.retain(|tag| !add_later.contains(tag));
                add.extend(add_later);
                remove.extend(remove_later);
            }
            (this, set @ Self::Set(_)) => *this = set,
        }
    }
}

/// The net effect of a series of tag edits, by group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TagMutations(pub BTreeMap<String, TagGroupMutation>);

impl TagMutations {
    pub(crate) fn push(&mut self, group: String, mutation: TagGroupMutation) {
        match self.0.get_mut(&group) {
            Some(earlier) => earlier.then(mutation),
            None => {
                self.0.insert(group, mutation);
            }
        }
    }

    /// The tags of `group` after these edits.
    pub(crate) fn apply_to(&self, group: &str, tags: &BTreeSet<String>) -> BTreeSet<String> {
        let mut result = TagGroupMutation::Set(tags.clone());
        if let Some(mutation) = self.0.get(group) {
            result.then(mutation.clone());
        }
        match result {
            TagGroupMutation::Set(tags) => tags,
            TagGroupMutation::Change { .. } => tags.clone(),
        }
    }

    /// The `tags` section of a request. Sections without groups are left out.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut sections = Map::new();
        let mut put = |section: &str, group: &String, tags: &BTreeSet<String>| {
            let groups = sections.entry(section).or_insert_with(|| json!({}));
            groups[group] = json!(tags);
        };
        for (group, mutation) in &self.0 {
            match mutation {
                TagGroupMutation::Set(tags) => put("set", group, tags),
                TagGroupMutation::Change { add, remove } => {
                    if !add.is_empty() {
                        put("add", group, add);
                    }
                    if !remove.is_empty() {
                        put("remove", group, remove);
                    }
                }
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
