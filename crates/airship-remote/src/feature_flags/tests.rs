mod dates;
mod no_channel;

use std::time::Duration;

use airship_core::{
    HttpResponse, StorageExt,
    testing::{
        TEST_EPOCH_MS, TestHarness, harness, harness_with, json_body, json_response, test_config,
    },
};
use parking_lot::Mutex;

use super::*;
use crate::testing::{
    APP_PATH, FakeIdentity, RecordingSink, listing, listing_modified, payload, remote_data,
};

const DEFERRED_PATH: &str = "/flags/cool";
const CREATED: &str = "2025-12-01T00:00:00Z";

fn row(flag: Value) -> Value {
    json!({
        "flag_id": "id-1",
        "created": CREATED,
        "last_updated": CREATED,
        "platforms": ["web"],
        "flag": flag,
    })
}

fn with_id(mut row: Value, id: &str) -> Value {
    row["flag_id"] = id.into();
    row
}

/// A static flag called `cool` with `extra` members on top.
fn cool(extra: Value) -> Value {
    let mut flag = json!({
        "name": "cool",
        "type": "static",
        "reporting_metadata": { "flag": "cool" },
    });
    merge(&mut flag, extra);
    row(flag)
}

fn cool_deferred(extra: Value) -> Value {
    let mut flag = json!({ "type": "deferred", "deferred": { "url": DEFERRED_PATH } });
    merge(&mut flag, extra);
    cool(flag)
}

fn merge(into: &mut Value, extra: Value) {
    let (Value::Object(into), Value::Object(extra)) = (into, extra) else {
        panic!("only objects merge");
    };
    into.extend(extra);
}

/// Nobody in these tests has a tag.
fn nobody() -> Value {
    json!({ "tags": { "tag": "vip" } })
}

fn everybody() -> Value {
    json!({ "notification_opt_in": false })
}

fn compound(audience: Value) -> Value {
    json!({ "selector": { "type": "atomic", "audience": audience } })
}

struct Fixture {
    harness: TestHarness,
    identity: Arc<FakeIdentity>,
    flags: FeatureFlags,
    sink: Arc<RecordingSink>,
    answers: Arc<Mutex<Vec<Result<HttpResponse>>>>,
}

impl Fixture {
    fn new(rows: &[Value]) -> Self {
        Self::on(harness(), rows)
    }

    /// Deferred requests take the next of `answers`, and the last one repeats.
    fn on(harness: TestHarness, rows: &[Value]) -> Self {
        let answers: Arc<Mutex<Vec<Result<HttpResponse>>>> = Arc::default();
        let rows = json!([payload("feature_flags", json!({ "feature_flags": rows }))]);
        let queue = answers.clone();
        harness.transport.set_handler(move |request| {
            if request.url.contains(APP_PATH) {
                return listing(rows.clone());
            }
            let mut queue = queue.lock();
            if queue.len() > 1 {
                queue.remove(0)
            } else {
                queue[0].clone()
            }
        });
        let sink = Arc::new(RecordingSink::default());
        let identity = FakeIdentity::new();
        let flags = FeatureFlags::new(
            harness.context.clone(),
            identity.clone(),
            remote_data(&harness),
            sink.clone(),
        );
        Self {
            harness,
            identity,
            flags,
            sink,
            answers,
        }
    }

    fn answer(&self, answers: impl IntoIterator<Item = Result<HttpResponse>>) {
        *self.answers.lock() = answers.into_iter().collect();
    }

    async fn cool(&self) -> FeatureFlag {
        self.flags.get("cool").await.unwrap()
    }

    fn asked(&self) -> usize {
        self.harness.transport.requests_to(DEFERRED_PATH).len()
    }

    async fn interaction(&self, flag: &FeatureFlag) -> Value {
        self.flags.track_interaction(flag).await.unwrap();
        let event = self.sink.events.lock().pop().unwrap();
        assert_eq!(event.event_type, "feature_flag_interaction");
        event.body.into()
    }
}

