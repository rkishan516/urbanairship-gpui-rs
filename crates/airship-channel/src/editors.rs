//! Builders that collect edits and queue them in one step.
//!
//! An invalid edit is reported by `apply`, and then none of the edits are queued.

use std::sync::Arc;

use airship_core::{Error, Result, clock::iso8601};
use serde_json::{Map, Value, json};

use crate::{
    edits::{
        AttributeMutation, AudienceEdits, DEVICE_GROUP, Scope, SubscriptionAction,
        SubscriptionMutation, TagGroupChange, TagGroupMutation, TagMutations, distinct,
    },
    engine::Owner,
};

const RESERVED_GROUP_PREFIX: &str = "ua_";
const JSON_EXPIRY_KEY: &str = "exp";
const MAX_JSON_LIFETIME_MS: i64 = 731 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Channel,
    Contact,
}

/// Edits collected so far, or the first mistake made while collecting them.
struct Draft {
    owner: Arc<Owner>,
    target: Target,
    now_ms: i64,
    edits: Result<AudienceEdits>,
}

impl Draft {
    fn new(owner: Arc<Owner>, target: Target) -> Self {
        Self {
            now_ms: owner.engine.core.clock.now_ms(),
            owner,
            target,
            edits: Ok(AudienceEdits::default()),
        }
    }

    fn push(&mut self, edit: Result<AudienceEdits>) {
        if let Ok(edits) = &mut self.edits {
            match edit {
                Ok(edit) => edits.merge(edit),
                Err(error) => self.edits = Err(error),
            }
        }
    }

    fn apply(self) -> Result<()> {
        let edits = Some(self.edits?);
        match self.target {
            Target::Channel => self.owner.engine.queue_edits(edits, None),
            Target::Contact => self.owner.engine.queue_edits(None, edits),
        }
    }
}

/// Edits tag groups. Get one from `Channel::edit_tags` or `Contact::edit_tags`.
#[must_use = "edits are discarded until `apply` is called"]
pub struct TagEditor(Draft);

impl TagEditor {
    pub(crate) fn new(owner: Arc<Owner>, target: Target) -> Self {
        Self(Draft::new(owner, target))
    }

    pub fn add<T: Into<String>>(self, group: &str, tags: impl IntoIterator<Item = T>) -> Self {
        self.push(group, tags, |add| TagGroupMutation {
            change: TagGroupChange {
                add,
                ..TagGroupChange::default()
            },
            ..TagGroupMutation::default()
        })
    }

    pub fn remove<T: Into<String>>(self, group: &str, tags: impl IntoIterator<Item = T>) -> Self {
        self.push(group, tags, |remove| TagGroupMutation {
            change: TagGroupChange {
                remove,
                ..TagGroupChange::default()
            },
            ..TagGroupMutation::default()
        })
    }

    /// Replaces every tag in `group`.
    pub fn set<T: Into<String>>(self, group: &str, tags: impl IntoIterator<Item = T>) -> Self {
        self.push(group, tags, |tags| TagGroupMutation {
            set: Some(tags),
            ..TagGroupMutation::default()
        })
    }

    /// Stores the edits durably. Delivery happens in the background.
    pub fn apply(self) -> Result<()> {
        self.0.apply()
    }

    fn push<T: Into<String>>(
        mut self,
        group: &str,
        tags: impl IntoIterator<Item = T>,
        mutation: impl FnOnce(Vec<String>) -> TagGroupMutation,
    ) -> Self {
        let mutation = mutation(distinct(tags.into_iter().map(Into::into)));
        let edit = validate_group(group, self.0.target).map(|()| {
            let mut tags = TagMutations::default();
            if mutation != TagGroupMutation::default() {
                tags.push(group.to_owned(), mutation);
            }
            AudienceEdits {
                tags,
                ..AudienceEdits::default()
            }
        });
        self.0.push(edit);
        self
    }
}

