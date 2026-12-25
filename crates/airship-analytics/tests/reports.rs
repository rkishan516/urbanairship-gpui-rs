//! What each call puts on the wire and tells the triggers.

mod common;

use std::time::Duration;

use airship_analytics::CustomEvent;
use airship_core::{
    Error, MemoryStorage,
    clock::{Clock, iso8601},
    seams::{AnalyticsEvent, AppEvent, EventSink},
};
use common::{Fixture, WARP9, WEB_EVENTS, header, take};
use futures::{FutureExt, StreamExt};
use serde_json::{Map, Value, json};

const MINUTE: Duration = Duration::from_secs(60);

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("{other} is not an object"),
    }
}

#[tokio::test]
async fn a_custom_event_is_sent_with_its_envelope_and_headers() {
    let f = Fixture::new();
    f.analytics.app_init();
    let event = CustomEvent::new("ate_food")
        .value(34.5)
        .property("breakfast", "pancakes")
        .transaction_id("t-1");
    let tracked = f.analytics.track(event).await.unwrap();
    f.deliver().await;

    let requests = f.requests(WARP9);
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.url, "https://aswpapius.com/warp9/");
    for (name, value) in [
        ("X-UA-Channel-ID", "channel-1"),
        ("X-UA-Contact-ID", "contact-1"),
        ("X-UA-Device-Family", "web"),
        ("X-UA-Sent-At", "1767225600.500"),
        ("X-UA-Appkey", "test-app-key"),
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("Authorization", "Bearer test-token"),
    ] {
        assert_eq!(header(request, name), Some(value), "{name}");
    }

    let sent = f.sent(WARP9);
    assert_eq!(
        sent,
        [json!({
            "type": "enhanced_custom_event",
            "event_id": tracked.operation_id,
            "time": "1767225600.000",
            "data": {
                "event_name": "ate_food",
                "event_value": 34_500_000,
                "properties": {"breakfast": "pancakes"},
                "transaction_id": "t-1",
                "source": "urban-airship",
                "session_id": f.analytics.session_id().unwrap(),
                "locale": {"language": "en", "country": "US"},
                "device": {"channel_id": "channel-1", "contact_id": "contact-1"},
            },
        })]
    );
}

#[tokio::test]
async fn an_invalid_event_is_neither_queued_nor_announced() {
    let f = Fixture::new();
    let mut events = f.harness.context.app_events.subscribe();
    let result = f.analytics.track(CustomEvent::new("")).await;
    assert!(matches!(result, Err(Error::Validation(_))));
    f.deliver().await;
    assert!(f.sent(WARP9).is_empty());
    assert_eq!(events.next().now_or_never(), None);
}

#[tokio::test]
async fn a_screen_is_reported_when_the_user_leaves_it() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.analytics.track_screen("home").await.unwrap();
    f.advance(Duration::from_millis(2_250)).await;
    assert!(f.sent(WARP9).is_empty());

    f.analytics.track_screen("cart").await.unwrap();
    assert_eq!(f.analytics.current_screen().as_deref(), Some("cart"));
    f.deliver().await;

    let mut sent = f.sent(WARP9);
    assert_eq!(sent.len(), 1);
    take(&mut sent[0], "/event_id");
    assert_eq!(
        sent[0],
        json!({
            "type": "screen_tracking",
            "event_id": null,
            "time": "1767225602.250",
            "data": {
                "screen": "home",
                "entered_time": "1767225600.000",
                "exited_time": "1767225602.250",
                "duration": "2.250",
                "source": "urban-airship",
                "session_id": f.analytics.session_id().unwrap(),
                "locale": {"language": "en", "country": "US"},
                "device": {"channel_id": "channel-1", "contact_id": "contact-1"},
            },
        })
    );

    f.analytics.clear_screen().await.unwrap();
    f.deliver().await;
    assert_eq!(f.sent(WARP9)[1]["data"]["screen"], "cart");
    assert_eq!(f.analytics.current_screen(), None);
}

