//! Tag, attribute and subscription edits: collapsing, wire format and delivery.

#![allow(clippy::unwrap_used)]

mod support;

use airship_channel::Scope;
use airship_core::{
    Error, Feature, MemoryStorage, Storage,
    seams::Identity,
    testing::{TEST_EPOCH_MS, test_config},
};
use serde_json::{Map, Value, json};
use support::{CHANNEL_EDITS, Session, settle};

const NOW: &str = "2026-01-01T00:00:00";
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

#[tokio::test]
async fn edits_made_before_the_channel_exists_go_out_as_one_request() {
    let session = Session::new();
    let channel = &session.identity.channel;
    let tags = channel.edit_tags();
    tags.add("loyalty", ["gold", "silver"])
        .remove("loyalty", ["silver"])
        .set("interests", ["rust"])
        .apply()
        .unwrap();
    let tags = channel.edit_tags();
    tags.add("interests", ["gpui"])
        .remove("interests", ["rust"])
        .apply()
        .unwrap();
    let attributes = channel.edit_attributes();
    attributes
        .set("name", "Ann")
        .set("age", 41)
        .set("ratio", 0.1)
        .set("large", 1e21)
        .remove("name")
        .set(
            "born",
            airship_channel::AttributeValue::Date(TEST_EPOCH_MS - DAY_MS),
        )
        .apply()
        .unwrap();
    let lists = channel.subscriptions().edit();
    lists
        .subscribe("news")
        .subscribe("offers")
        .unsubscribe("news")
        .apply()
        .unwrap();

    channel.create().await.unwrap();
    session.pass(1).await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS),
        [json!({
            "tags": {
                "add": { "loyalty": ["gold"], "interests": ["gpui"] },
                "remove": { "loyalty": ["silver"], "interests": ["rust"] },
                "set": { "interests": ["rust"] },
            },
            "attributes": [
                { "action": "set", "key": "age", "value": "41", "timestamp": NOW },
                { "action": "set", "key": "ratio", "value": "0.1", "timestamp": NOW },
                { "action": "set", "key": "large", "value": "1000000000000000000000",
                  "timestamp": NOW },
                { "action": "remove", "key": "name", "timestamp": NOW },
                { "action": "set", "key": "born", "value": "2025-12-31T00:00:00",
                  "timestamp": NOW },
            ],
            "subscription_lists": [
                { "action": "subscribe", "list_id": "offers", "timestamp": NOW },
                { "action": "unsubscribe", "list_id": "news", "timestamp": NOW },
            ],
        })]
    );
}

/// The Web SDK 2.25.2 does the same with edits that follow each other within 500 ms.
#[tokio::test]
async fn edits_in_a_row_go_out_together_half_a_second_after_the_last() {
    let session = Session::with_channel().await;
    let (channel, contact) = (&session.identity.channel, &session.identity.contact);
    for tag in ["a", "b", "c"] {
        session.pass_ms(300).await;
        channel.edit_tags().add("device", [tag]).apply().unwrap();
        contact.edit_tags().add("crm", [tag]).apply().unwrap();
    }
    session.pass_ms(499).await;
    assert_eq!(session.trace(), Vec::<String>::new());

    session.pass_ms(1).await;
    let all = |group: &str| json!({ "tags": { "add": { group: ["a", "b", "c"] } } });
    assert_eq!(session.bodies(CHANNEL_EDITS), [all("device")]);
    assert_eq!(session.bodies("/api/contacts/anon"), [all("crm")]);
}

#[tokio::test]
async fn edits_that_nothing_can_join_do_not_wait() {
    let session = Session::with_channel().await;
    let (channel, contact) = (&session.identity.channel, &session.identity.contact);
    channel.edit_tags().add("device", ["a"]).apply().unwrap();
    contact.edit_tags().add("crm", ["a"]).apply().unwrap();
    contact.identify("ann").await.unwrap();
    assert_eq!(session.trace(), ["POST /api/contacts/anon", "identify"]);

    contact.edit_tags().add("crm", ["b"]).apply().unwrap();
    session.identity.flush().await.unwrap();
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 1);
    assert_eq!(session.sent("/api/contacts/contact-ann").len(), 1);
}

