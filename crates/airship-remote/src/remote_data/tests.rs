use std::{
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

use airship_core::{
    Config, Feature, HttpRequest, HttpResponse, MemoryStorage, PARITY_VERSION, Storage,
    SystemClock,
    config::Credential,
    seams::AppEvent,
    testing::{TEST_EPOCH_MS, TestHarness, harness, harness_with, json_response, test_config},
};
use serde_json::{Value, json};

use super::*;
use crate::testing::{
    APP_PATH, CONTACT_PATH, FIRST_MODIFIED, FakeIdentity, listing, listing_modified, payload,
    remote_data, serve, settle,
};

const INTERVAL: Duration = Duration::from_secs(5 * 60);

pub(super) fn types(remote: &RemoteData) -> Vec<String> {
    let snapshot = remote.watch().borrow().clone();
    let types = snapshot.payloads.iter().map(|p| p.payload_type.clone());
    types.collect()
}

fn query(request: &HttpRequest) -> Vec<(&str, &str)> {
    let query = request.url.split_once('?').map_or("", |(_, query)| query);
    query.split('&').filter_map(|p| p.split_once('=')).collect()
}

/// The listings that were asked for, in order.
fn listings(harness: &TestHarness) -> Vec<&'static str> {
    let requests = harness.transport.requests().into_iter();
    requests
        .map(|request| {
            if request.url.contains(CONTACT_PATH) {
                return CONTACT_PATH;
            }
            assert!(request.url.contains(APP_PATH), "{}", request.url);
            APP_PATH
        })
        .collect()
}

fn not_modified() -> airship_core::Result<HttpResponse> {
    json_response(304, Value::Null)
}

/// Serves an app listing that switches the contact source on, and a listing per contact.
pub(super) fn serve_with_contact(harness: &TestHarness) {
    harness.transport.set_handler(answer_with_contact);
}

pub(super) fn answer_with_contact(request: &HttpRequest) -> airship_core::Result<HttpResponse> {
    if request.url.contains(APP_PATH) {
        return listing(json!([payload(
            "app_config",
            json!({ "fetch_contact_remote_data": true })
        )]));
    }
    let personal = if request.url.contains("contact-1") {
        "for_contact_1"
    } else {
        "for_contact_2"
    };
    listing(json!([payload(personal, json!({}))]))
}

#[tokio::test]
async fn fetches_the_app_listing_with_the_inputs_that_shape_it() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({ "feature_flags": [] }));
    let remote = remote_data(&harness);
    assert!(!remote.watch().borrow().is_loaded);

    let snapshot = remote.latest().await.unwrap();

    let [request] = &harness.transport.requests()[..] else {
        panic!("expected one request");
    };
    assert!(
        request
            .url
            .contains("/api/remote-data/app/test-app-key/web/?"),
        "{}",
        request.url
    );
    let random = harness.storage.get("remote_data.random_value").unwrap();
    let random = random.unwrap().to_string();
    assert_eq!(
        query(request),
        [
            ("sdk_version", PARITY_VERSION),
            ("random_value", random.as_str()),
            ("language", "en"),
            ("country", "US"),
        ]
    );
    assert_eq!(request.header("If-Modified-Since"), None);
    assert!(snapshot.is_loaded);
    let [payload] = &snapshot.payloads[..] else {
        panic!("expected one payload");
    };
    assert_eq!(payload.payload_type, "feature_flags");
    assert_eq!(payload.timestamp_ms, TEST_EPOCH_MS);
    assert_eq!(payload.info.last_modified.as_deref(), Some(FIRST_MODIFIED));
    assert_eq!(payload.info.source, RemoteDataSource::App);
}

