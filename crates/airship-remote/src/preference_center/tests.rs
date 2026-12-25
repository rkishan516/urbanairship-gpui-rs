use airship_core::testing::{harness, json_response};
use futures::{FutureExt, StreamExt};
use serde_json::{Value, json};

use super::*;
use crate::testing::{listing, payload, remote_data, serve};

fn center(sections: Value) -> PreferenceCenter {
    serde_json::from_value(json!({ "id": "prefs", "sections": sections })).unwrap()
}

fn merging(sections: Value) -> PreferenceCenter {
    serde_json::from_value(json!({
        "id": "prefs",
        "sections": sections,
        "options": { "merge_channel_data_to_contact": true }
    }))
    .unwrap()
}

fn section(items: Value) -> Value {
    json!({ "type": "section", "id": "section", "items": items })
}

fn contact_item(list_id: &str, scopes: Value) -> Value {
    json!({
        "type": "contact_subscription", "id": "item", "subscription_id": list_id, "scopes": scopes
    })
}

fn contact_toggle(list_id: &str, scopes: &[Scope]) -> Toggle {
    Toggle::Contact {
        list_id: list_id.into(),
        scopes: scopes.iter().copied().collect(),
    }
}

fn only_item(center: &PreferenceCenter) -> &Item {
    match &center.sections[..] {
        [Section::Items(section)] if section.items.len() == 1 => &section.items[0],
        sections => panic!("expected one item in one section: {sections:?}"),
    }
}

fn lists(entries: &[(&str, &[Scope])]) -> ContactLists {
    entries
        .iter()
        .map(|(id, scopes)| ((*id).to_owned(), scopes.iter().copied().collect()))
        .collect()
}

#[tokio::test]
async fn lists_and_finds_the_configured_centers() {
    let harness = harness();
    serve(
        &harness,
        "preference_forms",
        json!({ "preference_forms": [
            { "created": "2026-01-01T00:00:00Z", "form_id": "x", "form": {
                "id": "news",
                "display": { "name": "News", "description": "What you read" },
                "sections": []
            } },
            { "form": { "display": {} } },
            { "form": { "id": "bare" } }
        ] }),
    );
    let centers = PreferenceCenters::new(remote_data(&harness));

    let ids: Vec<String> = centers
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|center| center.id)
        .collect();
    assert_eq!(ids, ["news", "bare"]);
    let news = centers.get("news").await.unwrap().unwrap();
    assert_eq!(news.display.name.as_deref(), Some("News"));
    assert_eq!(centers.get("other").await.unwrap(), None);
}

#[tokio::test]
async fn listing_fails_when_nothing_was_ever_loaded() {
    let harness = harness();
    harness
        .transport
        .set_handler(|_| json_response(500, Value::Null));
    let centers = PreferenceCenters::new(remote_data(&harness));
    assert_eq!(centers.list().await.unwrap_err().status(), Some(500));
}

#[tokio::test]
async fn the_centers_need_any_feature_at_all() {
    let harness = harness();
    serve(&harness, "preference_forms", json!({}));
    let centers = PreferenceCenters::new(remote_data(&harness));
    let privacy = &harness.context.privacy;
    let refused = Error::FeatureDisabled(Feature::Contacts);

    privacy.set_remotely_disabled(Feature::ALL.into());
    assert_eq!(centers.list().await, Err(refused.clone()));
    privacy.set_remotely_disabled(Default::default());
    privacy.disable([Feature::Contacts]).unwrap();
    assert_eq!(centers.list().await, Ok(vec![]));
    privacy.disable(Feature::ALL).unwrap();
    assert_eq!(centers.list().await, Err(refused.clone()));
    assert_eq!(centers.get("main").await, Err(refused));
}

#[test]
fn every_kind_of_section_and_item_is_read() {
    let center = center(json!([
        { "type": "labeled_section_break", "id": "break", "display": { "name": "More" } },
        section(json!([
            {
                "type": "channel_subscription", "id": "a", "subscription_id": "list-a",
                "display": { "name": "A", "description": null }
            },
            contact_item("list-b", json!(["app", "fax", "sms"])),
            {
                "type": "contact_subscription_group", "id": "c", "subscription_id": "list-c",
                "components": [
                    { "scopes": ["email"], "display": { "name": "Email" } },
                    { "scopes": ["fax"], "display": { "name": "Fax" } }
                ]
            },
            {
                "type": "alert", "id": "d",
                "display": { "icon": "https://img.example/bell.png", "name": "Turn on" },
                "button": { "text": "Go", "actions": { "enable_feature": "user_notifications" } }
            }
        ]))
    ]));

    let Section::LabeledSectionBreak(label) = &center.sections[0] else {
        panic!("expected a labeled break");
    };
    assert_eq!(label.display.name.as_deref(), Some("More"));
    let Section::Items(section) = &center.sections[1] else {
        panic!("expected a section");
    };
    let [
        Item::ChannelSubscription(channel),
        Item::ContactSubscription(contact),
        Item::ContactSubscriptionGroup(group),
        Item::Alert(alert),
    ] = &section.items[..]
    else {
        panic!("unexpected items: {:?}", section.items);
    };
    assert_eq!(channel.list_id, "list-a");
    assert_eq!(contact.scopes, [Scope::App, Scope::Sms].into());
    assert_eq!(group.components.len(), 1);
    let button = alert.button.as_ref().unwrap();
    assert_eq!(button.actions["enable_feature"], "user_notifications");
}