/// The requests are the ones of the Web SDK 2.25.2 for the same calls.
#[tokio::test]
async fn edits_of_one_group_keep_the_order_of_the_app_and_collapse_as_on_the_web() {
    type Edit = (&'static str, &'static [&'static str]);
    let cases: [(&[Edit], Value, &[&str]); 9] = [
        (
            &[("add", &["b", "a", "b"])],
            json!({ "add": { "device": ["b", "a"] } }),
            &["a", "b"],
        ),
        (
            &[("add", &["b", "a"]), ("add", &["c", "b"])],
            json!({ "add": { "device": ["b", "a", "c"] } }),
            &["a", "b", "c"],
        ),
        (
            &[("add", &["b", "a"]), ("remove", &["a", "z"])],
            json!({ "add": { "device": ["b"] }, "remove": { "device": ["a", "z"] } }),
            &["b"],
        ),
        (
            &[("add", &["b", "a"]), ("set", &["d", "c"])],
            json!({ "set": { "device": ["d", "c"] } }),
            &["c", "d"],
        ),
        (
            &[("add", &["a"]), ("set", &[])],
            json!({ "set": { "device": [] } }),
            &[],
        ),
        (
            &[("remove", &["a", "b"]), ("add", &["a"])],
            json!({ "add": { "device": ["a"] }, "remove": { "device": ["b"] } }),
            &["a"],
        ),
        (
            &[("set", &["a", "b"]), ("set", &["b", "a"])],
            json!({ "set": { "device": ["b", "a"] } }),
            &["a", "b"],
        ),
        (
            &[("set", &["b", "a"]), ("remove", &["b", "x"])],
            json!({ "remove": { "device": ["b", "x"] }, "set": { "device": ["b", "a"] } }),
            &["a"],
        ),
        (
            &[
                ("set", &["d", "c"]),
                ("add", &["b", "d"]),
                ("remove", &["c"]),
            ],
            json!({
                "add": { "device": ["b", "d"] },
                "remove": { "device": ["c"] },
                "set": { "device": ["d", "c"] },
            }),
            &["b", "d"],
        ),
    ];
    for (edits, expected, device_tags) in cases {
        let session = Session::new();
        let channel = &session.identity.channel;
        for (action, tags) in edits {
            let editor = channel.edit_tags();
            let tags = tags.iter().copied();
            let editor = match *action {
                "add" => editor.add("device", tags),
                "remove" => editor.remove("device", tags),
                _ => editor.set("device", tags),
            };
            editor.apply().unwrap();
        }
        channel.create().await.unwrap();
        session.pass(1).await;
        let sent = session.bodies(CHANNEL_EDITS);
        assert_eq!(sent, [json!({ "tags": expected })], "{edits:?}");
        let known = session.identity.device_tags();
        assert_eq!(Vec::from_iter(known), device_tags, "{edits:?}");
    }
}

#[tokio::test]
async fn tag_edits_stored_by_an_earlier_version_are_still_sent() {
    let storage = MemoryStorage::default();
    let queued = |seq: u64, tags: Value| json!({ "seq": seq, "op": { "tags": tags } });
    let record = json!({
        "id": "channel-1",
        "edits": [
            queued(1, json!({ "device": { "change": { "add": ["a"], "remove": ["b"] } } })),
            queued(2, json!({ "device": { "set": ["c"] } })),
        ],
    });
    storage.set("channel.registration", record).unwrap();

    let session = Session::with(test_config(), storage);
    settle().await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS),
        [
            json!({ "tags": { "add": { "device": ["a"] }, "remove": { "device": ["b"] } } }),
            json!({ "tags": { "set": { "device": ["c"] } } }),
        ]
    );
}

#[tokio::test]
async fn json_attributes_are_kept_per_instance() {
    let session = Session::with_channel().await;
    let editor = session.identity.channel.edit_attributes();
    let expiry = TEST_EPOCH_MS + DAY_MS;
    editor
        .set_json(
            "booking",
            "42",
            object(json!({ "city": "Graz" })),
            Some(expiry),
        )
        .set_json("booking", "43", object(json!({ "city": "Wien" })), None)
        .remove_json("booking", "44")
        .apply()
        .unwrap();
    session.pass(1).await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS)[0]["attributes"],
        json!([
            { "action": "set", "key": "booking#42", "timestamp": NOW,
              "value": { "city": "Graz", "exp": expiry / 1000 } },
            { "action": "set", "key": "booking#43", "timestamp": NOW,
              "value": { "city": "Wien" } },
            { "action": "remove", "key": "booking#44", "timestamp": NOW },
        ])
    );
}