#[tokio::test]
async fn a_start_asks_for_changes_once_the_stored_listings_are_five_minutes_old() {
    let first = harness();
    serve_with_contact(&first);
    remote_data(&first).refresh().await.unwrap();
    let random = query(&first.transport.requests()[0])[1].1.to_owned();

    for (pause, asked) in [
        (INTERVAL - Duration::from_secs(1), &[][..]),
        (INTERVAL, &[APP_PATH, CONTACT_PATH][..]),
    ] {
        let next = harness_with(test_config(), first.storage.clone());
        next.clock.advance(pause);
        next.transport.set_handler(|_| not_modified());
        let remote = remote_data(&next);
        assert!(remote.watch().borrow().is_loaded);
        assert_eq!(types(&remote), ["app_config", "for_contact_1"]);

        remote.start();
        settle().await;
        remote.latest().await.unwrap();

        assert_eq!(listings(&next), asked, "{pause:?} after the first run");
        for request in next.transport.requests() {
            assert_eq!(request.header("If-Modified-Since"), Some(FIRST_MODIFIED));
            assert_eq!(query(&request)[1].1, random);
        }
        assert_eq!(types(&remote), ["app_config", "for_contact_1"]);
    }
}

#[tokio::test]
async fn the_fetch_time_stands_in_for_a_missing_last_modified_header() {
    let harness = harness();
    harness
        .transport
        .set_handler(|_| json_response(200, json!({ "ok": true, "payloads": [] })));
    let remote = remote_data(&harness);
    remote.refresh().await.unwrap();
    remote.refresh().await.unwrap();
    assert_eq!(
        harness.transport.requests()[1].header("If-Modified-Since"),
        Some("Thu, 01 Jan 2026 00:00:00 GMT")
    );
}

#[tokio::test]
async fn a_malformed_payload_does_not_cost_its_neighbours() {
    let harness = harness();
    harness.transport.set_handler(|_| {
        listing(json!([
            4,
            { "data": {} },
            { "type": "kept", "timestamp": "nonsense", "data": 1, "extra": true },
            payload("also_kept", json!({}))
        ]))
    });
    let remote = remote_data(&harness);
    remote.refresh().await.unwrap();
    assert_eq!(types(&remote), ["kept", "also_kept"]);
}

#[tokio::test]
async fn a_failed_refresh_keeps_the_cached_listing() {
    let harness = harness();
    let remote = remote_data(&harness);

    for answer in [
        json_response(503, Value::Null),
        json_response(200, json!({ "ok": false })),
        not_modified(),
    ] {
        harness.transport.set_handler(move |_| answer.clone());
        assert!(remote.refresh().await.is_err());
        assert!(remote.latest().await.is_err());
        assert!(remote.watch().borrow().is_loaded);
    }

    serve(&harness, "feature_flags", json!({}));
    remote.refresh().await.unwrap();
    harness
        .transport
        .set_handler(|_| Err(Error::Network("offline".into())));
    assert_eq!(
        remote.refresh().await,
        Err(Error::Network("offline".into()))
    );
    assert_eq!(remote.latest().await.unwrap().payloads.len(), 1);
}

#[tokio::test]
async fn a_listing_is_confirmed_once_the_server_answered_for_it_in_this_run() {
    let first = harness();
    serve(&first, "feature_flags", json!({}));
    let remote = remote_data(&first);
    assert!(!remote.watch().borrow().is_confirmed);
    remote.refresh().await.unwrap();
    assert!(remote.watch().borrow().is_confirmed);

    let next = harness_with(test_config(), first.storage.clone());
    next.clock.advance(INTERVAL);
    let remote = remote_data(&next);
    let mut updates = remote.watch();
    let stored = updates.borrow_and_update().payloads.clone();
    next.transport
        .set_handler(|_| Err(Error::Network("offline".into())));
    assert!(remote.refresh().await.is_err());
    assert!(!updates.borrow().is_confirmed);

    next.transport.set_handler(|_| not_modified());
    remote.refresh().await.unwrap();
    assert!(updates.has_changed().unwrap());
    let snapshot = updates.borrow_and_update().clone();
    assert!(snapshot.is_confirmed);
    assert_eq!(snapshot.payloads, stored);
}