fn found(data: Value) -> Result<HttpResponse> {
    json_response(
        200,
        json!({
            "is_eligible": true,
            "variables": { "type": "fixed", "data": data },
            "reporting_metadata": { "flag": "deferred" },
        }),
    )
}

fn retry_after(status: u16, seconds: &str) -> Result<HttpResponse> {
    let mut response = json_response(status, Value::Null)?;
    response
        .headers
        .push(("Retry-After".into(), seconds.to_owned()));
    Ok(response)
}

#[tokio::test]
async fn a_static_flag_without_an_audience_is_on_for_everyone() {
    let fixture = Fixture::new(&[cool(json!({
        "variables": { "type": "fixed", "data": { "color": "red" } }
    }))]);
    let flag = fixture.cool().await;
    assert!(flag.exists && flag.eligible);
    assert_eq!(flag.data, Some(json!({ "color": "red" })));
}

#[tokio::test]
async fn an_unlisted_flag_does_not_exist_and_reports_nothing() {
    let fixture = Fixture::new(&[cool(json!({}))]);
    let flag = fixture.flags.get("other").await.unwrap();
    assert!(!flag.exists && !flag.eligible);
    assert_eq!(flag.data, None);
    fixture.flags.track_interaction(&flag).await.unwrap();
    assert!(fixture.sink.events.lock().is_empty());
}

#[tokio::test]
async fn both_audiences_must_match() {
    for (extra, eligible) in [
        (json!({ "audience_selector": everybody() }), true),
        (json!({ "audience_selector": nobody() }), false),
        (json!({ "compound_audience": compound(nobody()) }), false),
        (
            json!({ "audience_selector": everybody(), "compound_audience": compound(nobody()) }),
            false,
        ),
        (
            json!({ "audience_selector": everybody(), "compound_audience": compound(everybody()) }),
            true,
        ),
        (
            json!({ "compound_audience": { "selector": {
                "type": "not", "selector": { "type": "atomic", "audience": everybody() }
            } } }),
            false,
        ),
    ] {
        let mut on = json!({ "variables": { "type": "fixed", "data": { "a": 1 } } });
        merge(&mut on, extra.clone());
        let flag = Fixture::new(&[cool(on)]).cool().await;
        assert!(flag.exists);
        assert_eq!(flag.eligible, eligible, "{extra}");
        assert_eq!(flag.data.is_some(), eligible, "{extra}");
    }
}

#[tokio::test]
async fn the_first_eligible_row_wins_and_otherwise_the_last_one() {
    let miss = |label: &str| {
        cool(json!({ "audience_selector": nobody(), "reporting_metadata": { "row": label } }))
    };
    let hit = |label: &str| cool(json!({ "reporting_metadata": { "row": label } }));

    let fixture = Fixture::new(&[miss("a"), hit("b"), hit("c"), miss("d")]);
    let flag = fixture.cool().await;
    assert!(flag.eligible);
    let body = fixture.interaction(&flag).await;
    assert_eq!(body["reporting_metadata"], json!({ "row": "b" }));

    let fixture = Fixture::new(&[miss("a"), miss("b")]);
    let flag = fixture.cool().await;
    assert!(flag.exists && !flag.eligible);
    let body = fixture.interaction(&flag).await;
    assert_eq!(body["reporting_metadata"], json!({ "row": "b" }));
}

#[tokio::test]
async fn a_row_applies_from_its_start_until_just_before_its_end() {
    for (start, end, exists) in [(0, 1, true), (1, 2, false), (-1, 0, false), (-1, 1, true)] {
        let flag = Fixture::new(&[cool(json!({ "time_criteria": {
            "start_timestamp": TEST_EPOCH_MS + start,
            "end_timestamp": TEST_EPOCH_MS + end,
        } }))])
        .cool()
        .await;
        assert_eq!(flag.exists, exists, "{start}..{end}");
    }
}