#[tokio::test]
async fn one_invalid_edit_rejects_the_whole_batch() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    let contact = &session.identity.contact;
    let valid = object(json!({ "a": 1 }));
    let attributes = || channel.edit_attributes().set("fine", "x");
    let outcomes = [
        channel
            .edit_tags()
            .add("ok", ["x"])
            .add("ua_x", ["y"])
            .apply(),
        channel.edit_tags().add(" ", ["y"]).apply(),
        contact.edit_tags().add("device", ["y"]).apply(),
        channel.subscriptions().edit().subscribe("").apply(),
        attributes().set("", "x").apply(),
        attributes().set("a#b", "x").apply(),
        attributes().set("n", f64::NAN).apply(),
        attributes().set("n", f64::INFINITY).apply(),
        attributes().set_json("a", "1", Map::new(), None).apply(),
        attributes().set_json("a", "", valid.clone(), None).apply(),
        attributes()
            .set_json("a", "1", object(json!({ "exp": 1 })), None)
            .apply(),
        attributes()
            .set_json("a", "1", valid.clone(), Some(TEST_EPOCH_MS))
            .apply(),
        attributes()
            .set_json("a", "1", valid, Some(TEST_EPOCH_MS + 732 * DAY_MS))
            .apply(),
    ];
    for (index, outcome) in outcomes.into_iter().enumerate() {
        assert!(
            matches!(outcome, Err(Error::Validation(_) | Error::InvalidValue(_))),
            "case {index}: {outcome:?}"
        );
    }
    session.pass(1).await;
    assert_eq!(session.bodies(CHANNEL_EDITS), Vec::<Value>::new());
}

#[tokio::test]
async fn device_tags_show_pending_edits() {
    let session = Session::new();
    let channel = &session.identity.channel;
    channel
        .edit_tags()
        .add("device", ["a", "b"])
        .apply()
        .unwrap();
    channel.edit_tags().remove("device", ["a"]).apply().unwrap();
    channel.edit_tags().add("other", ["c"]).apply().unwrap();
    assert_eq!(session.identity.device_tags(), ["b".to_owned()].into());
    let session = session.restart().await;
    assert_eq!(session.identity.device_tags(), ["b".to_owned()].into());
}

#[tokio::test]
async fn undelivered_edits_are_retried_and_absorb_later_ones() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    session.answer(CHANNEL_EDITS, 429, json!({}));
    channel.edit_tags().add("g", ["a"]).apply().unwrap();
    session.pass(1).await;
    channel.edit_tags().add("g", ["b"]).apply().unwrap();
    session.pass(1).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 1);

    session.recover();
    session.pass(5).await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS)[1],
        json!({ "tags": { "add": { "g": ["a", "b"] } } })
    );
    session.pass(3600).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 2);
}

#[tokio::test]
async fn an_edit_made_while_another_is_in_flight_is_not_lost() {
    let session = Session::with_channel().await;
    let channel = session.identity.channel.clone();
    let made = std::sync::atomic::AtomicBool::new(false);
    session.answer_with(CHANNEL_EDITS, move |_| {
        if !made.swap(true, std::sync::atomic::Ordering::Relaxed) {
            channel.edit_tags().add("g", ["b"]).apply()?;
        }
        airship_core::testing::json_response(200, json!({ "ok": true }))
    });
    let channel = &session.identity.channel;
    channel.edit_tags().add("g", ["a"]).apply().unwrap();
    session.pass(1).await;
    session.pass(1).await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS),
        [
            json!({ "tags": { "add": { "g": ["a"] } } }),
            json!({ "tags": { "add": { "g": ["b"] } } }),
        ]
    );
    session.recover();
}

