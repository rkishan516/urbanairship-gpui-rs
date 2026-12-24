//! The analytics batch and the event types that are not about in-app messages.

use super::in_app_events::in_app_event;
use super::{
    Fields, Report, any_object, any_text, anything, batch, boolean, epoch_seconds, number, object,
    text, text_up_to, uuid,
};
use serde_json::Value;

const MAX_EVENTS: usize = 100;
const MAX_PROPERTIES_CHARS: usize = 32_768;
const MAX_IDENTIFIERS: usize = 20;

pub fn analytics(value: &Value, report: &mut Report) {
    batch(MAX_EVENTS, event)(value, report);
}

fn event(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("event_id", uuid);
        f.required("time", epoch_seconds);
        f.required("type", text);
        let Some(kind) = f.str("type") else {
            return f.required("data", any_object);
        };
        f.required("data", |data, report| event_data(kind, data, report));
    });
}

fn event_data(kind: &str, data: &Value, report: &mut Report) {
    if kind == "associate_identifiers" {
        return associated_identifiers(data, report);
    }
    object(data, report, |f| {
        origin(f);
        match kind {
            "screen_tracking" => screen_tracking(f),
            "enhanced_custom_event" => custom_event(f),
            "feature_flag_interaction" => flag_interaction(f),
            _ if in_app_event(kind, f) => {}
            _ => f.fail(format!("unknown event type \"{kind}\"")),
        }
    });
}

/// Members every event carries to say where it came from.
fn origin(f: &mut Fields) {
    f.required("source", super::one_of(&["urban-airship"]));
    f.required("device", |value, report| {
        object(value, report, |f| {
            f.required("channel_id", text);
            f.optional("contact_id", text);
        });
    });
    f.required("locale", |value, report| {
        object(value, report, |f| {
            f.optional("language", any_text);
            f.optional("country", any_text);
        });
    });
    f.optional("session_id", text);
}

fn screen_tracking(f: &mut Fields) {
    f.required("screen", text);
    f.required("entered_time", epoch_seconds);
    f.required("exited_time", epoch_seconds);
    f.required("duration", epoch_seconds);
}

fn custom_event(f: &mut Fields) {
    f.required("event_name", text_up_to(255));
    f.optional("event_value", number);
    f.optional("properties", |value, report| {
        any_object(value, report);
        let length = value.to_string().chars().count();
        if length > MAX_PROPERTIES_CHARS {
            report.fail(format!(
                "is {length} characters of JSON, the limit is {MAX_PROPERTIES_CHARS}"
            ));
        }
    });
    for name in [
        "interaction_id",
        "interaction_type",
        "transaction_id",
        "conversion_send_id",
        "conversion_metadata",
    ] {
        f.optional(name, text_up_to(255));
    }
}

fn flag_interaction(f: &mut Fields) {
    f.required("flag_name", text);
    f.required("eligible", boolean);
    f.required("reporting_metadata", anything);
    f.optional(
        "superseded_reporting_metadata",
        super::filled_array(anything),
    );
}

fn associated_identifiers(value: &Value, report: &mut Report) {
    let limit = text_up_to(255);
    super::dictionary(
        |key, report| limit(&Value::from(key), report),
        text_up_to(255),
    )(value, report);
    if let Some(members) = value.as_object().filter(|map| map.len() > MAX_IDENTIFIERS) {
        report.fail(format!(
            "holds {} identifiers, the limit is {MAX_IDENTIFIERS}",
            members.len()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::validate;
    use serde_json::json;

    fn event_of(kind: &str, members: Value) -> Value {
        let mut data = json!({
            "source": "urban-airship",
            "device": { "channel_id": "ch" },
            "locale": { "language": "en" }
        });
        for (name, value) in members.as_object().unwrap() {
            data[name] = value.clone();
        }
        json!([{
            "type": kind,
            "event_id": "0b0e6b0a-9d64-4a55-8df2-0a4d9d3a3c55",
            "time": "1767323045.123",
            "data": data
        }])
    }

    #[test]
    fn a_custom_event_is_checked_against_its_limits() {
        let ok = event_of(
            "enhanced_custom_event",
            json!({ "event_name": "cart", "event_value": 12_500_000 }),
        );
        assert_eq!(validate(&ok, analytics), [""; 0]);

        let long = event_of(
            "enhanced_custom_event",
            json!({ "event_name": "x".repeat(256), "properties": { "a": "x".repeat(32_768) } }),
        );
        assert_eq!(
            validate(&long, analytics),
            [
                "[0].data.event_name: is 256 characters long, the limit is 255",
                "[0].data.properties: is 32776 characters of JSON, the limit is 32768",
            ]
        );
    }

    #[test]
    fn an_unknown_event_type_is_named() {
        let problems = validate(&event_of("app_foreground", json!({})), analytics);
        assert_eq!(
            problems,
            ["[0].data: unknown event type \"app_foreground\""]
        );
    }

    #[test]
    fn identifiers_are_a_flat_map_of_at_most_twenty() {
        let body = |count: usize| {
            let data: serde_json::Map<_, _> = (0..count)
                .map(|index| (format!("key{index}"), json!("value")))
                .collect();
            json!([{
                "type": "associate_identifiers",
                "event_id": "0b0e6b0a-9d64-4a55-8df2-0a4d9d3a3c55",
                "time": "1767323045.123",
                "data": data
            }])
        };
        assert!(validate(&body(20), analytics).is_empty());
        assert_eq!(validate(&body(21), analytics).len(), 1);
    }

    #[test]
    fn at_most_one_hundred_events_travel_together() {
        let one = event_of("enhanced_custom_event", json!({ "event_name": "e" }));
        let body = Value::from(vec![one[0].clone(); 101]);
        assert_eq!(
            validate(&body, analytics),
            ["body: holds 101 items, the limit is 100"]
        );
    }
}
