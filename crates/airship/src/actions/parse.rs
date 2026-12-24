//! The payloads of the built-in actions.

use std::collections::BTreeSet;

use airship_analytics::CustomEvent;
use airship_channel::{AttributeValue, DEVICE_GROUP};
use airship_core::{Error, Permission, Result, config::NotificationDefaults};
use airship_push::{ActionSubject as Subject, PushMessage, PushScene};
use serde_json::{Map, Value, json};

use crate::audience::AudienceChange;

/// A string, a list of strings, or an object of tag groups per audience.
pub fn tags(value: &Value, add: bool) -> Result<Vec<AudienceChange>> {
    let change = |subject, group: &str, tags: &Value| AudienceChange::Tags {
        subject,
        add,
        group: group.to_owned(),
        tags: strings(tags),
    };
    let changes = match value {
        Value::Object(parts) => parts
            .iter()
            .flat_map(|(part, value)| match subject(part) {
                Some(subject) => value
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(group, tags)| change(subject, group, tags))
                    .collect(),
                None if part == DEVICE_GROUP => vec![change(Subject::Channel, DEVICE_GROUP, value)],
                None => Vec::new(),
            })
            .collect(),
        tags => vec![change(Subject::Channel, DEVICE_GROUP, tags)],
    };
    let changes = changes
        .into_iter()
        .filter(|change| !matches!(change, AudienceChange::Tags { tags, .. } if tags.is_empty()));
    some(changes, "tags")
}

/// A list of `{type, action, group, tags}`.
pub fn tag_changes(value: &Value) -> Result<Vec<AudienceChange>> {
    let changes = items(value).filter_map(|item| {
        let tags = strings(&item["tags"]);
        (!tags.is_empty()).then_some(AudienceChange::Tags {
            subject: subject(text(item, "type")?)?,
            add: either(text(item, "action")?, "add", "remove")?,
            group: text(item, "group")?.to_owned(),
            tags,
        })
    });
    some(changes, "tag changes")
}

/// A list of `{type, action, name, value}`, or an object of `{set, remove}` per audience.
pub fn attributes(value: &Value) -> Result<Vec<AudienceChange>> {
    let Value::Object(parts) = value else {
        let changes = items(value).filter_map(|item| {
            let is_set = either(text(item, "action")?, "set", "remove")?;
            Some(AudienceChange::Attribute {
                subject: subject(text(item, "type")?)?,
                name: text(item, "name")?.to_owned(),
                value: match is_set {
                    true => Some(attribute(&item["value"])?),
                    false => None,
                },
            })
        });
        return some(changes, "attribute changes");
    };
    let changes = parts.iter().flat_map(|(part, edits)| {
        let subject = subject(part);
        let set = edits["set"].as_object().into_iter().flatten();
        let set = set.filter_map(|(name, value)| Some((name.clone(), Some(attribute(value)?))));
        let removed = strings(&edits["remove"])
            .into_iter()
            .map(|name| (name, None));
        set.chain(removed).filter_map(move |(name, value)| {
            Some(AudienceChange::Attribute {
                subject: subject?,
                name,
                value,
            })
        })
    });
    some(changes, "attribute changes")
}

/// A list of `{type, action, list, scope}`. The scope is for contacts only.
pub fn subscriptions(value: &Value) -> Result<Vec<AudienceChange>> {
    let changes = items(value).filter_map(|item| {
        let list_id = text(item, "list")?.to_owned();
        let subscribe = either(text(item, "action")?, "subscribe", "unsubscribe")?;
        Some(match subject(text(item, "type")?)? {
            Subject::Channel => AudienceChange::ChannelList { list_id, subscribe },
            Subject::Contact => AudienceChange::ContactList {
                list_id,
                subscribe,
                scope: text(item, "scope")?.parse().ok()?,
            },
        })
    });
    some(changes, "subscription changes")
}