#[tokio::test]
async fn concurrent_readers_share_one_request() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    let (a, b, c) = tokio::join!(remote.latest(), remote.latest(), remote.latest());
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    assert_eq!(harness.transport.requests().len(), 1);
}

#[tokio::test]
async fn the_loop_refreshes_on_start_and_at_each_interval_until_the_handle_is_dropped() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    remote.start();
    remote.start();
    settle().await;
    assert_eq!(harness.transport.requests().len(), 1);

    harness.clock.advance(INTERVAL - Duration::from_secs(1));
    settle().await;
    assert_eq!(harness.transport.requests().len(), 1);
    harness.clock.advance(Duration::from_secs(1));
    settle().await;
    assert_eq!(harness.transport.requests().len(), 2);

    drop(remote);
    harness.clock.advance(INTERVAL * 3);
    settle().await;
    assert_eq!(harness.transport.requests().len(), 2);
}

#[tokio::test]
async fn failures_are_retried_with_growing_delays() {
    let harness = harness();
    harness
        .transport
        .set_handler(|_| json_response(500, Value::Null));
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    assert_eq!(harness.transport.requests().len(), 1);

    for (attempt, delay) in [5, 10, 20, 40, 80, 160, 300, 300].into_iter().enumerate() {
        harness
            .clock
            .advance(Duration::from_millis(delay * 1000 - 1));
        settle().await;
        assert_eq!(harness.transport.requests().len(), attempt + 1);
        assert_eq!(remote.latest().await.unwrap_err().status(), Some(500));
        harness.clock.advance(Duration::from_millis(1));
        settle().await;
        assert_eq!(harness.transport.requests().len(), attempt + 2);
    }

    serve(&harness, "feature_flags", json!({}));
    harness.clock.advance(INTERVAL);
    settle().await;
    assert_eq!(types(&remote), ["feature_flags"]);
}

#[tokio::test]
async fn nothing_is_polled_in_the_background_and_foreground_catches_up() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    harness.transport.clear();

    // Too soon after the last refresh for a return to the foreground to matter.
    harness.context.app_events.emit(AppEvent::Background);
    harness.context.app_events.emit(AppEvent::Foreground);
    settle().await;
    assert!(harness.transport.requests().is_empty());

    harness.context.app_events.emit(AppEvent::Background);
    settle().await;
    // The timer that was already running ends in at most one refresh.
    harness.clock.advance(INTERVAL);
    settle().await;
    harness.transport.clear();
    harness.clock.advance(INTERVAL * 4);
    settle().await;
    assert!(harness.transport.requests().is_empty());

    harness.context.app_events.emit(AppEvent::Foreground);
    settle().await;
    assert_eq!(harness.transport.requests().len(), 1);
}

#[tokio::test]
async fn a_locale_change_fetches_a_whole_new_listing() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    remote.start();
    settle().await;

    harness
        .context
        .locale
        .set("fr-CA".parse().unwrap())
        .unwrap();
    assert!(!remote.is_app_listing_current());
    assert_eq!(types(&remote), ["feature_flags"]);
    settle().await;

    let requests = harness.transport.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        query(&requests[1])[2..],
        [("language", "fr"), ("country", "CA")]
    );
    assert_eq!(requests[1].header("If-Modified-Since"), None);
    assert!(remote.is_app_listing_current());
}

#[tokio::test]
async fn contact_content_joins_the_listing_when_app_config_allows_it() {
    let harness = harness();
    serve_with_contact(&harness);
    let remote = remote_data(&harness);
    remote.latest().await.unwrap();

    assert_eq!(types(&remote), ["app_config", "for_contact_1"]);
    let [request] = &harness.transport.requests_to(CONTACT_PATH)[..] else {
        panic!("expected one contact request");
    };
    assert!(
        request
            .url
            .contains("/api/remote-data-contact/web/contact-1?sdk_version="),
        "{}",
        request.url
    );
    assert_eq!(request.header("Authorization"), Some("Bearer token-1"));
    let snapshot = remote.watch().borrow().clone();
    assert_eq!(
        snapshot.payloads[1].info.contact_id,
        Some("contact-1".into())
    );
}

