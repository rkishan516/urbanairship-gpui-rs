//! Requests the client sends to URLs it found in remote data: deferred flags, deferred
//! automations and the additional audience check.

use super::{Report, any_object, any_text, anything, boolean, number, object, one_of, text};
use super::{absolute_url, audience::overrides};
use serde_json::Value;

pub fn flag(value: &Value, report: &mut Report) {
    evaluation(value, report, false);
}

pub fn automation(value: &Value, report: &mut Report) {
    evaluation(value, report, true);
}

fn evaluation(value: &Value, report: &mut Report, in_app: bool) {
    object(value, report, |f| {
        f.required("platform", one_of(&["web"]));
        f.required("channel_id", text);
        f.optional("contact_id", text);
        overrides(f);
        f.required("state_overrides", |value, report| {
            object(value, report, |f| {
                f.required("notification_opt_in", boolean);
                f.optional("app_version", any_text);
                f.required("sdk_version", text);
                if in_app {
                    f.optional("locale_country", text);
                    f.optional("locale_language", text);
                }
            });
        });
        if in_app {
            f.optional("trigger", |value, report| {
                object(value, report, |f| {
                    f.required("type", text);
                    f.required("goal", number);
                    f.optional("event", anything);
                });
            });
        }
    });
}

pub fn audience_check(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("channel_id", text);
        f.required("contact_id", text);
        f.optional("named_user_id", text);
        f.required("url", absolute_url);
        f.optional("context", any_object);
    });
}
