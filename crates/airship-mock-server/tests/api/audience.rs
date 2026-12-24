//! Channels, contacts, tokens and everything that hangs off them.

use crate::client::{AT, TestClient, answer, event, registration};
use airship_mock_server::RestrictedKind;
use reqwest::Method;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;

#[tokio::test]
async fn a_channel_is_created_updated_and_can_be_read_back() {
    let client = TestClient::start().await;
    let id = client.register().await;

    let update = registration(json!({
        "channel_id": id, "locale_country": "FR", "set_tags": true, "tags": ["night_owl"]
    }));
    let (status, body) = client.put(&format!("/api/web-channels/{id}"), update).await;

    assert_eq!(
        (status, body),
        (200, json!({ "ok": true, "channel_id": id }))
    );
    let channel = client.server.channel(&id).unwrap();
    assert_eq!(channel.registration["locale_country"], "FR");
    assert_eq!(
        channel.tags["device"],
        BTreeSet::from(["night_owl".to_string()])
    );
    client.assert_no_violations();
}

#[tokio::test]
async fn a_channel_batch_changes_tags_attributes_and_lists() {
    let client = TestClient::start().await;
    let id = client.register().await;
    let path = format!("/api/channels/sdk/batch/{id}");
    let first = json!({
        "tags": { "add": { "crm": ["gold", "early"] } },
        "attributes": [
            { "action": "set", "key": "visits", "value": "3", "timestamp": AT },
            { "action": "set", "key": "city", "value": "Lyon", "timestamp": AT }
        ],
        "subscription_lists": [
            { "action": "subscribe", "list_id": "news", "timestamp": AT },
            { "action": "subscribe", "list_id": "offers", "timestamp": AT }
        ]
    });
    let second = json!({
        "tags": { "remove": { "crm": ["early"] } },
        "attributes": [{ "action": "remove", "key": "city", "timestamp": AT }],
        "subscription_lists": [{ "action": "unsubscribe", "list_id": "news", "timestamp": AT }]
    });

    assert_eq!(client.put(&path, first).await.0, 200);
    assert_eq!(client.put(&path, second).await.0, 200);

    let channel = client.server.channel(&id).unwrap();
    assert_eq!(json!(channel.tags), json!({ "crm": ["gold"] }));
    assert_eq!(json!(channel.attributes), json!({ "visits": "3" }));
    assert_eq!(
        client
            .get(&format!("/api/subscription_lists/channels/{id}"))
            .await,
        (200, json!({ "ok": true, "list_ids": ["offers"] }))
    );
    client.assert_no_violations();
}

#[tokio::test]
async fn an_anonymous_contact_keeps_its_id_when_it_gets_a_name() {
    let client = TestClient::start().await;
    let channel = client.register().await;

    let anonymous = client
        .identify(&channel, json!({ "type": "resolve" }))
        .await;
    let again = client
        .identify(
            &channel,
            json!({ "type": "resolve", "contact_id": anonymous.contact_id }),
        )
        .await;
    let named = client
        .identify(
            &channel,
            json!({ "type": "identify", "named_user_id": "ada", "contact_id": anonymous.contact_id }),
        )
        .await;

    assert!(anonymous.is_anonymous && again.is_anonymous && !named.is_anonymous);
    assert_eq!(anonymous.contact_id, again.contact_id);
    assert_eq!(anonymous.contact_id, named.contact_id);
    assert_eq!(client.server.named_users()["ada"], named.contact_id);
    client.assert_no_violations();
}