#[tokio::test]
async fn the_first_matching_variant_supplies_data_and_metadata() {
    let variant = |label: &str, audience: Value| {
        json!({
            "id": label,
            "audience_selector": audience,
            "reporting_metadata": { "variant": label },
            "data": { "variant": label },
        })
    };
    let fixture = Fixture::new(&[cool(
        json!({ "variables": { "type": "variant", "variants": [
        variant("a", nobody()),
        { "reporting_metadata": {}, "audience_selector": { "tags": "malformed" } },
        variant("b", everybody()),
        variant("c", everybody()),
    ] } }),
    )]);
    let flag = fixture.cool().await;
    assert_eq!(flag.data, Some(json!({ "variant": "b" })));
    assert_eq!(
        fixture.interaction(&flag).await["reporting_metadata"],
        json!({ "variant": "b" })
    );

    let fixture = Fixture::new(&[cool(json!({ "variables": {
        "type": "variant", "variants": [variant("a", nobody())]
    } }))]);
    let flag = fixture.cool().await;
    assert!(flag.eligible);
    assert_eq!(flag.data, None);
    assert_eq!(
        fixture.interaction(&flag).await["reporting_metadata"],
        json!({ "flag": "cool" })
    );
}

#[tokio::test]
async fn a_flag_holdout_turns_the_flag_off_and_says_why() {
    let fixture = Fixture::new(&[cool(json!({
        "variables": { "type": "fixed", "data": { "a": 1 } },
        "control": {
            "type": "flag",
            "compound_audience": compound(everybody()),
            "reporting_metadata": { "group": "holdout" },
        },
    }))]);
    let flag = fixture.cool().await;
    assert!(flag.exists && !flag.eligible);
    assert_eq!(flag.data, None);
    assert_eq!(
        fixture.interaction(&flag).await,
        json!({
            "flag_name": "cool",
            "eligible": false,
            "reporting_metadata": { "group": "holdout" },
            "superseded_reporting_metadata": [{ "flag": "cool" }],
            "device": { "channel_id": "channel-1", "contact_id": "contact-1" },
        })
    );
}

#[tokio::test]
async fn a_variables_holdout_replaces_the_data_only() {
    let control = |audience: Value| {
        json!({
            "variables": { "type": "fixed", "data": { "a": 1 } },
            "control": {
                "type": "variables",
                "compound_audience": compound(audience),
                "reporting_metadata": { "group": "holdout" },
                "data": { "a": 0 },
            },
        })
    };
    let fixture = Fixture::new(&[cool(control(everybody()))]);
    let flag = fixture.cool().await;
    assert!(flag.eligible);
    assert_eq!(flag.data, Some(json!({ "a": 0 })));
    let body = fixture.interaction(&flag).await;
    assert_eq!(body["reporting_metadata"], json!({ "group": "holdout" }));
    assert_eq!(
        body["superseded_reporting_metadata"],
        json!([{ "flag": "cool" }])
    );

    let fixture = Fixture::new(&[cool(control(nobody()))]);
    let flag = fixture.cool().await;
    assert_eq!(flag.data, Some(json!({ "a": 1 })));
    assert_eq!(
        fixture.interaction(&flag).await,
        json!({
            "flag_name": "cool",
            "eligible": true,
            "reporting_metadata": { "flag": "cool" },
            "device": { "channel_id": "channel-1", "contact_id": "contact-1" },
        })
    );
}

#[tokio::test]
async fn a_holdout_without_an_audience_is_for_everyone() {
    let fixture = Fixture::new(&[cool(json!({
        "control": { "type": "flag", "reporting_metadata": { "group": "holdout" } },
    }))]);
    let flag = fixture.cool().await;
    assert!(flag.exists && !flag.eligible);
}

#[tokio::test]
async fn an_unreadable_row_does_not_cost_its_neighbours() {
    let flag = Fixture::new(&[
        json!({ "flag_id": "broken" }),
        cool(json!({ "type": "telepathic", "reporting_metadata": {} })),
        cool(json!({})),
    ])
    .cool()
    .await;
    assert!(flag.eligible);
}

#[tokio::test]
async fn a_deferred_flag_is_decided_by_the_server() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([found(json!({ "a": 1 }))]);
    let flag = fixture.cool().await;
    assert!(flag.eligible);
    assert_eq!(flag.data, Some(json!({ "a": 1 })));
    let body = json_body(&fixture.harness.transport.requests_to(DEFERRED_PATH)[0]);
    assert_eq!(body["channel_id"], "channel-1");
    assert_eq!(body["contact_id"], "contact-1");
}