pub fn custom_event(value: &Value) -> Result<CustomEvent> {
    let first = |keys: [&str; 2]| {
        let found = keys.iter().find_map(|key| value.get(key));
        found.cloned().unwrap_or_default()
    };
    let mut event = CustomEvent::from_action(&json!({
        "name": first(["event_name", "name"]),
        "value": first(["event_value", "value"]),
        "properties": value["properties"],
    }))?;
    if let Some(id) = text(value, "transaction_id") {
        event = event.transaction_id(id);
    }
    if let (Some(kind), Some(id)) = (
        text(value, "interaction_type"),
        text(value, "interaction_id"),
    ) {
        event = event.interaction(kind, id);
    }
    Ok(event)
}

/// The permission behind a feature name.
pub fn feature_permission(value: &Value) -> Result<Permission> {
    match value.as_str() {
        None | Some("") => Err(invalid("a feature")),
        Some("user_notifications") => Ok(Permission::DisplayNotifications),
        Some("background_location") => Ok(Permission::Location),
        Some(name) => Ok(name.to_owned().into()),
    }
}

/// `{permission, enable_airship_usage}`.
pub fn permission_prompt(value: &Value) -> Result<(Permission, bool)> {
    let permission = text(value, "permission").ok_or_else(|| invalid("a permission"))?;
    let enable_usage = value["enable_airship_usage"].as_bool().unwrap_or_default();
    Ok((permission.to_owned().into(), enable_usage))
}

#[derive(Debug, PartialEq)]
pub enum Cancellation {
    /// Every schedule that only runs actions.
    AllActions,
    Some {
        ids: BTreeSet<String>,
        groups: BTreeSet<String>,
    },
}

/// `"all"`, or `{ids, groups}` with a string or a list in each.
pub fn cancellation(value: &Value) -> Result<Cancellation> {
    if value.as_str() == Some("all") {
        return Ok(Cancellation::AllActions);
    }
    let set = |key: &str| {
        let names = value.get(key).map(strings).unwrap_or_default();
        BTreeSet::from_iter(names)
    };
    let (ids, groups) = (set("ids"), set("groups"));
    if ids.is_empty() && groups.is_empty() {
        return Err(invalid("schedules to cancel"));
    }
    Ok(Cancellation::Some { ids, groups })
}

/// `{dsl, reporting_context}`, as in a push.
pub fn scene(value: &Value) -> Result<PushScene> {
    // The push crate only reads scenes that are part of a push.
    let push = json!({ "send_id": "", "channel_id": "", "action": { "^sc": value } });
    PushMessage::parse(push, &NotificationDefaults::default())
        .and_then(|push| push.actions.scene)
        .ok_or_else(|| invalid("scene"))
}

/// A string itself, or the string under `key`.
pub fn text_or_field<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    let found = value.as_str().or_else(|| value.get(key)?.as_str());
    found
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid(key))
}

pub fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>> {
    value.as_object().ok_or_else(|| invalid(what))
}

fn invalid(what: &str) -> Error {
    Error::InvalidValue(format!("the action names no valid {what}"))
}

/// Fails if nothing in the payload was usable. Unusable parts next to usable ones are skipped.
fn some(
    changes: impl IntoIterator<Item = AudienceChange>,
    what: &str,
) -> Result<Vec<AudienceChange>> {
    let changes = Vec::from_iter(changes);
    if changes.is_empty() {
        return Err(invalid(what));
    }
    Ok(changes)
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|text| !text.is_empty())
}

fn strings(value: &Value) -> Vec<String> {
    let single = value.as_str().into_iter();
    single
        .chain(items(value).filter_map(Value::as_str))
        .filter(|text| !text.is_empty())
        .map(Into::into)
        .collect()
}

fn subject(name: &str) -> Option<Subject> {
    match name {
        "channel" => Some(Subject::Channel),
        "contact" | "named_user" => Some(Subject::Contact),
        _ => None,
    }
}

fn either(name: &str, yes: &str, no: &str) -> Option<bool> {
    (name == yes || name == no).then_some(name == yes)
}