#[tokio::test]
async fn signing_in_elsewhere_joins_the_named_user_and_reset_leaves_it() {
    let client = TestClient::start().await;
    let (laptop, desktop) = (client.register().await, client.register().await);
    let sign_in = json!({ "type": "identify", "named_user_id": "ada" });
    let first = client.identify(&laptop, sign_in.clone()).await;

    client
        .identify(&desktop, json!({ "type": "resolve" }))
        .await;
    let joined = client.identify(&desktop, sign_in).await;
    assert_eq!(joined.contact_id, first.contact_id);
    let contact = client.server.contact(&first.contact_id).unwrap();
    assert_eq!(contact.channels.len(), 2);

    let after_reset = client.identify(&desktop, json!({ "type": "reset" })).await;
    assert!(after_reset.is_anonymous);
    assert_ne!(after_reset.contact_id, first.contact_id);
    let contact = client.server.contact(&first.contact_id).unwrap();
    assert_eq!(contact.channels.len(), 1);
    client.assert_no_violations();
}

#[tokio::test]
async fn a_contact_batch_keeps_scopes_apart_and_associates_channels() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let contact = client
        .identify(&channel, json!({ "type": "resolve" }))
        .await;
    let (status, email) = client
        .post(
            "/api/channels/restricted/email",
            json!({
                "channel": {
                    "type": "email", "address": "ada@example.com", "commercial_opted_in": AT,
                    "timezone": "Europe/Berlin", "locale_country": "DE", "locale_language": "de"
                },
                "operation_metadata": { "source": "SDK" }
            }),
        )
        .await;
    assert_eq!(status, 201);

    let change = |action: &str, scope: &str| json!({ "action": action, "list_id": "news", "scope": scope, "timestamp": AT });
    let batch = json!({
        "tags": { "set": { "crm": ["gold"] } },
        "attributes": [{ "action": "set", "key": "name", "value": "Ada", "timestamp": AT }],
        "subscription_lists": [change("subscribe", "web"), change("subscribe", "email")],
        "associate": [{ "channel_id": email["channel_id"], "device_type": "email" }]
    });
    let path = format!("/api/contacts/{}", contact.contact_id);
    assert_eq!(client.post(&path, batch).await.0, 200);

    let stored = client.server.contact(&contact.contact_id).unwrap();
    assert_eq!(json!(stored.tags), json!({ "crm": ["gold"] }));
    assert_eq!(json!(stored.attributes), json!({ "name": "Ada" }));
    assert_eq!(stored.channels.len(), 2);
    let lists_path = format!("/api/subscription_lists/contacts/{}", contact.contact_id);
    assert_eq!(
        client.get(&lists_path).await.1,
        json!({ "ok": true, "subscription_lists": [
            { "scope": "email", "list_ids": ["news"] },
            { "scope": "web", "list_ids": ["news"] }
        ] })
    );

    let partly_off = json!({ "subscription_lists": [change("unsubscribe", "email")] });
    assert_eq!(client.post(&path, partly_off).await.0, 200);
    assert_eq!(
        client.get(&lists_path).await.1["subscription_lists"],
        json!([{ "scope": "web", "list_ids": ["news"] }])
    );
    client.assert_no_violations();
}

#[tokio::test]
async fn a_contact_can_only_associate_channels_that_exist() {
    let client = TestClient::start().await;
    client.server.add_contact("contact-1", None);
    let batch = json!({ "associate": [{ "channel_id": "ghost", "device_type": "sms" }] });

    let (status, body) = client.post("/api/contacts/contact-1", batch).await;

    assert_eq!(status, 400, "{body}");
    assert_eq!(client.server.violations().len(), 1);
}

#[tokio::test]
async fn registering_the_same_address_twice_gives_the_same_channel() {
    let client = TestClient::start().await;
    let sms = json!({
        "msisdn": "4915112345678", "sender": "12345",
        "timezone": "Europe/Berlin", "locale_country": "DE", "locale_language": "de"
    });
    let open = json!({ "channel": {
        "type": "open", "address": "desk-7", "opt_in": true,
        "open": { "open_platform_name": "kiosk", "identifiers": { "floor": "2" } },
        "timezone": "Europe/Berlin", "locale_country": "DE", "locale_language": "de"
    } });

    let first = client
        .post("/api/channels/restricted/sms", sms.clone())
        .await;
    let second = client.post("/api/channels/restricted/sms", sms).await;
    let other = client.post("/api/channels/restricted/open", open).await;

    assert_eq!(first, second);
    assert_ne!(first.1["channel_id"], other.1["channel_id"]);
    let mut kinds: Vec<_> = client
        .server
        .restricted_channels()
        .iter()
        .map(|channel| channel.kind)
        .collect();
    kinds.sort_by_key(|kind| *kind != RestrictedKind::Sms);
    assert_eq!(kinds, [RestrictedKind::Sms, RestrictedKind::Open]);
    client.assert_no_violations();
}

