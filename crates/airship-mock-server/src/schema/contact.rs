//! Contact identification and the contact mutation batch.

use super::audience::{Target, attributes, contact_subscriptions, tags};
use super::{Report, filled_array, literal_true, object, one_of, text};
use serde_json::Value;

const ASSOCIATED_TYPES: &[&str] = &["web", "email", "sms", "open", "ios", "android", "amazon"];

pub fn identify(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("device_info", |value, report| {
            object(value, report, |f| {
                f.required("device_type", one_of(&["web"]));
            });
        });
        f.required("action", |value, report| {
            object(value, report, |f| {
                f.required("type", one_of(&["identify", "resolve", "reset"]));
                match f.str("type") {
                    Some("reset") => f.forbidden("contact_id", "does not belong in a reset"),
                    _ => f.optional("contact_id", text),
                }
                match f.str("type") {
                    Some("identify") => f.required("named_user_id", text),
                    _ => f.forbidden("named_user_id", "belongs only in an identify"),
                }
            });
        });
    });
}

pub fn batch(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.optional("tags", tags(Target::Contact));
        f.optional("attributes", attributes);
        f.optional("subscription_lists", contact_subscriptions);
        f.optional("associate", filled_array(association));
        f.at_least_one_of(&["tags", "attributes", "subscription_lists", "associate"]);
    });
}

fn association(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("channel_id", text);
        f.required("device_type", one_of(ASSOCIATED_TYPES));
    });
}

pub fn disassociation(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("channel_id", text);
        f.required("channel_type", one_of(ASSOCIATED_TYPES));
        f.required("opt_out", literal_true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::validate;
    use serde_json::json;

    #[test]
    fn each_identify_action_has_its_own_members() {
        let body =
            |action: Value| json!({ "device_info": { "device_type": "web" }, "action": action });
        for valid in [
            json!({ "type": "resolve" }),
            json!({ "type": "resolve", "contact_id": "c" }),
            json!({ "type": "identify", "named_user_id": "ada" }),
            json!({ "type": "reset" }),
        ] {
            assert_eq!(validate(&body(valid), identify), [""; 0]);
        }
        for wrong in [
            json!({ "type": "identify" }),
            json!({ "type": "resolve", "named_user_id": "ada" }),
            json!({ "type": "reset", "contact_id": "c" }),
            json!({ "type": "update" }),
        ] {
            assert_eq!(validate(&body(wrong.clone()), identify).len(), 1, "{wrong}");
        }
    }

    #[test]
    fn an_empty_batch_is_refused() {
        assert_eq!(validate(&json!({}), batch).len(), 1);
        assert_eq!(
            validate(&json!({ "attributes": [] }), batch),
            ["attributes: must not be empty"]
        );
    }
}
