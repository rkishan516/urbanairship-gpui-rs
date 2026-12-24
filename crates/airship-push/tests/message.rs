#![allow(clippy::unwrap_used)]

use airship_core::config::NotificationDefaults;
use airship_push::{
    ActionSubject, OpenTarget, PushActions, PushCustomEvent, PushMessage, PushScene,
    SubscriptionChange, TagChange,
};
use serde_json::{Map, Value, json};

/// `{"version":1}`, deflated without a header.
const SCENE: &str = "q1YqSy0qzszPU7IyrAUA";

fn defaults() -> NotificationDefaults {
    NotificationDefaults {
        title: Some("Example Shop".into()),
        icon: Some("https://shop.test/icon.png".into()),
        action_url: Some("https://shop.test/".into()),
    }
}

fn parse_with(mut payload: Value, defaults: &NotificationDefaults) -> PushMessage {
    payload["channel_id"] = "channel-1".into();
    payload["send_id"] = "send-1".into();
    PushMessage::parse(payload, defaults).unwrap()
}

fn parse(payload: Value) -> PushMessage {
    parse_with(payload, &defaults())
}

fn url(url: &str) -> Option<OpenTarget> {
    Some(OpenTarget::Url(url.into()))
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn reads_every_confirmed_field() {
    let payload = json!({
        "channel_id": "channel-1", "send_id": "send-1",
        "title": "Sale", "body": "Half price", "icon": "https://a.test/i", "image": "https://a.test/p",
        "require_interaction": true, "expiry": 1_800_000_000,
        "action": {"^u": "https://a.test/sale"},
        "buttons": [{"id": "yes", "label": "Yes", "icon": "https://a.test/y", "actions": {}}],
    });
    let message = PushMessage::parse(payload.clone(), &defaults()).unwrap();
    assert_eq!(message.push_id, "send-1");
    assert_eq!(message.channel_id, "channel-1");
    assert_eq!(message.title.as_deref(), Some("Sale"));
    assert_eq!(message.alert.as_deref(), Some("Half price"));
    assert_eq!(message.icon.as_deref(), Some("https://a.test/i"));
    assert_eq!(message.image.as_deref(), Some("https://a.test/p"));
    assert!(message.require_interaction);
    assert_eq!(message.actions.open, url("https://a.test/sale"));
    assert_eq!(message.button("yes").unwrap().label, "Yes");
    assert_eq!(message.raw, payload);
    assert!(!message.is_expired(1_800_000_000_000));
    assert!(message.is_expired(1_800_000_000_001));
}

#[test]
fn defaults_fill_only_what_the_push_leaves_out() {
    let bare = parse(json!({"body": "Hi"}));
    assert_eq!(bare.title.as_deref(), Some("Example Shop"));
    assert_eq!(bare.icon.as_deref(), Some("https://shop.test/icon.png"));
    assert_eq!(bare.actions.open, url("https://shop.test/"));
    assert!(!bare.require_interaction);
    assert!(!bare.is_expired(i64::MAX));

    let blank = parse(json!({"body": "Hi", "title": "", "icon": "", "expiry": 0}));
    assert_eq!(blank.title.as_deref(), Some(""));
    assert_eq!(blank.icon.as_deref(), Some("https://shop.test/icon.png"));
    assert!(!blank.is_expired(i64::MAX));

    let unconfigured = parse_with(json!({"body": "Hi"}), &NotificationDefaults::default());
    assert_eq!(unconfigured.title, None);
    assert_eq!(unconfigured.actions.open, Some(OpenTarget::App));
}

#[test]
fn a_push_without_text_is_silent() {
    assert!(parse(json!({"title": "Unseen"})).is_silent());
    assert!(parse(json!({"body": ""})).is_silent());
    assert!(!parse(json!({"body": "Hi"})).is_silent());
}

#[test]
fn payloads_from_other_senders_are_not_airship_pushes() {
    for payload in [
        json!(null),
        json!("text"),
        json!([]),
        json!({"body": "Hi"}),
        json!({"body": "Hi", "send_id": "s"}),
        json!({"body": "Hi", "channel_id": "c", "send_id": 7}),
    ] {
        assert_eq!(
            PushMessage::parse(payload.clone(), &defaults()),
            None,
            "{payload}"
        );
    }
}

#[test]
fn a_malformed_field_does_not_spoil_the_rest() {
    let message = parse(json!({
        "body": "Hi", "title": 7, "icon": {}, "image": [], "require_interaction": "yes",
        "expiry": "soon", "action": "none", "extra": [],
        "buttons": [null, {"id": "no-label"}, {"id": "ok", "label": "OK", "actions": 3}],
    }));
    assert_eq!(message.alert.as_deref(), Some("Hi"));
    assert_eq!(message.title.as_deref(), Some("Example Shop"));
    assert!(!message.require_interaction);
    assert_eq!(message.expires_at_ms, None);
    assert_eq!(message.buttons.len(), 1);
    assert_eq!(
        message.button("ok").unwrap().actions,
        PushActions::default()
    );
}

#[test]
fn body_clicks_open_the_first_url_present() {
    let open = |action| parse(json!({"action": action})).actions.open;
    assert_eq!(open(json!({"^p_a": "p", "^d_a": "d", "^u": "u"})), url("u"));
    assert_eq!(open(json!({"^p_a": "p", "^d_a": "d", "^u": ""})), url("d"));
    assert_eq!(open(json!({"^p_a": "p"})), url("p"));
    assert_eq!(open(json!({"^+t": "x"})), url("https://shop.test/"));
}

#[test]
fn body_and_button_actions_differ_only_in_their_keys() {
    let tags = json!([
        {"type": "channel", "action": "add", "tags": ["a", "b"]},
        {"type": "contact", "action": "remove", "group": "loyalty", "tags": "gold"},
        {"type": "galaxy", "action": "add", "tags": ["c"]},
    ]);
    let lists = json!([
        {"type": "channel", "action": "subscribe", "list": "news"},
        {"type": "contact", "action": "unsubscribe", "list": "news", "scope": "email"},
        {"type": "contact", "action": "subscribe", "list": "no-scope"},
    ]);
    let event = json!({"name": "tapped", "value": 1.5, "properties": {"k": 1}});
    let scene = json!({"dsl": SCENE, "reporting_context": {"id": 1}});
    let message = parse(json!({
        "action": {
            "^u": "https://a.test/", "^+t": "vip", "^-t": ["old", 5, "older"],
            "^t": tags, "^sl": lists, "^+e": event, "^sc": scene,
        },
        "buttons": [{"id": "b", "label": "B", "actions": {
            "open": {"type": "url", "content": "https://a.test/"},
            "add_tag": "vip", "remove_tag": ["old", 5, "older"],
            "tag_action": tags, "subscription_list": lists,
            "add_custom_event": event, "scene_action": scene,
        }}],
    }));
    let expected = PushActions {
        open: url("https://a.test/"),
        add_tags: vec!["vip".into()],
        remove_tags: vec!["old".into(), "older".into()],
        tag_changes: vec![
            TagChange {
                subject: ActionSubject::Channel,
                add: true,
                group: "device".into(),
                tags: vec!["a".into(), "b".into()],
            },
            TagChange {
                subject: ActionSubject::Contact,
                add: false,
                group: "loyalty".into(),
                tags: vec!["gold".into()],
            },
        ],
        subscription_changes: vec![
            SubscriptionChange {
                subject: ActionSubject::Channel,
                subscribe: true,
                list_id: "news".into(),
                scope: None,
            },
            SubscriptionChange {
                subject: ActionSubject::Contact,
                subscribe: false,
                list_id: "news".into(),
                scope: Some("email".into()),
            },
        ],
        custom_event: Some(PushCustomEvent {
            name: "tapped".into(),
            value: Some(1.5),
            properties: object(json!({"k": 1})),
        }),
        scene: Some(PushScene {
            layout: json!({"version": 1}),
            reporting_context: Some(json!({"id": 1})),
        }),
    };
    assert_eq!(message.actions, expected);
    assert_eq!(message.button("b").unwrap().actions, expected);
}

#[test]
fn a_button_opens_the_app_only_when_asked_or_to_show_a_scene() {
    let open = |actions| {
        let message = parse(json!({"buttons": [{"id": "b", "label": "B", "actions": actions}]}));
        message.button("b").unwrap().actions.open.clone()
    };
    assert_eq!(
        open(json!({"open": {"type": "home"}})),
        url("https://shop.test/")
    );
    assert_eq!(
        open(json!({"scene_action": {"dsl": SCENE}})),
        url("https://shop.test/")
    );
    assert_eq!(open(json!({"add_tag": "x"})), None);
    assert_eq!(open(json!({"open": {"type": "url"}})), None);
}

#[test]
fn an_unreadable_scene_is_left_out() {
    for dsl in [json!(null), json!("%%"), json!("AAAA"), json!("q1YqSy0q")] {
        let message = parse(json!({"action": {"^+t": "kept", "^sc": {"dsl": dsl}}}));
        assert_eq!(message.actions.scene, None, "{dsl}");
        assert_eq!(message.actions.add_tags, ["kept"]);
    }
}

#[test]
fn unconfirmed_fields_are_read_under_either_name() {
    let message = parse(json!({"extra": {"k": "v"}, "tag": "t", "in_app": {"a": 1}}));
    assert_eq!(message.extras, object(json!({"k": "v"})));
    assert_eq!(message.tag.as_deref(), Some("t"));
    assert_eq!(message.in_app_message, Some(json!({"a": 1})));
    let message = parse(json!({"extras": {"k": "v"}, "in_app_message": {"a": 1}}));
    assert_eq!(message.extras, object(json!({"k": "v"})));
    assert_eq!(message.in_app_message, Some(json!({"a": 1})));
}
