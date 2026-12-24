//! Tag, attribute and subscription-list mutations, shared by channels, contacts and deferred
//! requests.

use super::{
    Fields, Report, anything, array, dictionary, filled_array, object, one_of, reject_duplicates,
    text, utc_seconds,
};
use serde_json::Value;

pub const SCOPES: &[&str] = &["app", "web", "email", "sms"];

/// Who the mutations are for. The two differ in the tag groups they may touch.
#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    Channel,
    Contact,
}

pub fn tags(target: Target) -> impl Fn(&Value, &mut Report) {
    move |value, report| {
        object(value, report, |f| {
            f.optional("add", dictionary(group(target), filled_array(text)));
            f.optional("remove", dictionary(group(target), filled_array(text)));
            f.optional("set", dictionary(group(target), array(text)));
            f.at_least_one_of(&["add", "remove", "set"]);
        });
        for (name, tag) in tags_in(value, "add") {
            if tags_in(value, "remove").any(|removed| removed == (name, tag)) {
                report.fail(format!(
                    "tag \"{tag}\" in group \"{name}\" is both added and removed"
                ));
            }
        }
    }
}

fn tags_in<'a>(value: &'a Value, action: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let groups = value.get(action).and_then(Value::as_object);
    groups.into_iter().flatten().flat_map(|(group, tags)| {
        let tags = tags.as_array().into_iter().flatten();
        tags.filter_map(move |tag| Some((group.as_str(), tag.as_str()?)))
    })
}

fn group(target: Target) -> impl Fn(&str, &mut Report) {
    move |name, report| {
        if name.is_empty() {
            report.fail("a tag group needs a name");
        }
        if name.starts_with("ua_") {
            report.fail("tag groups starting with \"ua_\" are reserved");
        }
        if target == Target::Contact && name == "device" {
            report.fail("the \"device\" tag group belongs to channels, not contacts");
        }
    }
}

pub fn attributes(value: &Value, report: &mut Report) {
    filled_array(attribute)(value, report);
    reject_duplicates(value, report, "key");
}

fn attribute(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("action", one_of(&["set", "remove"]));
        f.required("key", text);
        f.required("timestamp", utc_seconds);
        match f.str("action") {
            Some("remove") => f.forbidden("value", "does not belong in a remove"),
            _ => f.required("value", attribute_value),
        }
    });
}

/// Numbers and dates travel as strings.
fn attribute_value(value: &Value, report: &mut Report) {
    if !value.is_string() && !value.is_object() {
        report.expected("a string or an object", value);
    }
}

pub fn channel_subscriptions(value: &Value, report: &mut Report) {
    filled_array(|value, report| object(value, report, subscription_change))(value, report);
    reject_duplicates(value, report, "list_id");
}

pub fn contact_subscriptions(value: &Value, report: &mut Report) {
    let scoped = |value: &Value, report: &mut Report| {
        object(value, report, |f| {
            subscription_change(f);
            f.required("scope", one_of(SCOPES));
        });
    };
    filled_array(scoped)(value, report);

    let entries = value.as_array().map_or(&[][..], Vec::as_slice);
    let identity = |entry: &Value| (entry.get("list_id").cloned(), entry.get("scope").cloned());
    for (index, entry) in entries.iter().enumerate() {
        if entries[..index]
            .iter()
            .any(|earlier| identity(earlier) == identity(entry))
        {
            report.fail(format!("[{index}] repeats an earlier list_id and scope"));
        }
    }
}

fn subscription_change(f: &mut Fields) {
    f.required("action", one_of(&["subscribe", "unsubscribe"]));
    f.required("list_id", text);
    f.required("timestamp", utc_seconds);
}

/// Local changes the server has not seen yet, sent along with a deferred request.
pub fn overrides(f: &mut Fields) {
    f.optional("tag_overrides", |value, report| {
        object(value, report, |f| {
            for action in ["add", "remove", "set"] {
                f.optional(action, dictionary(|_, _| {}, array(text)));
            }
        });
    });
    f.optional("attribute_overrides", array(attribute_override));
}

fn attribute_override(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("action", one_of(&["set", "remove"]));
        f.required("key", text);
        f.optional("timestamp", utc_seconds);
        f.optional("value", anything);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::validate;
    use serde_json::json;

    const AT: &str = "2026-01-02T03:04:05";

    #[test]
    fn a_tag_cannot_be_added_and_removed_at_once() {
        let body = json!({ "add": { "crm": ["gold"] }, "remove": { "crm": ["gold", "silver"] } });
        assert_eq!(
            validate(&body, tags(Target::Contact)),
            ["body: tag \"gold\" in group \"crm\" is both added and removed"]
        );
    }

    #[test]
    fn the_device_group_is_for_channels() {
        let body = json!({ "set": { "device": [] } });
        assert!(validate(&body, tags(Target::Channel)).is_empty());
        assert_eq!(validate(&body, tags(Target::Contact)).len(), 1);
    }

    #[test]
    fn attribute_numbers_must_already_be_strings() {
        let body = json!([{ "action": "set", "key": "visits", "value": 3, "timestamp": AT }]);
        assert_eq!(
            validate(&body, attributes),
            ["[0].value: expected a string or an object, got 3"]
        );
    }

    #[test]
    fn the_same_list_may_change_in_two_scopes_but_not_twice_in_one() {
        let change = |scope: &str| json!({ "action": "subscribe", "list_id": "news", "scope": scope, "timestamp": AT });
        let distinct = json!([change("app"), change("web")]);
        assert!(validate(&distinct, contact_subscriptions).is_empty());
        let repeated = json!([change("app"), change("app")]);
        assert_eq!(validate(&repeated, contact_subscriptions).len(), 1);
    }
}