#[tokio::test]
async fn time_in_the_background_does_not_count_toward_a_screen() {
    let f = Fixture::new();
    f.analytics.foreground();
    f.analytics.track_screen("home").await.unwrap();
    f.advance(Duration::from_secs(5)).await;
    f.analytics.background();
    f.advance(Duration::from_secs(60)).await;
    f.analytics.foreground();
    assert_eq!(f.analytics.current_screen().as_deref(), Some("home"));
    f.advance(Duration::from_secs(3)).await;
    f.analytics.track_screen("cart").await.unwrap();
    f.deliver().await;

    let sent = f.sent(WARP9);
    let visits: Vec<_> = sent
        .iter()
        .map(|e| (&e["data"]["screen"], &e["data"]["duration"]))
        .collect();
    assert_eq!(
        visits,
        [
            (&json!("home"), &json!("5.000")),
            (&json!("home"), &json!("3.000")),
        ]
    );
}

#[tokio::test]
async fn sibling_reports_keep_the_fields_they_bring() {
    let f = Fixture::new();
    f.analytics.app_init();
    let body = json!({
        "id": {"message_id": "m-1"},
        "source": "app-defined",
        "device": {"channel_id": "channel-0", "contact_id": "contact-0"},
    });
    let event = AnalyticsEvent {
        event_type: "in_app_display".into(),
        body: object(body),
    };
    f.analytics.record(event).await.unwrap();
    f.deliver().await;

    let request = &f.requests(WARP9)[0];
    assert_eq!(header(request, "X-UA-Channel-ID"), Some("channel-0"));
    assert_eq!(header(request, "X-UA-Contact-ID"), Some("contact-0"));
    let sent = f.sent(WARP9);
    assert_eq!(sent[0]["type"], "in_app_display");
    assert_eq!(
        sent[0]["data"],
        json!({
            "id": {"message_id": "m-1"},
            "source": "app-defined",
            "device": {"channel_id": "channel-0", "contact_id": "contact-0"},
            "session_id": f.analytics.session_id().unwrap(),
            "locale": {"language": "en", "country": "US"},
        })
    );
}

#[tokio::test]
async fn triggers_hear_about_every_countable_event() {
    let f = Fixture::new();
    let events = f.harness.context.app_events.subscribe();
    f.analytics.app_init();
    f.analytics.foreground();
    f.analytics.foreground();
    f.analytics.track_screen("home").await.unwrap();
    let event = CustomEvent::new("bought").value(5.0).property("size", "L");
    f.analytics.track(event).await.unwrap();
    let flag = json!({"flag_name": "dark_mode", "eligible": true});
    let button = json!({"button_identifier": "yes"});
    for (event_type, body) in [
        ("feature_flag_interaction", &flag),
        ("in_app_button_tap", &button),
    ] {
        let event = AnalyticsEvent {
            event_type: event_type.into(),
            body: object(body.clone()),
        };
        f.analytics.record(event).await.unwrap();
    }
    f.analytics.background();
    f.analytics.background();
    f.analytics.clear_screen().await.unwrap();

    let heard: Vec<_> = events.take_until(common::settle().boxed()).collect().await;
    assert_eq!(
        heard,
        [
            AppEvent::AppInit,
            AppEvent::Foreground,
            AppEvent::ScreenView {
                name: Some("home".into())
            },
            AppEvent::CustomEvent {
                name: "bought".into(),
                value: Some(5.0),
                body: json!({
                    "event_name": "bought",
                    "properties": {"size": "L"},
                    "event_value": 5,
                }),
            },
            AppEvent::FeatureFlagInteraction { body: flag },
            AppEvent::InApp {
                event_type: "in_app_button_tap".into(),
                body: button,
            },
            AppEvent::Background,
            AppEvent::ScreenView { name: None },
        ]
    );
}

