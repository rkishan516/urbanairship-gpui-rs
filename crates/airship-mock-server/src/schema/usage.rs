//! Metered usage. This is billing data, so it is sent even when analytics is off, but then without
//! anything that identifies the person or the message.

use super::{Report, any_object, filled_array, object, one_of, text, utc_seconds, uuid};
use serde_json::Value;

pub fn metered_usage(value: &Value, report: &mut Report) {
    object(value, report, |f| f.required("usage", filled_array(usage)));
}

fn usage(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("event_id", uuid);
        f.required("usage_type", one_of(&["web_impression"]));
        f.required("product", text);
        f.optional("occurred", utc_seconds);
        f.optional("entity_id", text);
        f.optional("reporting_context", any_object);
        f.optional("contact_id", text);
    });
}