#[tokio::test]
async fn a_contact_lists_its_addresses_masked_and_can_give_them_up() {
    let client = TestClient::start().await;
    let web = client.register().await;
    let ada = client.identify(&web, json!({ "type": "resolve" })).await;
    let place =
        json!({ "timezone": "Europe/Berlin", "locale_country": "DE", "locale_language": "de" });
    let with_place = |mut body: Value| {
        let members = body.as_object_mut().unwrap();
        members.extend(place.as_object().unwrap().clone());
        body
    };
    let email = json!({
        "channel": with_place(json!({
            "type": "email", "address": "ada@example.com", "commercial_opted_in": AT
        })),
        "operation_metadata": { "source": "SDK" }
    });
    let sms = with_place(json!({ "msisdn": "4915112345678", "sender": "12345" }));
    let register = async |kind: &str, body: Value| {
        let path = format!("/api/channels/restricted/{kind}");
        let (_, body) = client.post(&path, body).await;
        let id = body["channel_id"].as_str().unwrap().to_owned();
        let batch = json!({ "associate": [{ "channel_id": id, "device_type": kind }] });
        let path = format!("/api/contacts/{}", ada.contact_id);
        assert_eq!(client.post(&path, batch).await.0, 200);
        id
    };
    let email = register("email", email).await;
    let sms = register("sms", sms).await;
    let as_ada = async |method, path: &str, body: Option<Value>| {
        let request = client
            .bare(method, &format!("/api/contacts/{path}/{}", ada.contact_id))
            .header("Accept", crate::client::ACCEPT)
            .bearer_auth(&ada.token);
        let request = match body {
            Some(body) => request.json(&body),
            None => request,
        };
        answer(request).await
    };

    let (_, listed) = as_ada(Method::GET, "associated_types", None).await;
    let phone = json!({
        "type": "sms", "channel_id": sms, "msisdn": "*********5678", "opt_in": false,
        "sender": "12345"
    });
    assert_eq!(
        listed["channels"],
        json!([
            { "type": "email", "channel_id": email, "email_address": "a**@example.com",
              "commercial_opted_in": AT },
            phone,
        ])
    );

    let resend = json!({ "channel_id": sms, "channel_type": "sms" });
    assert_eq!(client.post("/api/channels/resend", resend).await.0, 200);

    let gone = json!({ "channel_id": email, "channel_type": "email", "opt_out": true });
    let (status, _) = as_ada(Method::POST, "disassociate", Some(gone.clone())).await;
    assert_eq!(status, 200);
    let (_, listed) = as_ada(Method::GET, "associated_types", None).await;
    assert_eq!(listed["channels"], json!([phone]));
    let (status, _) = as_ada(Method::POST, "disassociate", Some(gone)).await;
    assert_eq!(status, 404);
    client.assert_no_violations();

    let unknown = json!({ "channel_id": "made-up", "channel_type": "sms" });
    assert_eq!(client.post("/api/channels/resend", unknown).await.0, 404);
    assert_eq!(client.server.violations().len(), 1);
}

#[tokio::test]
async fn phone_numbers_are_normalised_or_called_invalid() {
    let client = TestClient::start().await;
    let format = |msisdn: &str| json!({ "msisdn": msisdn, "prefix": "+49" });

    let (_, good) = client
        .post("/api/channels/sms/format", format("0151 1234 5678"))
        .await;
    let (_, bad) = client.post("/api/channels/sms/format", format("12")).await;

    assert_eq!(
        good,
        json!({ "ok": true, "valid": true, "msisdn": "4915112345678" })
    );
    assert_eq!(bad["valid"], false);
    client.assert_no_violations();
}