#[tokio::test]
async fn an_interaction_with_a_deferred_flag_reports_the_metadata_of_the_listing() {
    for is_eligible in [true, false] {
        let fixture = Fixture::new(&[cool_deferred(json!({}))]);
        let answer = json!({
            "is_eligible": is_eligible,
            "reporting_metadata": { "flag": "deferred" },
        });
        fixture.answer([json_response(200, answer)]);
        let flag = fixture.cool().await;
        assert_eq!(flag.eligible, is_eligible);
        assert_eq!(
            fixture.interaction(&flag).await["reporting_metadata"],
            json!({ "flag": "cool" })
        );
    }
}

#[tokio::test]
async fn the_server_is_not_asked_when_the_audience_already_misses() {
    let fixture = Fixture::new(&[cool_deferred(json!({ "audience_selector": nobody() }))]);
    let flag = fixture.cool().await;
    assert!(flag.exists && !flag.eligible);
    assert_eq!(fixture.asked(), 0);
}

#[tokio::test]
async fn a_flag_the_server_does_not_know_does_not_exist() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([json_response(404, Value::Null)]);
    assert!(!fixture.cool().await.exists);
}

#[tokio::test]
async fn answers_are_kept_for_their_ttl_and_across_restarts() {
    let rows = [cool_deferred(
        json!({ "evaluation_options": { "ttl": 120_000 } }),
    )];
    let fixture = Fixture::new(&rows);
    fixture.answer([found(json!({ "n": 1 })), found(json!({ "n": 2 }))]);
    let (a, b) = tokio::join!(fixture.cool(), fixture.cool());
    assert_eq!(a, b);
    assert_eq!(fixture.asked(), 1);

    let storage = fixture.harness.storage.clone();
    let restarted = Fixture::on(
        harness_with(airship_core::testing::test_config(), storage),
        &rows,
    );
    restarted.answer([found(json!({ "n": 2 }))]);
    assert_eq!(restarted.cool().await.data, Some(json!({ "n": 1 })));
    restarted.harness.clock.advance(Duration::from_secs(120));
    assert_eq!(restarted.cool().await.data, Some(json!({ "n": 2 })));
    assert_eq!(restarted.asked(), 1);
}

#[tokio::test]
async fn a_ttl_is_at_least_a_minute_and_defaults_to_the_configured_one() {
    for (extra, ttl) in [
        (json!({ "evaluation_options": { "ttl": 1 } }), 60),
        (json!({}), 600),
    ] {
        let fixture = Fixture::new(&[cool_deferred(extra)]);
        fixture.answer([found(json!({}))]);
        fixture.cool().await;
        fixture.harness.clock.advance(Duration::from_secs(ttl - 1));
        fixture.cool().await;
        assert_eq!(fixture.asked(), 1);
        fixture.harness.clock.advance(Duration::from_secs(1));
        fixture.cool().await;
        assert_eq!(fixture.asked(), 2);
    }
}

#[tokio::test]
async fn an_expired_answer_covers_for_a_failure_unless_the_flag_forbids_it() {
    for (forbidden, expected) in [(false, true), (true, false)] {
        let fixture = Fixture::new(&[cool_deferred(json!({
            "evaluation_options": { "disallow_stale_value": forbidden }
        }))]);
        fixture.answer([found(json!({})), Err(Error::Network("offline".into()))]);
        fixture.cool().await;
        fixture.harness.clock.advance(Duration::from_secs(601));
        assert_eq!(fixture.flags.get("cool").await.is_ok(), expected);
    }
}

#[tokio::test]
async fn answers_for_another_contact_are_not_reused() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([found(json!({}))]);
    fixture.cool().await;
    fixture.answer([Err(Error::Network("offline".into()))]);

    let identity = FakeIdentity::new();
    *identity.contact_id.lock() = "contact-2".into();
    let flags = FeatureFlags::new(
        fixture.harness.context.clone(),
        identity,
        remote_data(&fixture.harness),
        fixture.sink.clone(),
    );
    assert_eq!(flags.get("cool").await, Err(Error::Timeout));
}