#[tokio::test]
async fn a_session_is_reported_when_it_starts() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.analytics.foreground();
    f.deliver().await;

    let mut sent = f.sent(WEB_EVENTS);
    assert_eq!(sent.len(), 1);
    take(&mut sent[0], "/event_id");
    let timezone = take(&mut sent[0], "/channel/timezone");
    assert!(timezone.is_string());
    let web = take(&mut sent[0], "/channel/web");
    assert_eq!(web["web_sdk_version"], "2.25.2");
    assert_eq!(web["browser_type"], "desktop");
    assert_eq!(
        sent[0],
        json!({
            "event_type": "session",
            "event_id": null,
            "occurred": "2026-01-01T00:00:00",
            "session_id": f.analytics.session_id().unwrap(),
            "channel": {
                "channel_id": "channel-1",
                "device_type": "web",
                "opt_in": true,
                "app_version": "1.2.3",
                "locale_language": "en",
                "locale_country": "US",
                "timezone": null,
                "web": null,
            },
        })
    );
}

/// As measured on the Web SDK, where a run begins with the creation of the channel.
#[tokio::test]
async fn a_session_without_a_channel_is_reported_as_of_the_channel() {
    for minutes_between_runs in [1, 40] {
        let mut storage = MemoryStorage::default();
        for run in 0..2 {
            let f = Fixture::restart(storage);
            f.identity.channel.send_replace(None);
            f.advance(run * minutes_between_runs * MINUTE).await;
            f.analytics.app_init();
            f.deliver().await;
            assert!(f.sent(WEB_EVENTS).is_empty());
            storage = f.harness.storage.clone();
        }

        let f = Fixture::restart(storage);
        f.identity.channel.send_replace(None);
        f.advance(2 * minutes_between_runs * MINUTE).await;
        f.analytics.app_init();
        f.analytics.foreground();
        f.advance(Duration::from_secs(20)).await;
        let created_at = iso8601(f.harness.clock.now_ms());
        f.identity.channel.send_replace(Some("channel-1".into()));
        f.advance(MINUTE).await;

        let sent = f.sent(WEB_EVENTS);
        assert_eq!(sent.len(), 1, "{minutes_between_runs} minutes between runs");
        assert_eq!(sent[0]["occurred"], json!(created_at));
        assert_eq!(sent[0]["session_id"], json!(f.analytics.session_id()));
        assert_eq!(sent[0]["channel"]["channel_id"], "channel-1");

        let next = Fixture::restart(f.harness.storage.clone());
        next.advance((2 * minutes_between_runs + 2) * MINUTE).await;
        next.analytics.app_init();
        next.deliver().await;
        assert!(next.sent(WEB_EVENTS).is_empty());
    }
}

/// As measured on the Web SDK.
#[tokio::test]
async fn whether_a_session_is_reported_is_decided_when_the_channel_is_created() {
    // The choices for analytics before the channel is created, and whether the session is reported.
    let table: [(&[bool], bool); 3] = [(&[], true), (&[false], false), (&[false, true], true)];
    for (choices, is_reported) in table {
        let f = Fixture::new();
        f.identity.channel.send_replace(None);
        f.analytics.app_init();
        for &choice in choices {
            f.analytics.set_enabled(choice).unwrap();
            f.advance(Duration::from_secs(1)).await;
        }
        f.identity.channel.send_replace(Some("channel-1".into()));
        f.deliver().await;
        f.analytics.set_enabled(true).unwrap();
        f.analytics
            .track(CustomEvent::new("app_opened"))
            .await
            .unwrap();
        f.advance(MINUTE).await;

        let session = json!(f.analytics.session_id());
        assert!(session.is_string(), "{choices:?}");
        assert_eq!(f.sent(WARP9)[0]["data"]["session_id"], session);
        let sent = f.sent(WEB_EVENTS);
        assert_eq!(sent.len(), usize::from(is_reported), "{choices:?}");
        assert!(sent.iter().all(|event| event["session_id"] == session));
    }
}

/// As measured on the Web SDK.
#[tokio::test]
async fn only_a_start_after_a_thirty_minute_break_begins_another_session() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.analytics.foreground();
    let first = f.analytics.session_id();
    f.analytics.background();
    f.advance(62 * MINUTE).await;
    f.analytics.foreground();
    f.deliver().await;
    assert_eq!(f.analytics.session_id(), first);
    assert_eq!(f.sent(WEB_EVENTS).len(), 1);
    f.analytics.background();

    let soon = Fixture::restart(f.harness.storage.clone());
    soon.advance((62 + 30) * MINUTE).await;
    soon.analytics.app_init();
    soon.deliver().await;
    assert_eq!(soon.analytics.session_id(), first);
    assert!(soon.sent(WEB_EVENTS).is_empty());

    let late = Fixture::restart(soon.harness.storage.clone());
    late.advance((62 + 30 + 31) * MINUTE).await;
    late.analytics.app_init();
    late.deliver().await;
    assert_ne!(late.analytics.session_id(), first);
    assert_eq!(late.sent(WEB_EVENTS).len(), 1);
}