#[tokio::test]
async fn a_rejected_contact_token_is_renewed_once() {
    let harness = harness();
    harness.transport.set_handler(|request| {
        if request.url.contains(APP_PATH) {
            return listing(json!([payload(
                "app_config",
                json!({ "fetch_contact_remote_data": true })
            )]));
        }
        match request.header("Authorization") {
            Some("Bearer token-1-renewed") => listing(json!([payload("personal", json!({}))])),
            _ => json_response(401, Value::Null),
        }
    });
    let remote = remote_data(&harness);
    remote.latest().await.unwrap();
    assert_eq!(types(&remote), ["app_config", "personal"]);
    assert_eq!(harness.transport.requests_to(CONTACT_PATH).len(), 2);
}

#[tokio::test]
async fn content_of_the_previous_contact_disappears_at_once() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.start();
    settle().await;
    let old = remote.watch().borrow().payloads[1].info.clone();
    assert!(remote.is_current(&old).await);

    *identity.contact_id.lock() = "contact-2".into();
    remote.contact_changed(&"contact-2".into());
    assert_eq!(types(&remote), ["app_config"]);
    settle().await;
    assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
    assert!(!remote.is_current(&old).await);
}

#[tokio::test]
async fn a_listing_that_arrives_for_the_previous_contact_makes_way_for_the_new_one_at_once() {
    let harness = harness();
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    let to_switch = Mutex::new(Some(remote.clone()));
    harness.transport.set_handler(move |request| {
        if request.url.contains("contact-1")
            && let Some(remote) = to_switch.lock().take()
        {
            *identity.contact_id.lock() = "contact-2".into();
            remote.contact_changed(&"contact-2".into());
        }
        answer_with_contact(request)
    });
    remote.latest().await.unwrap();
    assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
}

#[tokio::test]
async fn readers_notice_a_new_contact_without_being_told() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.latest().await.unwrap();
    *identity.contact_id.lock() = "contact-2".into();
    remote.latest().await.unwrap();
    assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
}

#[tokio::test]
async fn nobody_waits_for_ever_for_a_contact() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    identity.is_offline.send_replace(true);
    let remote = RemoteData::new(harness.context.clone(), identity).unwrap();
    let reader = tokio::spawn({
        let remote = remote.clone();
        async move { remote.latest().await }
    });
    settle().await;
    assert!(harness.transport.requests().is_empty());
    harness.clock.advance(Duration::from_secs(5));
    settle().await;
    assert_eq!(listings(&harness), [APP_PATH]);
    assert!(!reader.is_finished());
    harness.clock.advance(Duration::from_secs(10));
    assert_eq!(reader.await.unwrap().unwrap().payloads.len(), 1);
}

#[tokio::test]
async fn nothing_is_asked_for_before_the_app_wants_a_channel() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    identity.has_channel.send_replace(false);
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.start();
    for _ in 0..3 {
        settle().await;
        harness.clock.advance(INTERVAL);
    }
    assert_eq!(remote.refresh().await, Err(Error::MissingChannel));
    assert_eq!(remote.latest().await, Err(Error::MissingChannel));
    assert!(harness.transport.requests().is_empty());

    identity.has_channel.send_replace(true);
    settle().await;
    assert_eq!(listings(&harness), [APP_PATH, CONTACT_PATH]);
    assert_eq!(types(&remote), ["app_config", "for_contact_1"]);
}

/// Until the server has answered, a contact has a local id that is announced like any other.
#[tokio::test]
async fn each_listing_is_asked_for_once_per_contact() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.start();
    for contact in ["contact-1", "contact-2"] {
        identity.is_offline.send_replace(true);
        remote.contact_changed(&"stand-in".into());
        settle().await;
        assert!(harness.transport.requests().is_empty());

        *identity.contact_id.lock() = contact.into();
        remote.contact_changed(&contact.into());
        identity.is_offline.send_replace(false);
        settle().await;
        let mut asked = listings(&harness);
        asked.sort_unstable();
        assert_eq!(asked, [CONTACT_PATH, APP_PATH], "{contact}");
        harness.transport.clear();
    }
}