#[tokio::test]
async fn a_short_retry_delay_is_waited_out_once() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([retry_after(503, "5"), found(json!({ "n": 1 }))]);
    let flags = fixture.flags.clone();
    let get = tokio::spawn(async move { flags.get("cool").await });
    crate::testing::settle().await;
    assert!(!get.is_finished());
    fixture.harness.clock.advance(Duration::from_secs(5));
    assert_eq!(get.await.unwrap().unwrap().data, Some(json!({ "n": 1 })));
    assert_eq!(fixture.asked(), 2);
}

#[tokio::test]
async fn a_long_retry_delay_fails_at_once_and_is_respected() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([retry_after(503, "30"), found(json!({}))]);
    for _ in 0..2 {
        let result = fixture.flags.get("cool").await;
        assert!(matches!(result, Err(Error::Network(_))), "{result:?}");
    }
    assert_eq!(fixture.asked(), 1);
    fixture.harness.clock.advance(Duration::from_secs(30));
    assert!(fixture.cool().await.eligible);
}

#[tokio::test]
async fn an_outdated_listing_is_fetched_again_before_the_flag_is_decided() {
    let fixture = Fixture::new(&[]);
    let deferred_to = |url: &str| {
        let row = cool_deferred(json!({ "deferred": { "url": url } }));
        json!([payload("feature_flags", json!({ "feature_flags": [row] }))])
    };
    let (old, new) = (deferred_to("/flags/cool/v1"), deferred_to("/flags/cool/v2"));
    let versions = Mutex::new(vec![new, old]);
    fixture.harness.transport.set_handler(move |request| {
        if request.url.contains(APP_PATH) {
            assert_eq!(request.header("If-Modified-Since"), None);
            let mut versions = versions.lock();
            let left = versions.len();
            return listing_modified(&format!("version {left}"), versions.pop().unwrap());
        }
        if request.url.contains("v1") {
            return json_response(409, Value::Null);
        }
        found(json!({ "version": 2 }))
    });
    assert_eq!(fixture.cool().await.data, Some(json!({ "version": 2 })));
    assert_eq!(fixture.asked(), 2);
}

#[tokio::test]
async fn a_listing_that_stays_outdated_is_an_error() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([json_response(409, Value::Null)]);
    let result = fixture.flags.get("cool").await;
    assert!(
        matches!(result, Err(Error::InvalidResponse(_))),
        "{result:?}"
    );
    assert_eq!(fixture.harness.transport.requests_to(APP_PATH).len(), 2);
}

#[tokio::test]
async fn a_cached_listing_covers_for_a_failed_refresh_unless_a_row_forbids_it() {
    let refresh_due = Duration::from_secs(5 * 60);
    for (pause, forbidden, expected) in [
        (Duration::ZERO, true, true),
        (refresh_due, false, true),
        (refresh_due, true, false),
    ] {
        let rows = [with_id(
            cool(json!({ "evaluation_options": { "disallow_stale_value": forbidden } })),
            "id-2",
        )];
        let first = Fixture::new(&rows);
        assert!(first.cool().await.eligible);

        let second = Fixture::on(
            harness_with(airship_core::testing::test_config(), first.harness.storage),
            &rows,
        );
        second
            .harness
            .transport
            .set_handler(|_| Err(Error::Network("offline".into())));
        second.harness.clock.advance(pause);
        assert_eq!(second.flags.get("cool").await.is_ok(), expected);
    }
}

#[tokio::test]
async fn without_any_listing_the_flag_is_unavailable() {
    let fixture = Fixture::new(&[]);
    fixture
        .harness
        .transport
        .set_handler(|_| json_response(500, Value::Null));
    let error = fixture.flags.get("cool").await.unwrap_err();
    assert_eq!(error.status(), Some(500));
}