/// A run that ends without a word, by a crash for example, was in use until shortly before.
#[tokio::test]
async fn the_break_counts_from_the_last_minutes_of_use() {
    // Minutes of use, whether the user leaves then, the minute of the restart, and whether the
    // restart begins another session.
    let table = [
        (40, false, 41, false),
        (40, false, 71, true),
        (40, true, 69, false),
        (4, true, 34, false),
        (4, true, 35, true),
        (4, false, 32, true),
    ];
    for (minutes, leaves, restart, begins) in table {
        let f = Fixture::new();
        f.analytics.app_init();
        f.analytics.foreground();
        let first = f.analytics.session_id();
        for _ in 0..minutes {
            f.advance(MINUTE).await;
        }
        if leaves {
            f.analytics.background();
            // Nobody uses an app in the background, however long it runs on.
            f.advance(20 * MINUTE).await;
        }

        let next = Fixture::restart(f.harness.storage.clone());
        next.advance(restart * MINUTE).await;
        next.analytics.app_init();
        let row = format!("{minutes} minutes, leaves: {leaves}, restart: {restart}");
        assert_eq!(next.analytics.session_id() != first, begins, "{row}");
    }
}

#[tokio::test]
async fn a_notification_click_is_reported_and_credited_with_what_follows() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.analytics.foreground();
    f.analytics.background();
    f.advance(Duration::from_secs(1)).await;
    let before = f.analytics.session_id().unwrap();

    f.analytics.notification_clicked("send-1").unwrap();
    f.advance(Duration::from_secs(2)).await;
    f.analytics.foreground();
    f.analytics.track(CustomEvent::new("bought")).await.unwrap();
    f.deliver().await;

    let session = f.analytics.session_id().unwrap();
    assert_ne!(session, before);
    let sent = f.sent(WEB_EVENTS);
    let click = &sent[1];
    assert_eq!(click["event_type"], "click");
    assert_eq!(click["send_id"], "send-1");
    assert_eq!(click["occurred"], "2026-01-01T00:00:01");
    assert_eq!(click["channel"]["channel_id"], "channel-1");
    assert_eq!(click.get("session_id"), None);
    assert_eq!(sent[2]["event_type"], "session");
    assert_eq!(sent[2]["session_id"], json!(session));
    assert_eq!(sent[2]["send_id"], "send-1");
    assert_eq!(f.sent(WARP9)[0]["data"]["conversion_send_id"], "send-1");
}

#[tokio::test]
async fn an_old_notification_click_earns_no_credit() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.analytics.foreground();
    let before = f.analytics.session_id();
    f.analytics.background();
    f.analytics.notification_clicked("send-1").unwrap();
    f.advance(Duration::from_secs(20)).await;
    f.analytics.foreground();
    assert_eq!(f.analytics.session_id(), before);
}

#[tokio::test]
async fn a_notification_button_is_reported_as_a_custom_event() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.analytics
        .notification_button_clicked("send-1", "Yes")
        .unwrap();
    f.deliver().await;
    assert_eq!(
        f.sent(WARP9)[0]["data"],
        json!({
            "event_name": "button--yes",
            "interaction_type": "ua_interactive_notification",
            "conversion_metadata": "send-1",
            "properties": {},
            "source": "urban-airship",
            "session_id": f.analytics.session_id().unwrap(),
            "locale": {"language": "en", "country": "US"},
            "device": {"channel_id": "channel-1", "contact_id": "contact-1"},
        })
    );
}