fn attribute(value: &Value) -> Option<AttributeValue> {
    match value {
        Value::String(text) => Some(text.as_str().into()),
        Value::Number(number) => number.as_f64().map(Into::into),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use airship_channel::Scope;

    use super::*;

    fn tags_of(subject: Subject, group: &str, tags: &[&str]) -> AudienceChange {
        AudienceChange::Tags {
            subject,
            add: true,
            group: group.into(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
        }
    }

    #[test]
    fn tags_come_as_one_as_a_list_or_by_group() {
        use Subject::{Channel, Contact};
        for (payload, expected) in [
            (json!("a"), vec![tags_of(Channel, "device", &["a"])]),
            (
                json!(["a", 1, "b"]),
                vec![tags_of(Channel, "device", &["a", "b"])],
            ),
            (
                json!({ "channel": { "x": ["a"] }, "named_user": { "y": "b" }, "device": ["c"], "?": [] }),
                vec![
                    tags_of(Channel, "x", &["a"]),
                    tags_of(Contact, "y", &["b"]),
                    tags_of(Channel, "device", &["c"]),
                ],
            ),
        ] {
            assert_eq!(tags(&payload, true), Ok(expected), "{payload}");
        }
        for payload in [json!(null), json!([]), json!({}), json!({ "channel": 1 })] {
            assert!(tags(&payload, true).is_err(), "{payload}");
        }
    }

    #[test]
    fn a_malformed_change_leaves_the_others() {
        let payload = json!([
            { "type": "channel", "action": "add", "group": "g", "tags": ["a"] },
            { "type": "channel", "action": "toggle", "group": "g", "tags": ["a"] },
            { "type": "planet", "action": "add", "group": "g", "tags": ["a"] },
            7,
        ]);
        assert_eq!(
            tag_changes(&payload),
            Ok(vec![tags_of(Subject::Channel, "g", &["a"])])
        );
    }

    #[test]
    fn attributes_come_as_a_list_or_by_audience() {
        let set = |subject, name: &str, value: AttributeValue| AudienceChange::Attribute {
            subject,
            name: name.into(),
            value: Some(value),
        };
        let removed = AudienceChange::Attribute {
            subject: Subject::Contact,
            name: "old".into(),
            value: None,
        };
        let list = json!([
            { "type": "channel", "action": "set", "name": "city", "value": "Oban" },
            { "type": "channel", "action": "set", "name": "bad", "value": [] },
            { "type": "contact", "action": "remove", "name": "old" },
        ]);
        let expected = vec![set(Subject::Channel, "city", "Oban".into()), removed];
        assert_eq!(attributes(&list), Ok(expected.clone()));
        let object = json!({
            "channel": { "set": { "city": "Oban" } },
            "named_user": { "remove": ["old"] },
        });
        assert_eq!(attributes(&object), Ok(expected));
    }

    #[test]
    fn a_contact_subscription_needs_a_scope() {
        let payload = json!([
            { "type": "contact", "action": "subscribe", "list": "news", "scope": "web" },
            { "type": "contact", "action": "subscribe", "list": "news" },
            { "type": "channel", "action": "unsubscribe", "list": "news" },
        ]);
        assert_eq!(
            subscriptions(&payload),
            Ok(vec![
                AudienceChange::ContactList {
                    list_id: "news".into(),
                    subscribe: true,
                    scope: Scope::Web,
                },
                AudienceChange::ChannelList {
                    list_id: "news".into(),
                    subscribe: false,
                },
            ])
        );
    }

    #[test]
    fn schedules_are_cancelled_by_id_and_group_or_all_at_once() {
        assert_eq!(cancellation(&json!("all")), Ok(Cancellation::AllActions));
        assert_eq!(
            cancellation(&json!({ "ids": "a", "groups": ["b", "c"] })),
            Ok(Cancellation::Some {
                ids: ["a".to_owned()].into(),
                groups: ["b".to_owned(), "c".to_owned()].into(),
            })
        );
        assert!(cancellation(&json!({})).is_err());
        assert!(cancellation(&json!("some")).is_err());
    }
}
