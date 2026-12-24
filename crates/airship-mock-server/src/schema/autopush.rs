//! Client messages on the autopush WebSocket.

use super::{
    Report, any_object, array, count, dictionary, filled_array, literal_true, object, one_of, text,
    uuid,
};
use serde_json::Value;

pub fn client_message(value: &Value, report: &mut Report) {
    // An empty object is a ping.
    if value.as_object().is_some_and(|members| members.is_empty()) {
        return;
    }
    object(value, report, |f| {
        f.required(
            "messageType",
            one_of(&[
                "hello",
                "register",
                "unregister",
                "ack",
                "nack",
                "broadcast_subscribe",
                "ping",
            ]),
        );
        match f.str("messageType") {
            Some("hello") => {
                f.optional("uaid", super::any_text);
                f.required("use_webpush", literal_true);
                f.optional("broadcasts", any_object);
                f.optional("channelIDs", array(uuid));
            }
            Some("register") => {
                f.required("channelID", uuid);
                f.optional("key", text);
            }
            Some("unregister") => {
                f.required("channelID", uuid);
                f.optional("code", count);
            }
            Some("ack") => f.required("updates", filled_array(acknowledgement)),
            Some("nack") => {
                f.optional("channelID", uuid);
                f.required("version", text);
                f.optional("code", count);
            }
            Some("broadcast_subscribe") => {
                f.required("broadcasts", dictionary(|_, _| {}, super::any_text));
            }
            _ => {}
        }
    });
}

fn acknowledgement(value: &Value, report: &mut Report) {
    object(value, report, |f| {
        f.required("channelID", uuid);
        f.required("version", text);
        f.optional("code", count);
    });
}
