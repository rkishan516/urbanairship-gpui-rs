//! Notification clicks and web sessions.

use super::channel::describe_device;
use super::{Report, batch, object, one_of, text, utc_seconds, uuid};
use serde_json::Value;

const MAX_EVENTS: usize = 100;

pub fn web_events(value: &Value, report: &mut Report) {
    batch(MAX_EVENTS, web_event)(value, report);
}

fn web_event(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("event_type", one_of(&["click", "session"]));
        f.required("occurred", utc_seconds);
        f.required("event_id", uuid);
        match f.str("event_type") {
            Some("click") => {
                f.required("send_id", text);
                f.forbidden("session_id", "belongs only in a session event");
            }
            _ => {
                f.optional("send_id", text);
                f.required("session_id", text);
            }
        }
        f.required("channel", |value, report| {
            object(value, report, |f| {
                f.required("channel_id", text);
                describe_device(f, false);
            });
        });
    });
}