#[tokio::test]
async fn contact_remote_data_wants_a_live_token_of_that_contact() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let ada = client
        .identify(
            &channel,
            json!({ "type": "identify", "named_user_id": "ada" }),
        )
        .await;
    let other = client.identify(&channel, json!({ "type": "reset" })).await;
    client.server.set_contact_remote_data(
        &ada.contact_id,
        vec![json!({ "type": "in_app_messages", "timestamp": AT, "data": {} })],
    );
    let fetch = async |token: &str| {
        let path = format!(
            "/api/remote-data-contact/web/{}?sdk_version=2.25.2&random_value=7",
            ada.contact_id
        );
        let request = client
            .bare(Method::GET, &path)
            .header("Accept", crate::client::ACCEPT)
            .bearer_auth(token);
        answer(request).await
    };

    let (status, body) = fetch(&ada.token).await;
    assert_eq!(
        (status, body["payloads"].as_array().unwrap().len()),
        (200, 1)
    );
    client.assert_no_violations();

    client.server.expire_contact_tokens();
    assert_eq!(fetch(&ada.token).await.0, 401);
    client.assert_no_violations();

    assert_eq!(fetch(&other.token).await.0, 401);
    assert_eq!(fetch(client.server.token()).await.0, 401);
    let reasons: Vec<String> = client
        .server
        .violations()
        .into_iter()
        .map(|violation| violation.reason)
        .collect();
    assert_eq!(
        reasons,
        [
            format!(
                "the contact token was issued to contact \"{}\"",
                other.contact_id
            ),
            "the bearer token is not a contact token".into()
        ]
    );
}

#[tokio::test]
async fn a_contact_token_says_how_long_it_lasts_and_then_stops_working() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    client
        .server
        .set_contact_token_ttl(Duration::from_millis(1));

    let identity = client
        .identify(&channel, json!({ "type": "resolve" }))
        .await;
    assert_eq!(identity.expires_in, 1);
    std::thread::sleep(Duration::from_millis(3));

    let path = format!(
        "/api/remote-data-contact/web/{}?sdk_version=2.25.2&random_value=7",
        identity.contact_id
    );
    let request = client
        .bare(Method::GET, &path)
        .header("Accept", crate::client::ACCEPT)
        .bearer_auth(&identity.token);
    assert_eq!(answer(request).await.0, 401);
    client.assert_no_violations();
}

#[tokio::test]
async fn events_may_name_the_contact_id_a_client_made_up_once_a_resolve_mentioned_it() {
    let client = TestClient::start().await;
    let channel = client.register().await;
    let report = || {
        client
            .bare(Method::POST, "/warp9/")
            .bearer_auth(client.server.token())
            .header("X-UA-Appkey", client.server.app_key())
            .header("Accept", "application/json")
            .header("X-UA-Channel-ID", &channel)
            .header("X-UA-Contact-ID", "made-up")
            .header("X-UA-Device-Family", "web")
            .header("X-UA-Sent-At", "1767323045.123")
            .json(&json!([event("screen_tracking", &channel, json!({}))]))
    };
    let (_, refusal) = answer(report()).await;
    let reason = "header x-ua-contact-id: \"made-up\" names an unknown contact";
    assert!(
        client
            .server
            .violations()
            .iter()
            .any(|v| v.reason.contains(reason)),
        "{refusal}"
    );
    client.server.clear_violations();

    client
        .identify(
            &channel,
            json!({ "type": "resolve", "contact_id": "made-up" }),
        )
        .await;
    answer(report()).await;
    assert!(
        !client
            .server
            .violations()
            .iter()
            .any(|v| v.reason.contains(reason)),
        "{:?}",
        client.server.violations()
    );
}
