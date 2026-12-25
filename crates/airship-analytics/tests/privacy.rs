//! What is collected and kept when features are off, and metered usage.

mod common;

use std::time::Duration;

use airship_analytics::CustomEvent;
use airship_core::{
    Error, Feature, Storage,
    seams::{EventSink, MeteredUsage},
    testing::TEST_EPOCH_MS,
};
use common::{Fixture, USAGE, WARP9, WEB_EVENTS, answer, header, settle};
use serde_json::json;

fn usage(id: &str) -> MeteredUsage {
    MeteredUsage {
        event_id: id.into(),
        usage_type: "in_app_experience_impression".into(),
        product: "product-1".into(),
        entity_id: "message-1".into(),
        reporting_context: Some(json!({"campaign": 1})),
        contact_id: None,
        timestamp_ms: TEST_EPOCH_MS,
    }
}

#[tokio::test]
async fn nothing_is_recorded_while_analytics_are_off() {
    let f = Fixture::new();
    f.analytics.set_enabled(false).unwrap();
    assert!(!f.analytics.is_enabled());

    let tracked = f.analytics.track(CustomEvent::new("one")).await;
    assert_eq!(tracked, Err(Error::AnalyticsDisabled));
    let screen = f.analytics.track_screen("home").await;
    assert_eq!(screen, Err(Error::AnalyticsDisabled));
    let click = f.analytics.notification_clicked("send-1");
    assert_eq!(click, Err(Error::AnalyticsDisabled));
    let identifiers = f.analytics.associated_identifiers();
    let edit = identifiers.edit().add("a", "1").apply().await;
    assert_eq!(edit, Err(Error::AnalyticsDisabled));
    assert!(identifiers.list().unwrap().is_empty());
    f.analytics.app_init();
    f.analytics.foreground();
    assert_eq!(f.analytics.session_id(), None);
    f.advance(Duration::from_secs(3600)).await;
    assert!(f.requests("").is_empty());

    f.analytics.set_enabled(true).unwrap();
    f.analytics.track(CustomEvent::new("two")).await.unwrap();
    f.deliver().await;
    assert_eq!(f.sent_names(), ["two"]);
}

#[tokio::test]
async fn analytics_are_enabled_only_with_a_channel() {
    let f = Fixture::new();
    assert!(f.analytics.is_enabled());
    f.identity.channel.send_replace(None);
    assert!(!f.analytics.is_enabled());
}