#[test]
fn contact_management_is_read_for_both_platforms() {
    let prompt = json!({
        "button": { "text": "Add", "content_description": "Add an address" },
        "view": {
            "type": "prompt",
            "display": { "title": "New address", "footer": "See [terms](https://t.example)" },
            "submit_button": { "text": "Send" },
            "cancel_button": { "text": "Cancel" },
            "on_submit": { "name": "Check your inbox", "button": { "text": "OK" } }
        }
    });
    let resend = json!({
        "interval": 5, "message": "Pending", "button": { "text": "Resend" },
        "on_success": { "name": "Sent", "button": { "text": "OK" } }
    });
    let center = center(json!([section(json!([
        {
            "type": "contact_management", "id": "sms", "platform": "sms",
            "display": { "name": "Phones" },
            "empty_message": "No phones",
            "add": prompt,
            "registration_options": {
                "type": "opt_in",
                "country_label": "Country", "msisdn_label": "Phone", "resend": resend,
                "senders": [{
                    "sender_id": "12345", "country_calling_code": "+44",
                    "display_name": "United Kingdom", "placeholder_text": "7700 900000"
                }],
                "error_messages": { "invalid": "Not a number", "default": "Try later" }
            }
        },
        {
            "type": "contact_management", "id": "email", "platform": "email",
            "remove": { "button": { "content_description": "Remove" }, "view": prompt["view"] },
            "registration_options": {
                "type": "double_opt_in", "address_label": "Email", "resend": resend,
                "properties": { "source": "prefs" },
                "error_messages": { "invalid": "Not an email", "default": "Try later" }
            }
        },
        { "type": "contact_management", "id": "fax", "platform": "fax" }
    ]))]));

    let Section::Items(section) = &center.sections[0] else {
        panic!("expected a section");
    };
    let [Item::ContactManagement(sms), Item::ContactManagement(email)] = &section.items[..] else {
        panic!("unexpected items: {:?}", section.items);
    };
    let Registration::Sms(options) = &sms.registration else {
        panic!("expected SMS options");
    };
    assert_eq!(options.senders[0].country_calling_code, "+44");
    assert_eq!(options.error_messages.other.as_deref(), Some("Try later"));
    let add = sms.add.as_ref().unwrap();
    assert_eq!(add.view.display.title, "New address");
    assert_eq!(
        add.view.on_submit.as_ref().unwrap().name,
        "Check your inbox"
    );
    assert_eq!(sms.remove, None);

    let Registration::Email(options) = &email.registration else {
        panic!("expected email options");
    };
    assert_eq!(options.resend.as_ref().unwrap().interval, 5);
    assert_eq!(options.properties.as_ref().unwrap()["source"], "prefs");
    let remove = email.remove.as_ref().unwrap();
    assert_eq!(remove.button.text, None);
    assert_eq!(remove.button.content_description.as_deref(), Some("Remove"));
}

#[test]
fn an_unknown_section_or_item_does_not_cost_its_neighbours() {
    let center = center(json!([
        { "type": "carousel", "id": "new" },
        section(json!([
            { "type": "slider", "id": "new" },
            { "type": "channel_subscription", "id": "no list" },
            contact_item("only-unknown-scopes", json!(["fax"])),
            contact_item("news", json!(["app"]))
        ]))
    ]));
    assert_eq!(center.sections.len(), 1);
    assert!(matches!(
        only_item(&center),
        Item::ContactSubscription(item) if item.list_id == "news"
    ));
}