#[tokio::test]
async fn associated_identifiers_are_saved_and_reported_whole() {
    let f = Fixture::new();
    let identifiers = f.analytics.associated_identifiers();
    let edit = identifiers.edit().add("a", "1").add("b", "2");
    edit.apply().await.unwrap();
    let edit = identifiers.edit().remove("a").add("c", "3");
    edit.apply().await.unwrap();
    // Changes nothing, so it reports nothing.
    identifiers.edit().add("c", "3").apply().await.unwrap();
    f.deliver().await;

    let mut sent = f.sent(WARP9);
    assert_eq!(sent.len(), 2);
    take(&mut sent[1], "/event_id");
    assert_eq!(
        sent[1],
        json!({
            "type": "associate_identifiers",
            "event_id": null,
            "time": "1767225600.000",
            "data": {"b": "2", "c": "3"},
        })
    );

    let restarted = Fixture::restart(f.harness.storage.clone());
    let listed = restarted.analytics.associated_identifiers().list().unwrap();
    assert_eq!(json!(listed), json!({"b": "2", "c": "3"}));
}

#[tokio::test]
async fn clear_and_set_take_effect_before_other_changes() {
    let f = Fixture::new();
    let identifiers = f.analytics.associated_identifiers();
    let edit = identifiers.edit().add("old", "1");
    edit.apply().await.unwrap();
    let edit = identifiers.edit().add("kept", "2").clear();
    edit.apply().await.unwrap();
    assert_eq!(json!(identifiers.list().unwrap()), json!({"kept": "2"}));

    let edit = identifiers.edit().add("c", "3").remove("a");
    let edit = edit.set([("a", "1"), ("b", "2")]);
    edit.apply().await.unwrap();
    assert_eq!(
        json!(identifiers.list().unwrap()),
        json!({"b": "2", "c": "3"})
    );
}

#[tokio::test]
async fn a_refused_identifier_edit_changes_nothing() {
    let f = Fixture::new();
    let identifiers = f.analytics.associated_identifiers();
    let twenty = (0..20).map(|n| (n.to_string(), "id"));
    identifiers.edit().set(twenty).apply().await.unwrap();

    let edit = identifiers.edit().add("one-more", "id");
    assert!(matches!(edit.apply().await, Err(Error::Validation(_))));
    let edit = identifiers.edit().clear().add("", "id");
    assert!(matches!(edit.apply().await, Err(Error::InvalidValue(_))));
    let edit = identifiers.edit().clear().add("k", "x".repeat(256));
    assert!(matches!(edit.apply().await, Err(Error::Validation(_))));
    assert_eq!(identifiers.list().unwrap().len(), 20);
}

#[tokio::test]
async fn a_clock_that_was_set_back_neither_prolongs_a_session_nor_credits_a_push() {
    let f = Fixture::new();
    f.advance(Duration::from_secs(24 * 3600)).await;
    f.analytics.app_init();
    f.analytics.foreground();
    f.analytics.notification_clicked("push-1").unwrap();
    f.analytics.background();
    let earlier = f.analytics.session_id();

    let restarted = Fixture::restart(f.harness.storage.clone());
    restarted.analytics.app_init();
    assert_ne!(restarted.analytics.session_id(), earlier);
    let tracked = restarted.analytics.track(CustomEvent::new("one"));
    tracked.await.unwrap();
    restarted.deliver().await;
    let events = restarted.sent(WARP9);
    let last = events.last().unwrap();
    assert_eq!(last["data"].get("conversion_send_id"), None);
}

/// The `interaction_type` and `interaction_id` of every custom event sent so far, by event name.
fn interactions(f: &Fixture) -> Vec<(String, Option<String>, Option<String>)> {
    let text = |data: &Value, key: &str| data.get(key).map(|value| value.to_string());
    let sent = f.sent(WARP9);
    let events = sent.iter().map(|event| &event["data"]);
    let events = events.filter_map(|data| {
        let name = data["event_name"].as_str()?.to_owned();
        Some((
            name,
            text(data, "interaction_type"),
            text(data, "interaction_id"),
        ))
    });
    events.collect()
}