/// After a channel was replaced, for example.
#[tokio::test]
async fn a_new_token_may_come_with_another_contact() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.latest().await.unwrap();
    harness.transport.clear();

    *identity.contact_of_next_token.lock() = Some("contact-2".into());
    remote.refresh().await.unwrap();
    let of_the_previous = harness.transport.requests_to("contact-1");
    assert!(of_the_previous.is_empty());
    assert_eq!(listings(&harness), [APP_PATH, CONTACT_PATH]);
    assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
}

#[tokio::test]
async fn a_token_of_another_contact_is_not_sent() {
    let harness = harness();
    let identity = FakeIdentity::new();
    let changing = identity.clone();
    harness.transport.set_handler(move |request| {
        if request.url.contains("contact-1") {
            *changing.contact_of_next_token.lock() = Some("contact-2".into());
            return json_response(401, Value::Null);
        }
        answer_with_contact(request)
    });
    let remote = RemoteData::new(harness.context.clone(), identity).unwrap();
    remote.latest().await.unwrap();
    assert_eq!(harness.transport.requests_to("contact-1").len(), 1);

    remote.refresh().await.unwrap();
    assert_eq!(harness.transport.requests_to("contact-1").len(), 1);
    assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
}

#[tokio::test]
async fn contacts_that_come_back_are_no_change_of_contact() {
    let contacts = [Feature::Contacts];
    let contacts_and_messages = [Feature::Contacts, Feature::InAppAutomation];
    for (chosen, asked) in [
        (&contacts[..], &[][..]),
        (&contacts_and_messages[..], &[CONTACT_PATH][..]),
    ] {
        let harness = harness();
        serve_with_contact(&harness);
        let identity = FakeIdentity::new();
        let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
        remote.start();
        settle().await;
        let privacy = &harness.context.privacy;
        privacy.disable(Feature::ALL).unwrap();
        settle().await;
        harness.transport.clear();

        *identity.contact_id.lock() = "contact-2".into();
        privacy.enable(chosen.iter().copied()).unwrap();
        remote.contact_changed(&"contact-2".into());
        settle().await;
        assert_eq!(listings(&harness), asked, "{chosen:?}");

        remote.latest().await.unwrap();
        assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
        assert_eq!(listings(&harness), [CONTACT_PATH]);
    }
}

#[tokio::test]
async fn contact_content_is_hidden_while_airship_switches_contacts_off() {
    let harness = harness();
    serve_with_contact(&harness);
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    let privacy = &harness.context.privacy;
    privacy.disable([Feature::InAppAutomation]).unwrap();
    privacy.set_remotely_disabled([Feature::Contacts].into());
    settle().await;
    assert_eq!(types(&remote), ["app_config"]);
}

#[tokio::test]
async fn disabling_contacts_deletes_contact_content() {
    let harness = harness();
    serve_with_contact(&harness);
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    assert_eq!(types(&remote).len(), 2);

    harness
        .context
        .privacy
        .disable([Feature::Contacts])
        .unwrap();
    settle().await;
    assert_eq!(types(&remote), ["app_config"]);
    assert_eq!(harness.storage.get("remote_data.contact").unwrap(), None);
}

/// The storage of an app that quit with a listing of its contact.
async fn storage_with_contact_content() -> MemoryStorage {
    let harness = harness();
    serve_with_contact(&harness);
    remote_data(&harness).refresh().await.unwrap();
    assert!(is_contact_content_kept(&harness.storage));
    harness.storage
}

fn is_contact_content_kept(storage: &MemoryStorage) -> bool {
    storage.documents().contains_key("remote_data.contact")
}

#[tokio::test]
async fn contact_content_is_deleted_during_the_opt_out() {
    let harness = harness();
    serve_with_contact(&harness);
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    let privacy = &harness.context.privacy;
    privacy.disable([Feature::Contacts]).unwrap();
    assert!(
        !is_contact_content_kept(&harness.storage),
        "a quit leaves it"
    );
}

