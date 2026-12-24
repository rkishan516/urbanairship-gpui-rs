//! Channel registration and the channel mutation batch.

use super::audience::{Target, attributes, channel_subscriptions, tags};
use super::{
    Fields, Report, absolute_url, any_object, any_text, array, boolean, dictionary, literal_true,
    object, one_of, text, utc_seconds,
};
use serde_json::Value;

const BROWSERS: &[&str] = &[
    "chrome", "edge", "firefox", "opera", "safari", "yandex", "uc", "samsung", "unknown",
];

pub fn create(value: &Value, report: &mut Report) {
    envelope(value, report, |f| {
        f.forbidden("channel_id", "is assigned by the server on create");
    });
}

pub fn update(id: &str) -> impl Fn(&Value, &mut Report) {
    move |value, report| {
        envelope(value, report, |f| {
            f.optional("channel_id", |value, report| {
                if value.as_str() != Some(id) {
                    report.expected(&format!("the channel in the path, \"{id}\""), value);
                }
            });
        });
    }
}

fn envelope(value: &Value, report: &mut Report, id_rule: impl FnOnce(&mut Fields)) {
    object(value, report, |f| {
        f.required("channel", |value, report| {
            object(value, report, |f| {
                id_rule(f);
                registration(f);
            });
        });
    });
}

fn registration(f: &mut Fields) {
    describe_device(f, true);
    f.optional("push_address", absolute_url);
    f.optional("set_tags", boolean);
    if f.is_true("set_tags") {
        f.required("tags", array(text));
    } else {
        f.forbidden("tags", "needs \"set_tags\": true");
    }

    if f.is_true("opt_in") && !f.has("push_address") {
        f.fail("\"opt_in\" is true but there is no push_address to reach");
    }
}

/// The part of a registration that web events repeat to describe their channel.
pub fn describe_device(f: &mut Fields, with_subscription: bool) {
    f.required("device_type", one_of(&["web"]));
    f.optional("opt_in", boolean);
    f.required("timezone", text);
    f.required("locale_country", any_text);
    f.required("locale_language", any_text);
    f.optional("app_version", text);
    f.required("web", |value, report| {
        object(value, report, |f| {
            f.required("web_sdk_version", text);
            f.optional("user_agent_string", text);
            f.optional("browser_name", one_of(BROWSERS));
            f.optional("browser_version", text);
            f.optional("browser_type", one_of(&["mobile", "desktop"]));
            if with_subscription {
                f.optional("subscription", subscription);
            }
            if let (Some(name), Some(version)) = (f.str("browser_name"), f.str("browser_version"))
                && !version.starts_with(&format!("{name}-"))
            {
                f.fail("\"browser_version\" must look like \"<browser_name>-<version>\"");
            }
        });
    });
}

fn subscription(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("p256dh", key_of_length(65));
        f.required("auth", key_of_length(16));
    });
}

fn key_of_length(length: usize) -> impl Fn(&Value, &mut Report) {
    move |value, report| {
        let decoded = value.as_str().and_then(crate::webpush::decode_key);
        if decoded.is_none_or(|key| key.len() != length) {
            report.expected(&format!("{length} bytes in base64url"), value);
        }
    }
}

pub fn batch(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.optional("tags", tags(Target::Channel));
        f.optional("attributes", attributes);
        f.optional("subscription_lists", channel_subscriptions);
        f.at_least_one_of(&["tags", "attributes", "subscription_lists"]);
    });
}

pub fn sms_format(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("msisdn", text);
        f.optional("sender", text);
        f.optional("prefix", text);
        f.at_least_one_of(&["sender", "prefix"]);
    });
}

/// Asks for confirmation of an address once more.
pub fn resend(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("channel_id", text);
        f.required("channel_type", one_of(&["email", "sms"]));
    });
}