#[tokio::test]
async fn a_contact_edit_made_while_another_is_in_flight_is_not_lost() {
    let session = Session::with_channel().await;
    let contact = session.identity.contact.clone();
    let made = std::sync::atomic::AtomicBool::new(false);
    session.answer_with("/api/contacts/anon", move |_| {
        if !made.swap(true, std::sync::atomic::Ordering::Relaxed) {
            contact.edit_tags().add("g", ["b"]).apply()?;
        }
        airship_core::testing::json_response(200, json!({ "ok": true }))
    });
    let contact = &session.identity.contact;
    contact.edit_tags().add("g", ["a"]).apply().unwrap();
    session.pass(1).await;
    session.pass(1).await;
    assert_eq!(
        session.bodies("/api/contacts/anon"),
        [
            json!({ "tags": { "add": { "g": ["a"] } } }),
            json!({ "tags": { "add": { "g": ["b"] } } }),
        ]
    );
    session.recover();
}

#[tokio::test]
async fn refused_edits_are_dropped() {
    let session = Session::with_channel().await;
    let channel = &session.identity.channel;
    session.answer(CHANNEL_EDITS, 400, json!({}));
    channel.edit_tags().add("g", ["a"]).apply().unwrap();
    session.pass(1).await;
    session.recover();
    channel.edit_tags().add("g", ["b"]).apply().unwrap();
    session.pass(1).await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS)[1],
        json!({ "tags": { "add": { "g": ["b"] } } })
    );
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 2);
}

#[tokio::test]
async fn edits_survive_a_restart() {
    let session = Session::with_channel().await;
    session.answer(CHANNEL_EDITS, 503, json!({}));
    session.answer("/api/contacts/anon", 503, json!({}));
    let identity = &session.identity;
    identity
        .channel
        .edit_tags()
        .add("g", ["a"])
        .apply()
        .unwrap();
    let lists = identity.contact.subscriptions().edit();
    lists.subscribe("news", Scope::App).apply().unwrap();
    session.pass(1).await;

    let session = session.restart().await;
    settle().await;
    assert_eq!(
        session.bodies(CHANNEL_EDITS),
        [json!({ "tags": { "add": { "g": ["a"] } } })]
    );
    assert_eq!(
        session.bodies("/api/contacts/anon"),
        [json!({ "subscription_lists": [
            { "action": "subscribe", "list_id": "news", "scope": "app", "timestamp": NOW },
        ]})]
    );
}

#[tokio::test]
async fn edits_need_the_tags_feature_and_turning_it_off_forgets_them() {
    let session = Session::with_channel().await;
    session.answer(CHANNEL_EDITS, 503, json!({}));
    session.answer("/api/contacts/anon", 503, json!({}));
    let identity = &session.identity;
    let device = identity.channel.edit_tags().add("device", ["a"]);
    device.apply().unwrap();
    identity
        .contact
        .edit_attributes()
        .set("k", "v")
        .apply()
        .unwrap();
    session.pass(1).await;

    let privacy = &session.harness.context.privacy;
    privacy.disable([Feature::TagsAndAttributes]).unwrap();
    settle().await;
    let refused = Err(Error::DataCollectionDisabled);
    assert_eq!(
        identity.channel.edit_tags().add("g", ["a"]).apply(),
        refused
    );
    assert_eq!(
        identity.contact.edit_tags().add("g", ["a"]).apply(),
        refused
    );
    assert!(identity.device_tags().is_empty());

    session.recover();
    session.harness.transport.clear();
    privacy.enable([Feature::TagsAndAttributes]).unwrap();
    session.pass(3600).await;
    assert_eq!(session.sent(CHANNEL_EDITS).len(), 0);
    assert_eq!(session.sent("/api/contacts/anon").len(), 0);
}

#[tokio::test]
async fn an_edit_of_the_contact_is_refused_for_the_contacts_first() {
    let session = Session::new();
    let privacy = &session.harness.context.privacy;
    privacy
        .disable([Feature::Contacts, Feature::TagsAndAttributes])
        .unwrap();
    let edit = session.identity.contact.edit_tags().add("crm", ["a"]);
    assert_eq!(edit.apply(), Err(Error::FeatureDisabled(Feature::Contacts)));
}
