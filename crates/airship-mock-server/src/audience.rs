//! Tags, attributes and subscription lists as the server stores them, and the changes clients send.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub type Tags = BTreeMap<String, BTreeSet<String>>;
pub type Attributes = BTreeMap<String, Value>;

/// The tag group that a channel registration's own `tags` member writes to.
pub const DEVICE_GROUP: &str = "device";

/// A validated channel or contact batch. Changes apply in arrival order, timestamps are ignored.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Batch {
    pub tags: TagChanges,
    pub attributes: Vec<AttributeChange>,
    pub subscription_lists: Vec<ListChange>,
    pub associate: Vec<AssociatedChannel>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct TagChanges {
    set: Tags,
    add: Tags,
    remove: Tags,
}

impl TagChanges {
    pub fn apply(self, tags: &mut Tags) {
        tags.extend(self.set);
        for (group, added) in self.add {
            tags.entry(group).or_default().extend(added);
        }
        for (group, removed) in self.remove {
            if let Some(current) = tags.get_mut(&group) {
                current.retain(|tag| !removed.contains(tag));
            }
        }
        tags.retain(|_, group| !group.is_empty());
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum AttributeChange {
    Set { key: String, value: Value },
    Remove { key: String },
}

impl AttributeChange {
    pub fn apply(self, attributes: &mut Attributes) {
        match self {
            Self::Set { key, value } => attributes.insert(key, value),
            Self::Remove { key } => attributes.remove(&key),
        };
    }
}

#[derive(Deserialize)]
pub struct ListChange {
    pub action: ListAction,
    pub list_id: String,
    #[serde(default)]
    pub scope: String,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListAction {
    Subscribe,
    Unsubscribe,
}

/// A channel that belongs to a contact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssociatedChannel {
    pub channel_id: String,
    pub device_type: String,
}