fn validate_group(group: &str, target: Target) -> Result<()> {
    not_blank(group, "tag group")?;
    let reserved = group.starts_with(RESERVED_GROUP_PREFIX)
        || (target == Target::Contact && group == DEVICE_GROUP);
    if reserved {
        return Err(Error::Validation(format!(
            "tag group {group:?} is reserved"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub enum AttributeValue {
    String(String),
    /// Must be finite.
    Number(f64),
    /// Milliseconds since the Unix epoch.
    Date(i64),
}

impl From<&str> for AttributeValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for AttributeValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<f64> for AttributeValue {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<i32> for AttributeValue {
    fn from(value: i32) -> Self {
        Self::Number(value.into())
    }
}

impl AttributeValue {
    fn into_wire(self) -> Result<Value> {
        Ok(Value::String(match self {
            Self::String(value) => value,
            // Adding zero turns negative zero into zero.
            Self::Number(value) if value.is_finite() => (value + 0.0).to_string(),
            Self::Number(value) => {
                return Err(Error::InvalidValue(format!(
                    "attribute number {value} is not finite"
                )));
            }
            Self::Date(ms) => iso8601(ms),
        }))
    }
}

/// Edits attributes. Get one from `Channel::edit_attributes` or `Contact::edit_attributes`.
#[must_use = "edits are discarded until `apply` is called"]
pub struct AttributeEditor(Draft);

impl AttributeEditor {
    pub(crate) fn new(owner: Arc<Owner>, target: Target) -> Self {
        Self(Draft::new(owner, target))
    }

    pub fn set(self, attribute: &str, value: impl Into<AttributeValue>) -> Self {
        let value = value.into();
        let edit = attribute_name(attribute)
            .and_then(|()| value.into_wire())
            .map(|value| (attribute.to_owned(), Some(value)));
        self.push(edit)
    }

    /// Sets one instance of a JSON attribute, optionally only until `expires_at_ms`.
    ///
    /// `value` must not be empty and must not use the reserved key `exp`. The expiry must be in
    /// the future and at most 731 days away.
    pub fn set_json(
        self,
        attribute: &str,
        instance_id: &str,
        value: Map<String, Value>,
        expires_at_ms: Option<i64>,
    ) -> Self {
        let now_ms = self.0.now_ms;
        let edit = json_key(attribute, instance_id).and_then(|key| {
            let value = json_value(value, expires_at_ms, now_ms)?;
            Ok((key, Some(value)))
        });
        self.push(edit)
    }

    pub fn remove(self, attribute: &str) -> Self {
        let edit = attribute_name(attribute).map(|()| (attribute.to_owned(), None));
        self.push(edit)
    }

    pub fn remove_json(self, attribute: &str, instance_id: &str) -> Self {
        let edit = json_key(attribute, instance_id).map(|key| (key, None));
        self.push(edit)
    }

    /// Stores the edits durably. Delivery happens in the background.
    pub fn apply(self) -> Result<()> {
        self.0.apply()
    }

    fn push(mut self, edit: Result<(String, Option<Value>)>) -> Self {
        let timestamp_ms = self.0.now_ms;
        self.0.push(edit.map(|(key, value)| AudienceEdits {
            attributes: vec![AttributeMutation {
                key,
                value,
                timestamp_ms,
            }],
            ..AudienceEdits::default()
        }));
        self
    }
}

fn attribute_name(name: &str) -> Result<()> {
    not_blank(name, "attribute name")?;
    if name.contains('#') {
        return Err(Error::Validation(format!(
            "attribute name {name:?} contains `#`, which separates JSON instance ids"
        )));
    }
    Ok(())
}

fn json_key(attribute: &str, instance_id: &str) -> Result<String> {
    attribute_name(attribute)?;
    attribute_name(instance_id)?;
    Ok(format!("{attribute}#{instance_id}"))
}

fn json_value(
    mut value: Map<String, Value>,
    expires_at_ms: Option<i64>,
    now_ms: i64,
) -> Result<Value> {
    if value.is_empty() {
        return Err(Error::Validation("a JSON attribute needs a value".into()));
    }
    if value.contains_key(JSON_EXPIRY_KEY) {
        return Err(Error::Validation(format!(
            "`{JSON_EXPIRY_KEY}` is reserved in JSON attributes"
        )));
    }
    if let Some(expiry) = expires_at_ms {
        if expiry <= now_ms || expiry > now_ms + MAX_JSON_LIFETIME_MS {
            return Err(Error::Validation(
                "a JSON attribute must expire within the next 731 days".into(),
            ));
        }
        value.insert(JSON_EXPIRY_KEY.into(), json!(expiry / 1000));
    }
    Ok(Value::Object(value))
}

/// Edits the subscription lists of the channel.
#[must_use = "edits are discarded until `apply` is called"]
pub struct SubscriptionListEditor(Draft);

impl SubscriptionListEditor {
    pub(crate) fn new(owner: Arc<Owner>) -> Self {
        Self(Draft::new(owner, Target::Channel))
    }

    pub fn subscribe(mut self, list_id: &str) -> Self {
        self.0
            .push_subscription(SubscriptionAction::Subscribe, list_id, None);
        self
    }

    pub fn unsubscribe(mut self, list_id: &str) -> Self {
        self.0
            .push_subscription(SubscriptionAction::Unsubscribe, list_id, None);
        self
    }

    /// Stores the edits durably. Delivery happens in the background.
    pub fn apply(self) -> Result<()> {
        self.0.apply()
    }

    /// Like [`Self::apply`], for edits of the channel and the contact that belong together. If
    /// one of them is not allowed or cannot be stored, neither is queued.
    pub fn apply_together(self, contact: ScopedSubscriptionListEditor) -> Result<()> {
        let is_edited = |edits: &AudienceEdits| !edits.is_empty();
        let contact = Some(contact.0.edits?).filter(is_edited);
        self.0
            .owner
            .engine
            .queue_edits(Some(self.0.edits?), contact)
    }
}

/// Edits the subscription lists of the contact, per kind of channel.
#[must_use = "edits are discarded until `apply` is called"]
pub struct ScopedSubscriptionListEditor(Draft);

impl ScopedSubscriptionListEditor {
    pub(crate) fn new(owner: Arc<Owner>) -> Self {
        Self(Draft::new(owner, Target::Contact))
    }

    pub fn subscribe(mut self, list_id: &str, scope: Scope) -> Self {
        self.0
            .push_subscription(SubscriptionAction::Subscribe, list_id, Some(scope));
        self
    }

    pub fn unsubscribe(mut self, list_id: &str, scope: Scope) -> Self {
        self.0
            .push_subscription(SubscriptionAction::Unsubscribe, list_id, Some(scope));
        self
    }

    /// Stores the edits durably. Delivery happens in the background.
    pub fn apply(self) -> Result<()> {
        self.0.apply()
    }
}

impl Draft {
    fn push_subscription(
        &mut self,
        action: SubscriptionAction,
        list_id: &str,
        scope: Option<Scope>,
    ) {
        let edit = not_blank(list_id, "list id").map(|()| AudienceEdits {
            subscriptions: vec![SubscriptionMutation {
                action,
                list_id: list_id.to_owned(),
                scope,
                timestamp_ms: self.now_ms,
            }],
            ..AudienceEdits::default()
        });
        self.push(edit);
    }
}

fn not_blank(value: &str, what: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::Validation(format!("{what} must not be blank")));
    }
    Ok(())
}