#[tokio::test]
async fn an_event_is_checked_before_the_channel_and_the_channel_before_privacy() {
    // What is in effect, and the answers without a channel and with one.
    let missing = Err(Error::MissingChannel);
    let table = [
        ([].into(), missing.clone(), Ok(())),
        (
            [Feature::Analytics].into(),
            missing.clone(),
            Err(Error::AnalyticsDisabled),
        ),
        (
            Feature::ALL.into(),
            missing,
            Err(Error::DataCollectionDisabled),
        ),
    ];
    for (off, without_channel, with_channel) in table {
        let f = Fixture::new();
        let off: airship_core::FeatureSet = off;
        f.harness.context.privacy.disable(off.clone()).unwrap();
        for (channel, answer) in [(None, without_channel), (Some("channel-1"), with_channel)] {
            f.identity.channel.send_replace(channel.map(Into::into));
            let row = format!("off: {off:?}, channel: {channel:?}");
            let tracked = f.analytics.track(CustomEvent::new("app_opened")).await;
            assert_eq!(tracked.map(drop), answer, "{row}");
            let too_long = "a".repeat(256);
            for (what, event) in [
                ("empty name", CustomEvent::new("")),
                ("long name", CustomEvent::new(&too_long)),
                (
                    "long transaction id",
                    CustomEvent::new("app_opened").transaction_id(&too_long),
                ),
            ] {
                let invalid = f.analytics.track(event).await;
                assert!(
                    matches!(invalid, Err(Error::Validation(_))),
                    "{what}, {row}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_screen_is_refused_for_the_analytics_whatever_else_is_off() {
    for off in [vec![Feature::Analytics], Feature::ALL.to_vec()] {
        let f = Fixture::new();
        f.harness.context.privacy.disable(off).unwrap();
        let refused = Err(Error::AnalyticsDisabled);
        assert_eq!(f.analytics.track_screen("home").await, refused);
        assert_eq!(f.analytics.clear_screen().await, refused);
    }
}

#[tokio::test]
async fn turning_analytics_off_discards_queued_reports() {
    for by_handle in [true, false] {
        let f = Fixture::new();
        f.analytics.track_screen("home").await.unwrap();
        f.analytics.track(CustomEvent::new("one")).await.unwrap();
        let privacy = &f.harness.context.privacy;
        if by_handle {
            f.analytics.set_enabled(false).unwrap();
        } else {
            privacy.disable([Feature::Analytics]).unwrap();
        }
        // Coming straight back on must not rescue what was queued before.
        privacy.enable([Feature::Analytics]).unwrap();
        f.advance(Duration::from_secs(3600)).await;
        assert!(f.requests("").is_empty(), "by_handle: {by_handle}");
        assert_eq!(f.analytics.session_id(), None);
        assert_eq!(f.analytics.current_screen(), None);

        let restarted = Fixture::restart(f.harness.storage.clone());
        restarted.deliver().await;
        assert!(restarted.requests("").is_empty());
    }
}

#[tokio::test]
async fn what_happens_right_after_analytics_came_back_is_reported() {
    let f = Fixture::new();
    settle().await;
    f.analytics.set_enabled(false).unwrap();
    f.analytics.set_enabled(true).unwrap();
    f.analytics.foreground();
    f.analytics.notification_clicked("push-1").unwrap();
    let button = f.analytics.notification_button_clicked("push-1", "yes");
    button.unwrap();
    f.deliver().await;
    assert_eq!(f.sent_names(), ["button--yes"]);
    let web_events = f.sent(WEB_EVENTS);
    let types: Vec<_> = web_events.iter().map(|e| &e["event_type"]).collect();
    assert_eq!(types, ["click"]);
}

/// As measured on the Web SDK, apart from the storage.
#[tokio::test]
async fn a_session_that_began_while_analytics_were_off_is_only_named_in_events() {
    let f = Fixture::new();
    f.analytics.set_enabled(false).unwrap();
    f.analytics.app_init();
    f.analytics.foreground();
    let privacy = &f.harness.context.privacy;
    privacy.disable([Feature::Push]).unwrap();
    let stored = f.harness.storage.get("analytics_session").unwrap();
    assert_eq!(stored, None);

    f.analytics.set_enabled(true).unwrap();
    f.analytics.track(CustomEvent::new("one")).await.unwrap();
    f.deliver().await;
    let session = f.analytics.session_id();
    assert!(session.is_some());
    assert_eq!(f.sent(WARP9)[0]["data"]["session_id"], json!(session));
    assert!(f.sent(WEB_EVENTS).is_empty());

    let restarted = Fixture::restart(f.harness.storage.clone());
    restarted.analytics.app_init();
    restarted.deliver().await;
    assert_eq!(restarted.analytics.session_id(), session);
    assert!(restarted.sent(WEB_EVENTS).is_empty());
}

/// As measured on the Web SDK.
#[tokio::test]
async fn switching_analytics_off_ends_the_session_until_a_start_after_a_break() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.deliver().await;
    assert_eq!(f.sent(WEB_EVENTS).len(), 1);
    f.analytics.set_enabled(false).unwrap();
    f.analytics.set_enabled(true).unwrap();
    f.analytics.background();
    f.analytics.foreground();
    f.analytics.track(CustomEvent::new("one")).await.unwrap();
    f.deliver().await;
    assert_eq!(f.sent(WARP9)[0]["data"].get("session_id"), None);
    assert_eq!(f.sent(WEB_EVENTS).len(), 1);

    let mut storage = f.harness.storage.clone();
    for (minutes, begins) in [(5, false), (36, true)] {
        let later = Fixture::restart(storage);
        later.advance(Duration::from_secs(minutes * 60)).await;
        later.analytics.app_init();
        later
            .analytics
            .track(CustomEvent::new("two"))
            .await
            .unwrap();
        later.deliver().await;
        let event = &later.sent(WARP9)[0];
        assert_eq!(event["data"].get("session_id").is_some(), begins);
        assert_eq!(later.sent(WEB_EVENTS).len(), usize::from(begins));
        storage = later.harness.storage.clone();
    }
}

#[tokio::test]
async fn an_opt_out_without_a_session_forgets_the_clicked_push() {
    let stored = |f: &Fixture| f.harness.storage.get("analytics_session").unwrap();
    let names_push = |f: &Fixture| stored(f).is_some_and(|it| it.to_string().contains("send-1"));
    for all in [false, true] {
        let opt_out = |f: &Fixture| {
            let privacy = &f.harness.context.privacy;
            if all {
                privacy.set_data_collection_enabled(false).unwrap();
            } else {
                f.analytics.set_enabled(false).unwrap();
            }
        };

        let before_the_start = Fixture::new();

        let after_a_switch = Fixture::new();
        after_a_switch.analytics.app_init();
        opt_out(&after_a_switch);
        let privacy = &after_a_switch.harness.context.privacy;
        privacy.set_data_collection_enabled(true).unwrap();

        for f in [before_the_start, after_a_switch] {
            assert_eq!(f.analytics.session_id(), None);
            f.analytics.notification_clicked("send-1").unwrap();
            assert!(names_push(&f));
            let of_the_click = stored(&f).unwrap();
            opt_out(&f);
            assert!(!names_push(&f), "all: {all}");

            // Left by a run that ended before it could forget.
            let storage = f.harness.storage.clone();
            storage.set("analytics_session", of_the_click).unwrap();
            assert!(!names_push(&Fixture::restart(storage)), "all: {all}");
        }
    }
}

/// The reporter keeps going until it is refused, so the change always arrives in the middle.
#[tokio::test(flavor = "multi_thread")]
async fn no_report_survives_a_change_it_raced_with() {
    let f = Fixture::new();
    for _ in 0..30 {
        f.analytics.set_enabled(true).unwrap();
        let (started, has_started) = std::sync::mpsc::channel();
        let clicker = f.analytics.clone();
        let clicks = std::thread::spawn(move || {
            while clicker.notification_button_clicked("push-1", "yes").is_ok() {
                let _ = started.send(());
                std::thread::yield_now();
            }
        });
        has_started.recv().unwrap();
        f.analytics.set_enabled(false).unwrap();
        clicks.join().unwrap();
        assert_eq!(f.analytics.session_id(), None);
        let stored = f.harness.storage.get("analytics_events").unwrap();
        assert_eq!(stored, None);
    }
}

#[tokio::test]
async fn reports_left_from_an_earlier_run_are_discarded_when_analytics_are_off() {
    let f = Fixture::new();
    f.harness.transport.set_handler(answer(500));
    f.analytics.track(CustomEvent::new("one")).await.unwrap();
    f.deliver().await;
    let storage = f.harness.storage.clone();
    drop(f.analytics);
    settle().await;
    let privacy = f.harness.context.privacy;
    privacy.disable([Feature::Analytics]).unwrap();

    let restarted = Fixture::restart(storage);
    restarted.analytics.set_enabled(true).unwrap();
    restarted.deliver().await;
    assert!(restarted.requests("").is_empty());
}

#[tokio::test]
async fn turning_analytics_off_removes_the_associated_identifiers() {
    let f = Fixture::new();
    let identifiers = f.analytics.associated_identifiers();
    identifiers.edit().add("a", "1").apply().await.unwrap();
    f.analytics.set_enabled(false).unwrap();
    assert!(identifiers.list().unwrap().is_empty());
}

#[tokio::test]
async fn a_remote_switch_off_holds_reports_back_and_keeps_them() {
    let f = Fixture::new();
    f.analytics.set_metered_usage_enabled(true);
    let identifiers = f.analytics.associated_identifiers();
    identifiers.edit().add("a", "1").apply().await.unwrap();
    f.analytics.app_init();
    f.analytics.track(CustomEvent::new("one")).await.unwrap();
    let session = f.analytics.session_id();
    assert!(session.is_some());
    let privacy = f.harness.context.privacy.clone();
    privacy.set_remotely_disabled(Feature::ALL.into());
    assert!(f.analytics.track(CustomEvent::new("two")).await.is_err());
    f.advance(Duration::from_secs(3600)).await;
    f.analytics.flush(Duration::from_secs(5)).await.unwrap();
    assert!(f.requests("").is_empty());
    assert_eq!(f.analytics.session_id(), session);
    assert_eq!(identifiers.list().unwrap().len(), 1);

    privacy.set_remotely_disabled(Default::default());
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one"]);
}

#[tokio::test]
async fn a_remote_switch_off_is_not_time_on_a_screen() {
    let f = Fixture::new();
    f.analytics.foreground();
    f.analytics.track_screen("home").await.unwrap();
    f.advance(Duration::from_secs(10)).await;
    let privacy = f.harness.context.privacy.clone();
    privacy.set_remotely_disabled(Feature::ALL.into());
    f.advance(Duration::from_secs(3600)).await;
    privacy.set_remotely_disabled(Default::default());
    assert_eq!(f.analytics.current_screen().as_deref(), Some("home"));
    f.advance(Duration::from_secs(5)).await;
    f.analytics.track_screen("search").await.unwrap();
    f.deliver().await;
    let events = f.sent(WARP9);
    let screens = events.iter().filter(|it| it["type"] == "screen_tracking");
    let durations: Vec<_> = screens.map(|it| &it["data"]["duration"]).collect();
    assert_eq!(durations, ["5.000"]);
}

#[tokio::test]
async fn a_remote_switch_off_of_everything_answers_as_an_opt_out() {
    let f = Fixture::new();
    let privacy = f.harness.context.privacy.clone();
    privacy.set_remotely_disabled(Feature::ALL.into());
    let tracked = f.analytics.track(CustomEvent::new("one")).await;
    assert_eq!(tracked, Err(Error::DataCollectionDisabled));
    let recorded = f.analytics.record_usage(usage("u-1")).await;
    assert_eq!(recorded, Err(Error::DataCollectionDisabled));
}

#[tokio::test]
async fn a_damaged_queue_is_removed_when_analytics_are_off() {
    let f = Fixture::new();
    let storage = f.harness.storage.clone();
    f.harness.context.privacy.disable(Feature::ALL).unwrap();
    let keys = [
        "analytics_events",
        "analytics_web_events",
        "analytics_usage",
    ];
    for key in keys {
        storage.set(key, json!("contact-1")).unwrap();
    }
    let restarted = Fixture::restart(storage);
    for key in keys {
        assert_eq!(restarted.harness.storage.get(key).unwrap(), None, "{key}");
    }
}

#[tokio::test]
async fn an_opt_out_during_a_remote_switch_off_discards_reports() {
    let f = Fixture::new();
    f.analytics.track(CustomEvent::new("one")).await.unwrap();
    let privacy = f.harness.context.privacy.clone();
    privacy.set_remotely_disabled([Feature::Analytics].into());
    f.analytics.set_enabled(false).unwrap();
    f.analytics.set_enabled(true).unwrap();
    privacy.set_remotely_disabled(Default::default());
    f.advance(Duration::from_secs(3600)).await;
    assert!(f.requests("").is_empty());
}

#[tokio::test]
async fn a_screen_shown_during_a_remote_switch_off_counts_from_its_end() {
    let f = Fixture::new();
    let privacy = f.harness.context.privacy.clone();
    f.analytics.track_screen("a").await.unwrap();
    f.advance(Duration::from_secs(10)).await;
    privacy.set_remotely_disabled([Feature::Analytics].into());
    let shown = f.analytics.track_screen("b").await;
    assert_eq!(shown, Err(Error::AnalyticsDisabled));
    f.advance(Duration::from_secs(100)).await;
    privacy.set_remotely_disabled(Default::default());
    f.advance(Duration::from_secs(300)).await;
    f.analytics.track_screen("c").await.unwrap();
    f.deliver().await;
    let visits: Vec<_> = (f.sent(WARP9).iter())
        .filter(|event| event["type"] == "screen_tracking")
        .map(|event| {
            (
                event["data"]["screen"].clone(),
                event["data"]["duration"].clone(),
            )
        })
        .collect();
    assert_eq!(visits, [(json!("b"), json!("300.000"))]);
}

#[tokio::test]
async fn disabling_data_collection_discards_everything() {
    let f = Fixture::new();
    f.analytics.set_metered_usage_enabled(true);
    let identifiers = f.analytics.associated_identifiers();
    identifiers.edit().add("a", "1").apply().await.unwrap();
    f.analytics.track(CustomEvent::new("one")).await.unwrap();
    f.analytics.record_usage(usage("u-1")).await.unwrap();

    let privacy = f.harness.context.privacy.clone();
    privacy.set_data_collection_enabled(false).unwrap();
    let tracked = f.analytics.track(CustomEvent::new("two")).await;
    assert_eq!(tracked, Err(Error::DataCollectionDisabled));
    let recorded = f.analytics.record_usage(usage("u-2")).await;
    assert_eq!(recorded, Err(Error::DataCollectionDisabled));
    settle().await;
    privacy.set_data_collection_enabled(true).unwrap();
    f.advance(Duration::from_secs(3600)).await;
    assert!(f.requests("").is_empty());
    assert!(identifiers.list().unwrap().is_empty());
}

#[tokio::test]
async fn metered_usage_names_the_channel_and_contact() {
    let f = Fixture::new();
    f.analytics.set_metered_usage_enabled(true);
    f.analytics.record_usage(usage("u-1")).await.unwrap();
    f.deliver().await;

    let request = &f.requests(USAGE)[0];
    assert_eq!(header(request, "X-UA-Channel-ID"), Some("channel-1"));
    assert_eq!(header(request, "X-UA-Device-Family"), Some("web"));
    assert_eq!(header(request, "X-UA-Appkey"), Some("test-app-key"));
    assert_eq!(
        airship_core::testing::json_body(request),
        json!({"usage": [{
            "event_id": "u-1",
            "usage_type": "web_impression",
            "product": "product-1",
            "occurred": "2026-01-01T00:00:00",
            "entity_id": "message-1",
            "reporting_context": {"campaign": 1},
            "contact_id": "contact-1",
        }]})
    );
}

#[tokio::test]
async fn metered_usage_is_sent_anonymously_while_analytics_are_off() {
    let f = Fixture::new();
    f.analytics.set_metered_usage_enabled(true);
    f.analytics
        .record_usage(usage("queued-before"))
        .await
        .unwrap();
    settle().await;
    f.analytics.set_enabled(false).unwrap();
    let after = MeteredUsage {
        contact_id: Some("contact-1".into()),
        ..usage("recorded-after")
    };
    f.analytics.record_usage(after).await.unwrap();
    f.deliver().await;

    let request = &f.requests(USAGE)[0];
    assert_eq!(header(request, "X-UA-Channel-ID"), None);
    let anonymous = |id: &str| {
        json!({
            "event_id": id,
            "usage_type": "web_impression",
            "product": "product-1",
            "occurred": "2026-01-01T00:00:00",
        })
    };
    assert_eq!(
        f.sent(USAGE),
        [anonymous("queued-before"), anonymous("recorded-after")]
    );
}

#[tokio::test]
async fn metered_usage_follows_app_config() {
    let f = Fixture::new();
    f.analytics.record_usage(usage("early")).await.unwrap();
    f.advance(Duration::from_secs(3600)).await;
    assert!(f.requests(USAGE).is_empty());

    let restarted = Fixture::restart(f.harness.storage.clone());
    restarted.analytics.set_metered_usage_enabled(true);
    let unnamed = MeteredUsage {
        product: String::new(),
        ..usage("no-product")
    };
    restarted.analytics.record_usage(unnamed).await.unwrap();
    restarted.deliver().await;
    restarted.analytics.set_metered_usage_enabled(false);
    restarted
        .analytics
        .record_usage(usage("late"))
        .await
        .unwrap();
    restarted.analytics.set_metered_usage_enabled(true);
    restarted.deliver().await;
    let sent = restarted.sent(USAGE);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["event_id"], "early");
}