#[tokio::test]
async fn a_custom_event_names_the_last_reported_url_as_its_interaction() {
    let f = Fixture::new();
    let track = async |event: CustomEvent| f.analytics.track(event).await.unwrap();
    track(CustomEvent::new("nowhere")).await;
    f.analytics.set_url("app://shop/home");
    f.analytics.set_url("app://shop/cart?step=2#pay");
    track(CustomEvent::new("in_cart")).await;
    track(CustomEvent::new("own").interaction("promo", "spring")).await;
    track(CustomEvent::new("own_id").interaction_id("spring")).await;
    track(CustomEvent::new("own_type").interaction_type("promo")).await;
    f.deliver().await;

    let quoted = |text: &str| Some(format!("\"{text}\""));
    let cart = "app://shop/cart?step=2#pay";
    assert_eq!(
        interactions(&f),
        [
            ("nowhere".to_owned(), None, None),
            ("in_cart".to_owned(), quoted("url"), quoted(cart)),
            ("own".to_owned(), quoted("promo"), quoted("spring")),
            ("own_id".to_owned(), quoted("url"), quoted("spring")),
            ("own_type".to_owned(), quoted("promo"), quoted(cart)),
        ]
    );
}

#[tokio::test]
async fn a_custom_event_names_the_url_from_which_it_was_tracked() {
    let f = Fixture::new();
    f.analytics.set_url("app://shop/orders");
    let tracked = f.analytics.track(CustomEvent::new("ordered"));
    let leave = async { f.analytics.set_url("app://shop/help") };
    let (tracked, ()) = tokio::join!(tracked, leave);
    tracked.unwrap();
    f.deliver().await;
    let orders = Some("\"app://shop/orders\"");
    assert_eq!(interactions(&f)[0].2.as_deref(), orders);
}

#[tokio::test]
async fn an_interaction_type_alone_is_sent_alone_while_no_url_was_reported() {
    let f = Fixture::new();
    let event = CustomEvent::new("typed").interaction_type("promo");
    f.analytics.track(event).await.unwrap();
    f.deliver().await;
    assert_eq!(
        interactions(&f),
        [("typed".to_owned(), Some("\"promo\"".to_owned()), None)]
    );
}

#[tokio::test]
async fn a_reported_url_over_the_limit_is_shortened_like_an_interaction_id() {
    let f = Fixture::new();
    let url = format!("app://shop/{}", "a".repeat(300));
    f.analytics.set_url(url.clone());
    f.analytics.track(CustomEvent::new("deep")).await.unwrap();
    let own = CustomEvent::new("own").interaction("url", url.clone());
    f.analytics.track(own).await.unwrap();
    f.deliver().await;

    let sent = interactions(&f);
    let id = sent[0].2.clone().unwrap();
    // 230 characters of the address, three dots, 20 hex digits and the two quotes of JSON.
    assert_eq!(id.len(), 230 + 3 + 20 + 2);
    assert!(id.starts_with(&format!("\"{}...", &url[..230])), "{id}");
    assert_eq!(sent[1].2, sent[0].2);
}

/// As measured on the Web SDK.
#[tokio::test]
async fn a_session_that_was_not_reported_when_the_channel_was_created_is_not_reported_later() {
    for is_off_from_the_start in [false, true] {
        let first = Fixture::new();
        first.identity.channel.send_replace(None);
        if is_off_from_the_start {
            first.analytics.app_init();
            first.deliver().await;
        }
        let f = Fixture::restart(first.harness.storage.clone());
        f.identity.channel.send_replace(None);
        if is_off_from_the_start {
            f.analytics.set_enabled(false).unwrap();
        }
        f.analytics.app_init();
        f.analytics.set_enabled(false).unwrap();
        f.advance(Duration::from_secs(1)).await;
        f.identity.channel.send_replace(Some("channel-1".into()));
        f.advance(MINUTE).await;

        let next = Fixture::restart(f.harness.storage.clone());
        next.advance(3 * MINUTE).await;
        next.analytics.set_enabled(true).unwrap();
        next.analytics.app_init();
        next.deliver().await;
        assert!(
            next.sent(WEB_EVENTS).is_empty(),
            "off from the start: {is_off_from_the_start}"
        );
    }
}