#[tokio::test]
async fn a_stored_listing_is_shown_only_to_the_contact_it_is_for() {
    for (contact, shown, is_kept) in [
        ("contact-1", &["app_config", "for_contact_1"][..], true),
        ("contact-2", &["app_config"][..], false),
    ] {
        let storage = storage_with_contact_content().await;
        let next = harness_with(test_config(), storage.clone());
        serve_with_contact(&next);
        let identity = FakeIdentity::new();
        *identity.contact_id.lock() = contact.into();
        let remote = RemoteData::new(next.context.clone(), identity).unwrap();
        assert_eq!(types(&remote), shown, "{contact}");
        assert_eq!(is_contact_content_kept(&storage), is_kept, "{contact}");
    }
}

#[tokio::test]
async fn contact_content_left_by_an_earlier_run_is_deleted_without_contacts() {
    let storage = storage_with_contact_content().await;
    let others = Feature::ALL
        .into_iter()
        .filter(|it| *it != Feature::Contacts);
    let config = test_config().enabled_features(others.collect());
    let next = harness_with(config, storage.clone());
    let _remote = remote_data(&next);
    assert!(!is_contact_content_kept(&storage));
}

#[tokio::test]
async fn an_opt_out_during_a_remote_switch_off_deletes_contact_content() {
    let next = harness_with(test_config(), storage_with_contact_content().await);
    let privacy = &next.context.privacy;
    privacy.set_remotely_disabled([Feature::Contacts].into());
    let _remote = remote_data(&next);
    assert!(is_contact_content_kept(&next.storage), "it is only paused");
    privacy.set_data_collection_enabled(false).unwrap();
    assert!(!is_contact_content_kept(&next.storage));
}

#[tokio::test]
async fn a_contact_listing_that_comes_after_the_opt_out_is_not_kept() {
    let harness = harness();
    let privacy = harness.context.privacy.clone();
    harness.transport.set_handler(move |request| {
        if request.url.contains(APP_PATH) {
            let config = json!({ "fetch_contact_remote_data": true });
            return listing(json!([payload("app_config", config)]));
        }
        privacy.disable([Feature::Contacts]).unwrap();
        listing(json!([payload("for_contact_1", json!({}))]))
    });
    let remote = remote_data(&harness);
    remote.refresh().await.unwrap();
    assert!(!harness.transport.requests_to(CONTACT_PATH).is_empty());
    assert_eq!(types(&remote), ["app_config"]);
    assert!(!is_contact_content_kept(&harness.storage));
}

#[tokio::test]
async fn nothing_is_fetched_until_data_collection_is_allowed() {
    let harness = harness_with(
        test_config().data_collection_opt_in(true),
        Default::default(),
    );
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    assert_eq!(remote.refresh().await, Err(Error::DataCollectionDisabled));
    assert!(harness.transport.requests().is_empty());

    let privacy = &harness.context.privacy;
    privacy.set_data_collection_enabled(true).unwrap();
    settle().await;
    assert_eq!(types(&remote), ["feature_flags"]);

    privacy.set_data_collection_enabled(false).unwrap();
    assert_eq!(remote.latest().await, Err(Error::DataCollectionDisabled));
}

#[tokio::test]
async fn airship_can_switch_features_off_and_on_again() {
    let first = harness();
    let off: Vec<&str> = Feature::ALL.iter().map(|f| f.as_str()).collect();
    serve(&first, "app_config", json!({ "disabled_features": off }));
    remote_data(&first).refresh().await.unwrap();
    assert!(first.context.privacy.enabled().is_empty());

    // The switches survive a restart, before anything is fetched.
    let second = harness_with(test_config(), first.storage);
    let remote = remote_data(&second);
    assert!(second.context.privacy.enabled().is_empty());

    let mut config = remote.app_config();
    second
        .transport
        .set_handler(|_| listing_modified("later", json!([])));
    remote.refresh().await.unwrap();
    assert_eq!(second.context.privacy.enabled().len(), Feature::ALL.len());
    assert!(config.has_changed().unwrap());
    assert!(config.borrow_and_update().disabled_features.is_empty());
}