pub fn restricted_email(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.optional("opt_in_mode", one_of(&["double"]));
        let double = f.has("opt_in_mode");
        f.required("channel", |value, report| {
            object(value, report, |f| {
                f.required("type", one_of(&["email"]));
                f.required("address", email_address);
                for name in [
                    "transactional_opted_in",
                    "open_tracking_opted_in",
                    "open_tracking_opted_out",
                    "click_tracking_opted_in",
                    "click_tracking_opted_out",
                ] {
                    f.optional(name, utc_seconds);
                }
                if double {
                    f.forbidden("commercial_opted_in", "contradicts double opt-in");
                } else {
                    f.optional("commercial_opted_in", utc_seconds);
                }
                locale(f);
            });
        });
        f.required("operation_metadata", |value, report| {
            object(value, report, |f| f.required("source", one_of(&["SDK"])));
        });
        f.optional("properties", any_object);
    });
}

fn email_address(value: &Value, report: &mut Report) {
    let parts = value.as_str().and_then(|address| address.split_once('@'));
    if !parts.is_some_and(|(name, domain)| !name.is_empty() && !domain.is_empty()) {
        report.expected("an email address", value);
    }
}

pub fn restricted_sms(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("msisdn", |value, report| {
            let digits = value.as_str().map(|text| text.trim_start_matches('+'));
            if !digits.is_some_and(|text| {
                !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
            }) {
                report.expected("a phone number in digits", value);
            }
        });
        f.required("sender", text);
        locale(f);
    });
}

pub fn restricted_open(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("channel", |value, report| {
            object(value, report, |f| {
                f.required("type", one_of(&["open"]));
                f.required("address", text);
                f.required("opt_in", literal_true);
                f.required("open", |value, report| {
                    object(value, report, |f| {
                        f.required("open_platform_name", text);
                        f.optional("identifiers", dictionary(|_, _| {}, any_text));
                    });
                });
                locale(f);
            });
        });
    });
}

fn locale(f: &mut Fields) {
    f.required("timezone", text);
    f.required("locale_country", any_text);
    f.required("locale_language", any_text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::validate;
    use serde_json::json;

    fn minimal() -> Value {
        json!({ "channel": {
            "device_type": "web", "opt_in": false, "timezone": "Europe/Berlin",
            "locale_country": "DE", "locale_language": "de",
            "web": { "web_sdk_version": "2.25.2" }
        }})
    }

    fn with(edit: impl FnOnce(&mut Value)) -> Value {
        let mut body = minimal();
        edit(&mut body["channel"]);
        body
    }

    #[test]
    fn the_analytics_disabled_form_is_the_smallest_valid_one() {
        assert!(validate(&minimal(), create).is_empty());
    }

    #[test]
    fn a_channel_id_is_refused_on_create_and_must_match_on_update() {
        let body = with(|channel| channel["channel_id"] = json!("one"));
        assert_eq!(
            validate(&body, create),
            ["channel: \"channel_id\" is assigned by the server on create"]
        );
        assert!(validate(&body, update("one")).is_empty());
        assert_eq!(validate(&body, update("two")).len(), 1);
    }

    #[test]
    fn opting_in_needs_an_address() {
        let body = with(|channel| channel["opt_in"] = json!(true));
        assert_eq!(validate(&body, create).len(), 1);
    }

    #[test]
    fn tags_need_the_set_tags_switch() {
        let body = with(|channel| channel["tags"] = json!(["a"]));
        assert_eq!(
            validate(&body, create),
            ["channel: \"tags\" needs \"set_tags\": true"]
        );
        let body = with(|channel| {
            channel["set_tags"] = json!(true);
            channel["tags"] = json!([]);
        });
        assert!(validate(&body, create).is_empty());
    }

    #[test]
    fn double_opt_in_excludes_a_commercial_timestamp() {
        let mut body = json!({
            "channel": {
                "type": "email", "address": "ada@example.com", "timezone": "UTC",
                "locale_country": "", "locale_language": "en",
                "commercial_opted_in": "2026-01-02T03:04:05"
            },
            "operation_metadata": { "source": "SDK" }
        });
        assert!(validate(&body, restricted_email).is_empty());
        body["opt_in_mode"] = json!("double");
        assert_eq!(
            validate(&body, restricted_email),
            ["channel: \"commercial_opted_in\" contradicts double opt-in"]
        );
    }
}