#[tokio::test]
async fn disabled_features_stop_evaluation_and_reports() {
    let fixture = Fixture::new(&[cool(json!({}))]);
    let flag = fixture.cool().await;
    fixture.harness.transport.clear();
    let privacy = &fixture.harness.context.privacy;

    privacy.disable([Feature::Analytics]).unwrap();
    assert_eq!(
        fixture.flags.track_interaction(&flag).await,
        Err(Error::AnalyticsDisabled)
    );
    privacy.disable([Feature::FeatureFlags]).unwrap();
    let disabled = Error::FeatureDisabled(Feature::FeatureFlags);
    assert_eq!(fixture.flags.get("cool").await, Err(disabled.clone()));
    assert_eq!(fixture.flags.track_interaction(&flag).await, Err(disabled));
    privacy.set_data_collection_enabled(false).unwrap();
    assert_eq!(
        fixture.flags.get("cool").await,
        Err(Error::DataCollectionDisabled)
    );
    assert!(fixture.sink.events.lock().is_empty());
    assert!(fixture.harness.transport.requests().is_empty());
}

#[tokio::test]
async fn an_opt_out_removes_the_answers_of_the_server() {
    let is_kept = |fixture: &Fixture| {
        let documents = fixture.harness.storage.documents();
        documents.contains_key("feature_flags.deferred")
    };
    for feature in [Feature::FeatureFlags, Feature::Contacts] {
        let fixture = Fixture::new(&[cool_deferred(json!({}))]);
        fixture.answer([found(json!({}))]);
        fixture.cool().await;
        let privacy = &fixture.harness.context.privacy;
        privacy.set_remotely_disabled([feature].into());
        assert!(is_kept(&fixture), "{feature:?} is only paused");
        privacy.set_remotely_disabled([].into());
        privacy.disable([feature]).unwrap();
        assert!(!is_kept(&fixture), "{feature:?}");

        privacy.enable([feature]).unwrap();
        fixture.cool().await;
        assert_eq!(fixture.asked(), 2, "{feature:?}");
    }
}

#[tokio::test]
async fn an_answer_that_comes_after_the_opt_out_is_not_kept() {
    for feature in [Feature::FeatureFlags, Feature::Contacts] {
        let fixture = Fixture::new(&[cool_deferred(json!({}))]);
        let privacy = fixture.harness.context.privacy.clone();
        let rows = json!([payload(
            "feature_flags",
            json!({ "feature_flags": [cool_deferred(json!({}))] })
        )]);
        fixture.harness.transport.set_handler(move |request| {
            if request.url.contains(APP_PATH) {
                return listing(rows.clone());
            }
            privacy.disable([feature]).unwrap();
            found(json!({}))
        });
        let _ = fixture.flags.get("cool").await;
        assert_eq!(fixture.asked(), 1);
        let documents = fixture.harness.storage.documents();
        let is_kept = documents.contains_key("feature_flags.deferred");
        assert!(!is_kept, "{feature:?}");
    }
}

#[tokio::test]
async fn answers_are_removed_when_the_app_starts_without_the_contact() {
    let first = Fixture::new(&[cool_deferred(json!({}))]);
    first.answer([found(json!({}))]);
    first.cool().await;
    let storage = first.harness.storage.clone();
    assert!(storage.documents().contains_key("feature_flags.deferred"));

    let config = test_config().enabled_features([Feature::FeatureFlags].into());
    let _next = Fixture::on(harness_with(config, storage.clone()), &[]);
    assert!(!storage.documents().contains_key("feature_flags.deferred"));
}

#[tokio::test]
async fn flag_interactions_are_not_metered() {
    let fixture = Fixture::new(&[cool(json!({}))]);
    let flag = fixture.cool().await;
    fixture.interaction(&flag).await;
    assert!(fixture.sink.usage.lock().is_empty());
}

#[tokio::test]
async fn an_unreadable_cache_is_ignored() {
    let harness = harness();
    harness
        .storage
        .write("feature_flags.deferred", &json!([1]))
        .unwrap();
    let fixture = Fixture::on(harness, &[cool_deferred(json!({}))]);
    fixture.answer([found(json!({}))]);
    assert!(fixture.cool().await.eligible);
}