#[tokio::test]
async fn the_stored_app_listing_counts_only_for_its_own_app_key() {
    let first = harness();
    serve(
        &first,
        "app_config",
        json!({ "disabled_features": ["push"] }),
    );
    remote_data(&first).refresh().await.unwrap();

    let other_app = Config::builder("other-app-key", Credential::Token("test-token".into()));
    for (config, shown, is_push_on) in [
        (test_config(), &["app_config"][..], false),
        (other_app, &[][..], true),
    ] {
        let next = harness_with(config, first.storage.clone());
        let privacy = &next.context.privacy;
        restore_remote_switches(&next.context);
        assert_eq!(privacy.is_enabled(Feature::Push), is_push_on);
        let remote = remote_data(&next);
        assert_eq!(types(&remote), shown);
        assert_eq!(remote.watch().borrow().is_loaded, !is_push_on);
        assert_eq!(privacy.is_enabled(Feature::Push), is_push_on);
    }
}

#[tokio::test]
async fn outdated_content_is_fetched_whole() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    remote.latest().await.unwrap();
    let info = remote.watch().borrow().payloads[0].info.clone();
    assert!(remote.is_current(&info).await);

    let is_republished = Arc::new(AtomicBool::new(false));
    let republished = is_republished.clone();
    harness.transport.set_handler(move |request| {
        if request.header("If-Modified-Since").is_some() {
            return not_modified();
        }
        republished.store(true, Ordering::Release);
        listing_modified("later", json!([payload("feature_flags", json!({}))]))
    });
    remote.mark_outdated(&info).await;
    assert!(is_republished.load(Ordering::Acquire));
    assert!(!remote.is_current(&info).await);

    // Someone who still holds the old content cannot start another fetch.
    harness.transport.clear();
    remote.mark_outdated(&info).await;
    assert!(harness.transport.requests().is_empty());
}

#[tokio::test]
async fn cached_content_stays_current_while_offline() {
    let first = harness();
    serve(&first, "feature_flags", json!({}));
    remote_data(&first).refresh().await.unwrap();

    let second = harness_with(test_config(), first.storage);
    second
        .transport
        .set_handler(|_| Err(Error::Network("offline".into())));
    let remote = remote_data(&second);
    let info = remote.watch().borrow().payloads[0].info.clone();
    assert!(remote.is_current(&info).await);
    second.clock.advance(Duration::from_secs(72 * 60 * 60));
    assert!(!remote.is_current(&info).await);
}

#[test]
fn readers_may_run_on_an_executor_other_than_tokio() {
    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let mut harness = {
        let _inside = tokio.enter();
        harness()
    };
    harness.context.clock = Arc::new(SystemClock);
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);

    let mut read = std::pin::pin!(remote.latest());
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let snapshot = loop {
        match read.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(snapshot) => break snapshot.unwrap(),
            Poll::Pending => std::thread::park(),
        }
    };
    assert_eq!(snapshot.payloads.len(), 1);
}

struct Unpark(std::thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

#[tokio::test]
async fn no_remote_data_is_stored_before_the_user_allows_a_request() {
    let harness = harness_with(
        test_config().data_collection_opt_in(true),
        MemoryStorage::default(),
    );
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    assert!(remote.latest().await.is_err());
    assert!(harness.storage.documents().into_keys().eq(["privacy"]));

    let privacy = &harness.context.privacy;
    privacy.set_data_collection_enabled(true).unwrap();
    remote.refresh().await.unwrap();
    let sent = query(&harness.transport.requests()[0])[1].1.to_owned();
    let stored = harness.storage.get("remote_data.random_value").unwrap();
    assert_eq!(stored.unwrap().to_string(), sent);
}