#[test]
fn conditions_show_content_when_any_of_them_matches() {
    let when = |status: &str| json!({ "type": "notification_opt_in", "when_status": status });
    for (conditions, opted_in, visible) in [
        (json!([]), true, true),
        (json!([when("opt_in")]), true, true),
        (json!([when("opt_in")]), false, false),
        (json!([when("opt_out")]), true, false),
        (json!([when("opt_out")]), false, true),
        (json!([when("opt_out"), when("opt_in")]), true, true),
        (json!([when("maybe")]), true, false),
        (json!([{ "type": "moon_phase" }]), true, false),
    ] {
        let mut hidden = section(json!([contact_item("news", json!(["app"]))]));
        hidden["conditions"] = conditions.clone();
        let mut item = contact_item("news", json!(["app"]));
        item["conditions"] = conditions.clone();

        let mut state = PreferenceCenterState::new(center(json!([hidden, section(json!([item]))])));
        state.set_conditions(ConditionState {
            is_notification_opted_in: opted_in,
        });
        let sections = state.visible_sections();
        assert_eq!(sections.len(), 1 + usize::from(visible), "{conditions}");
        let Some(Section::Items(last)) = sections.last() else {
            panic!("expected a section");
        };
        assert_eq!(last.items.len(), usize::from(visible), "{conditions}");
    }
}

#[test]
fn a_channel_toggle_edits_the_channel() {
    let center = center(json!([section(json!([
        { "type": "channel_subscription", "id": "a", "subscription_id": "news" }
    ]))]));
    let toggle = Toggle::of_item(only_item(&center)).unwrap();
    let mut state = PreferenceCenterState::new(center);
    assert!(state.uses_channel_lists() && !state.uses_contact_lists());

    state.set_contact_lists(lists(&[("news", &[Scope::App])]));
    assert!(!state.is_on(&toggle));
    for on in [true, false] {
        assert_eq!(
            state.set(&toggle, on),
            [SubscriptionEdit::Channel {
                list_id: "news".into(),
                subscribe: on,
            }]
        );
        assert_eq!(state.is_on(&toggle), on);
    }
}

#[test]
fn a_contact_toggle_covers_all_of_its_scopes_and_no_others() {
    let mut state = PreferenceCenterState::new(center(json!([])));
    state.set_contact_lists(lists(&[("news", &[Scope::Email, Scope::Sms])]));
    let messages = contact_toggle("news", &[Scope::App, Scope::Sms]);
    let email = contact_toggle("news", &[Scope::Email]);

    assert!(state.is_on(&messages));
    assert_eq!(
        state.set(&messages, false),
        [SubscriptionEdit::Contact {
            list_id: "news".into(),
            scopes: [Scope::App, Scope::Sms].into(),
            subscribe: false,
        }]
    );
    assert!(!state.is_on(&messages));
    assert!(state.is_on(&email));
}

#[test]
fn channel_lists_count_as_app_subscriptions_only_when_merged() {
    let items = json!([section(json!([contact_item("news", json!(["app"]))]))]);
    let app = contact_toggle("news", &[Scope::App]);

    let mut separate = PreferenceCenterState::new(center(items.clone()));
    separate.set_channel_lists(["news".to_owned()]);
    assert!(!separate.is_on(&app));
    assert!(!separate.uses_channel_lists());

    let mut merged = PreferenceCenterState::new(merging(items));
    merged.set_channel_lists(["news".to_owned()]);
    assert!(merged.uses_channel_lists());
    assert!(merged.is_on(&app));
    assert!(!merged.is_on(&contact_toggle("news", &[Scope::Email])));
}

#[test]
fn switching_off_a_merged_toggle_also_leaves_the_channel_list() {
    let mut state = PreferenceCenterState::new(merging(json!([])));
    state.set_channel_lists(["news".to_owned()]);
    let app = contact_toggle("news", &[Scope::App]);
    assert_eq!(
        state.set(&app, false),
        [
            SubscriptionEdit::Contact {
                list_id: "news".into(),
                scopes: [Scope::App].into(),
                subscribe: false,
            },
            SubscriptionEdit::Channel {
                list_id: "news".into(),
                subscribe: false,
            },
        ]
    );
    assert!(!state.is_on(&app));
    assert_eq!(state.set(&app, true).len(), 1);
    assert!(state.is_on(&app));
}

#[tokio::test]
async fn a_change_of_the_centers_is_told_once() {
    let harness = harness();
    let form = |name: &str| json!({ "preference_forms": [{ "form": { "id": "news", "display": { "name": name } } }] });
    let answer = |name: &str, extra: Value| {
        let forms = payload("preference_forms", form(name));
        harness
            .transport
            .set_handler(move |_| listing(json!([forms, extra])));
    };
    let remote = remote_data(&harness);
    let mut changes = PreferenceCenters::new(remote.clone()).changes();
    let mut next_name = async || {
        let centers = changes.next().await.unwrap();
        centers[0].display.name.clone().unwrap()
    };

    answer("News", json!({}));
    remote.refresh().await.unwrap();
    assert_eq!(next_name().await, "News");
    // Something else changed.
    answer("News", payload("feature_flags", json!({})));
    remote.refresh().await.unwrap();
    assert!(next_name().now_or_never().is_none());
    answer("Letters", json!({}));
    remote.refresh().await.unwrap();
    assert_eq!(next_name().await, "Letters");
    drop(remote);
    assert!(changes.next().await.is_none());
}
