mod common;

use std::{sync::Arc, time::Duration};

use airship_audience::{Audience, AudienceEvaluator, AudienceMatch};
use airship_core::{
    Error, Feature, FeatureSet, Permission, PermissionDelegate, PermissionStatus,
    testing::{TEST_EPOCH_MS, TestHarness, harness, harness_with, test_config},
};
use async_trait::async_trait;
use common::{FakeIdentity, contact};
use serde_json::{Value, json};

struct Fixed(PermissionStatus);

#[async_trait]
impl PermissionDelegate for Fixed {
    async fn check(&self) -> PermissionStatus {
        self.0
    }

    async fn request(&self) -> PermissionStatus {
        self.0
    }
}

async fn evaluate(
    harness: &TestHarness,
    identity: &FakeIdentity,
    audience: Value,
) -> AudienceMatch {
    AudienceEvaluator::new(harness.context.clone(), identity.clone().shared())
        .evaluate(Some(&Audience::from(audience)), TEST_EPOCH_MS, None)
        .await
        .expect("identity is available")
}

async fn matches(harness: &TestHarness, identity: &FakeIdentity, audience: Value) -> bool {
    evaluate(harness, identity, audience).await.is_match
}

async fn assert_cases(harness: &TestHarness, identity: &FakeIdentity, cases: Vec<(Value, bool)>) {
    for (audience, expected) in cases {
        let actual = matches(harness, identity, audience.clone()).await;
        assert_eq!(actual, expected, "{audience}");
    }
}

/// "contactId" lands in bucket 9908 with this prefix. From AudienceHashSelectorTest in the
/// Airship Android SDK (Apache-2.0), as are the subset override cases below.
fn hash(subset: Value, members: Value) -> Value {
    let mut hash = json!({
        "audience_hash": {
            "hash_prefix": "686f2c15-cf8c-47a6-ae9f-e749fc792a9d:",
            "num_hash_buckets": 16384,
            "hash_identifier": "contact",
            "hash_algorithm": "farm_hash",
        },
        "audience_subset": subset,
    });
    let members = members.as_object().expect("an object").clone();
    hash.as_object_mut().expect("an object").extend(members);
    json!({ "hash": hash })
}

fn buckets(min: u64, max: u64) -> Value {
    json!({ "min_hash_bucket": min, "max_hash_bucket": max })
}

#[tokio::test]
async fn nothing_to_check_matches_everyone() {
    let harness = harness();
    let evaluator =
        AudienceEvaluator::new(harness.context.clone(), FakeIdentity::default().shared());
    let absent = evaluator.evaluate(None, 0, None).await.unwrap();
    assert!(absent.is_match);
    let cases = vec![
        (Value::Null, true),
        (json!({}), true),
        (json!({ "miss_behavior": "skip" }), true),
        (json!({ "locale": null, "some_future_member": 1 }), true),
    ];
    assert_cases(&harness, &FakeIdentity::default(), cases).await;
}

#[tokio::test]
async fn installation_and_opt_in_state() {
    let harness = harness();
    let identity = FakeIdentity {
        push_opted_in: true,
        installed_at_ms: TEST_EPOCH_MS,
        ..FakeIdentity::default()
    };
    let cases = vec![
        (json!({ "new_user": true }), true),
        (json!({ "new_user": false }), false),
        (json!({ "notification_opt_in": true }), true),
        (json!({ "notification_opt_in": false }), false),
        (
            json!({ "new_user": true, "notification_opt_in": false }),
            false,
        ),
        (json!({ "device_types": ["ios", "web"] }), true),
        (json!({ "device_types": ["ios", "android"] }), false),
        (json!({ "device_types": [] }), false),
    ];
    assert_cases(&harness, &identity, cases).await;

    let before_the_item = FakeIdentity {
        installed_at_ms: TEST_EPOCH_MS - 1,
        ..identity
    };
    let cases = vec![
        (json!({ "new_user": true }), false),
        (json!({ "new_user": false }), true),
    ];
    assert_cases(&harness, &before_the_item, cases).await;
}

#[tokio::test]
async fn locales_match_by_language_and_optional_country() {
    let harness = harness();
    let cases = vec![
        (json!({ "locale": [] }), true),
        (json!({ "locale": ["en"] }), true),
        (json!({ "locale": ["fr", "en-US"] }), true),
        (json!({ "locale": ["en_us"] }), true),
        (json!({ "locale": ["en-"] }), true),
        (json!({ "locale": ["en-GB"] }), false),
        (json!({ "locale": ["fr"] }), false),
        (json!({ "locale": ["", "?"] }), false),
    ];
    assert_cases(&harness, &FakeIdentity::default(), cases).await;
}

#[tokio::test]
async fn app_version_predicates() {
    let config = test_config().app_version("2.4.0-beta");
    let harness = harness_with(config, Default::default());
    let version = |constraint: &str| {
        json!({ "app_version": {
            "scope": ["web"], "key": "version", "value": { "version_matches": constraint },
        }})
    };
    let cases = vec![
        (version("[2.0,3.0["), true),
        (version("2.4.0"), true),
        (version("]2.4,)"), false),
    ];
    assert_cases(&harness, &FakeIdentity::default(), cases).await;
}

#[tokio::test]
async fn tag_selectors() {
    let identity = FakeIdentity {
        tags: &["gold", "beta"],
        ..FakeIdentity::default()
    };
    let cases = vec![
        (json!({ "tag": "gold" }), true),
        (json!({ "tag": "silver" }), false),
        (json!({ "not": { "tag": "silver" } }), true),
        (
            json!({ "and": [{ "tag": "gold" }, { "tag": "beta" }] }),
            true,
        ),
        (
            json!({ "and": [{ "tag": "gold" }, { "tag": "silver" }] }),
            false,
        ),
        (
            json!({ "or": [{ "tag": "silver" }, { "not": { "tag": "beta" } }] }),
            false,
        ),
        (json!({ "or": [] }), false),
        (json!({ "not": { "and": [] } }), false),
    ];
    let cases = cases
        .into_iter()
        .map(|(tags, expected)| (json!({ "tags": tags }), expected))
        .collect();
    assert_cases(&harness(), &identity, cases).await;
}

#[tokio::test]
async fn test_devices_are_named_by_half_a_digest() {
    let harness = harness();
    // The first 16 bytes of sha256("some channel").
    let half = "De9pExfaJjzx8/t/O2zgyA==";
    let unpadded = half.trim_end_matches('=');
    let cases = vec![
        (json!({ "test_devices": [] }), true),
        (json!({ "test_devices": ["not base64!", half] }), true),
        (json!({ "test_devices": [unpadded] }), true),
        (
            json!({ "test_devices": ["AAAAAAAAAAAAAAAAAAAAAA=="] }),
            false,
        ),
        (json!({ "test_devices": [""] }), false),
    ];
    assert_cases(&harness, &FakeIdentity::default(), cases).await;

    let unregistered = FakeIdentity {
        channel_id: None,
        ..FakeIdentity::default()
    };
    assert!(!matches(&harness, &unregistered, json!({ "test_devices": [half] })).await);
}

#[tokio::test]
async fn permissions_and_location() {
    let harness = harness();
    let identity = FakeIdentity::default();
    let granted = json!({ "permissions": {
        "key": "display_notifications", "value": { "equals": "granted" },
    }});
    assert_cases(
        &harness,
        &identity,
        vec![
            (json!({ "location_opt_in": false }), true),
            (json!({ "location_opt_in": true }), false),
            (granted.clone(), false),
        ],
    )
    .await;

    for permission in [Permission::Location, Permission::DisplayNotifications] {
        let delegate = Arc::new(Fixed(PermissionStatus::Granted));
        harness
            .context
            .permissions
            .set_delegate(permission, delegate);
    }
    assert_cases(
        &harness,
        &identity,
        vec![
            (json!({ "location_opt_in": true }), true),
            (json!({ "location_opt_in": false }), false),
            (granted, true),
        ],
    )
    .await;
}

#[tokio::test]
async fn requires_analytics_follows_the_privacy_setting() {
    let identity = FakeIdentity::default();
    let required = json!({ "requires_analytics": true });
    assert!(matches(&harness(), &identity, required.clone()).await);

    let without = FeatureSet::from([Feature::Push, Feature::Contacts]);
    let private = harness_with(test_config().enabled_features(without), Default::default());
    assert!(!matches(&private, &identity, required).await);
    assert!(matches(&private, &identity, json!({ "requires_analytics": false })).await);
}

#[tokio::test]
async fn hash_buckets_are_inclusive() {
    let mut cases = vec![
        (hash(buckets(9908, 9908), json!({})), true),
        (hash(buckets(9907, 9908), json!({})), true),
        (hash(buckets(9908, 9909), json!({})), true),
        (hash(buckets(9907, 9907), json!({})), false),
        (hash(buckets(9909, 9909), json!({})), false),
        (hash(json!({ "min_hash_bucket": 9908 }), json!({})), true),
        (hash(json!({ "max_hash_bucket": 9907 }), json!({})), false),
    ];
    let mut replaced = hash(buckets(9908, 9908), json!({}));
    replaced["hash"]["audience_hash"]["hash_identifier_overrides"] = json!({ "contactId": "x" });
    cases.push((replaced, false));
    assert_cases(&harness(), &FakeIdentity::default(), cases).await;
}

/// From HashCheckerTest in the Airship Android SDK (Apache-2.0).
#[tokio::test]
async fn hash_of_another_prefix() {
    let mut selector = hash(buckets(11600, 13000), json!({}));
    selector["hash"]["audience_hash"]["hash_prefix"] =
        json!("e66a2371-fecf-41de-9238-cb6c28a86cec:");
    let harness = harness();
    for (contact_id, expected) in [("match", true), ("not a match", false)] {
        let identity = FakeIdentity {
            contact_id,
            ..FakeIdentity::default()
        };
        let actual = matches(&harness, &identity, selector.clone()).await;
        assert_eq!(actual, expected, "{contact_id}");
    }
}

#[tokio::test]
async fn hashes_the_given_contact_or_the_channel() {
    let harness = harness();
    let someone_else = FakeIdentity {
        channel_id: Some("contactId"),
        contact_id: "someone else",
        ..FakeIdentity::default()
    };
    let evaluator = AudienceEvaluator::new(harness.context.clone(), someone_else.shared());
    let mut selector = hash(buckets(9908, 9908), json!({}));
    let by_contact = Audience::from(selector.clone());
    let given = contact("contactId");
    let evaluate = |audience: Audience, contact| {
        let evaluator = &evaluator;
        async move {
            evaluator
                .evaluate(Some(&audience), 0, contact)
                .await
                .unwrap()
                .is_match
        }
    };
    assert!(!evaluate(by_contact.clone(), None).await);
    assert!(evaluate(by_contact, Some(&given)).await);

    selector["hash"]["audience_hash"]["hash_identifier"] = json!("channel");
    assert!(evaluate(Audience::from(selector), None).await);
}

#[tokio::test]
async fn a_channel_hash_without_a_channel_is_an_error_not_a_miss() {
    let harness = harness();
    let unregistered = FakeIdentity {
        channel_id: None,
        ..FakeIdentity::default()
    };
    let mut selector = hash(buckets(0, 16383), json!({}));
    selector["hash"]["audience_hash"]["hash_identifier"] = json!("channel");
    let result = AudienceEvaluator::new(harness.context.clone(), unregistered.shared())
        .evaluate(Some(&selector.into()), 0, None)
        .await;
    assert_eq!(result, Err(Error::MissingChannel));
}

#[tokio::test]
async fn subset_overrides_follow_their_schedule() {
    let at = |seconds: i64| TEST_EPOCH_MS + seconds * 1000;
    let during = |start: i64, end: i64, min: u64, max: u64| {
        json!({
            "type": "static", "start_timestamp": at(start), "end_timestamp": at(end),
            "audience_subset": buckets(min, max),
        })
    };
    let ramp = json!({
        "type": "linear_ramp", "start_timestamp": at(0), "end_timestamp": at(10),
        "audience_subset_start": buckets(0, 9900),
        "audience_subset_end": buckets(0, 9910),
    });
    let endless_ramp = json!({
        "type": "linear_ramp", "start_timestamp": at(0),
        "audience_subset_start": buckets(9908, 9908),
        "audience_subset_end": buckets(9908, 9908),
    });
    let (hit, miss) = (|a, b| during(a, b, 9908, 9908), |a, b| during(a, b, 0, 0));
    for (overrides, seconds, expected) in [
        (json!([hit(0, 10)]), 0, true),
        (json!([hit(0, 10)]), 10, false),
        (json!([hit(5, 10)]), 0, false),
        (json!([miss(0, 10), hit(0, 10)]), 0, false),
        (json!([miss(5, 10), hit(0, 10)]), 0, true),
        (json!([ramp]), 0, false),
        (json!([ramp]), 5, false),
        (json!([ramp]), 9, true),
        (json!([ramp]), 10, false),
        (json!([endless_ramp]), 5, false),
        (
            json!([endless_ramp, { "type": "later" }, hit(0, 10)]),
            5,
            true,
        ),
    ] {
        let harness = harness();
        harness.clock.advance(Duration::from_secs(seconds));
        let audience = hash(
            buckets(0, 0),
            json!({ "audience_subset_overrides": overrides }),
        );
        let actual = matches(&harness, &FakeIdentity::default(), audience).await;
        assert_eq!(actual, expected, "{overrides} at {seconds}");
    }
}

#[tokio::test]
async fn sticky_verdicts_outlive_bucket_changes_and_restarts() {
    let sticky = |min, max, metadata: &str| {
        let sticky =
            json!({ "id": "split", "reporting_metadata": metadata, "last_access_ttl": 10_000 });
        hash(buckets(min, max), json!({ "sticky": sticky }))
    };
    let identity = FakeIdentity::default();
    let first = harness();
    let verdict = evaluate(&first, &identity, sticky(9908, 9908, "first")).await;
    let expected = AudienceMatch {
        is_match: true,
        reporting_metadata: vec![json!("first")],
    };
    assert_eq!(verdict, expected);

    let restarted = harness_with(test_config(), first.storage.clone());
    // Each use starts the expiry over, so the verdict lives past ten seconds.
    for _ in 0..3 {
        restarted.clock.advance(Duration::from_secs(8));
        let verdict = evaluate(&restarted, &identity, sticky(0, 0, "changed")).await;
        assert_eq!(verdict, expected);
    }

    let someone_else = FakeIdentity {
        contact_id: "someone else",
        ..FakeIdentity::default()
    };
    let verdict = evaluate(&restarted, &someone_else, sticky(0, 0, "changed")).await;
    let miss = AudienceMatch {
        is_match: false,
        reporting_metadata: vec![json!("changed")],
    };
    assert_eq!(verdict, miss, "a miss is reported and remembered too");
    assert!(!matches(&restarted, &someone_else, sticky(0, 16383, "wide")).await);

    restarted.clock.advance(Duration::from_secs(11));
    assert_eq!(
        evaluate(&restarted, &identity, sticky(0, 0, "changed")).await,
        miss
    );
}

#[tokio::test]
async fn compound_selectors_collect_metadata_until_decided() {
    let device = |id: &str, min, max| {
        let sticky = json!({ "id": id, "reporting_metadata": id });
        json!({
            "type": "atomic",
            "audience": hash(buckets(min, max), json!({ "sticky": sticky })),
        })
    };
    let (yes, no) = (device("yes", 9908, 9908), device("no", 0, 0));
    for (audience, is_match, metadata) in [
        (yes.clone(), true, vec!["yes"]),
        (json!({ "selector": yes }), true, vec!["yes"]),
        (
            json!({ "type": "not", "selector": yes }),
            false,
            vec!["yes"],
        ),
        (
            json!({ "type": "and", "selectors": [yes, no, yes] }),
            false,
            vec!["yes", "no"],
        ),
        (
            json!({ "type": "or", "selectors": [no, yes, no] }),
            true,
            vec!["no", "yes"],
        ),
        (json!({ "type": "and", "selectors": [] }), true, vec![]),
        (json!({ "type": "or", "selectors": [] }), false, vec![]),
    ] {
        let result = evaluate(&harness(), &FakeIdentity::default(), audience.clone()).await;
        let expected = AudienceMatch {
            is_match,
            reporting_metadata: metadata.into_iter().map(Value::from).collect(),
        };
        assert_eq!(result, expected, "{audience}");
    }
}

/// A `not` or an `or` around something this SDK cannot read must not become a match.
#[tokio::test]
async fn unreadable_selectors_match_nobody() {
    let anyone = json!({ "type": "atomic", "audience": {} });
    let mut no_buckets = hash(buckets(0, 0), json!({}));
    no_buckets["hash"]["audience_hash"]["num_hash_buckets"] = json!(0);
    let mut other_algorithm = hash(buckets(0, 16383), json!({}));
    other_algorithm["hash"]["audience_hash"]["hash_algorithm"] = json!("md5");
    let cases = [
        json!("everyone"),
        json!({ "type": "moon_phase" }),
        json!({ "type": "not", "selector": { "type": "moon_phase" } }),
        json!({ "type": "or", "selectors": [anyone, { "type": "moon_phase" }] }),
        json!({ "type": "not", "selector": { "type": "atomic", "audience": { "new_user": "yes" } } }),
        json!({ "type": "not", "selector": { "type": "atomic", "audience": no_buckets } }),
        json!({ "type": "not", "selector": { "type": "atomic", "audience": other_algorithm } }),
        json!({ "app_version": { "value": { "version_matches": "(oops" } } }),
    ];
    let cases = cases
        .into_iter()
        .map(|audience| (audience, false))
        .collect();
    assert_cases(&harness(), &FakeIdentity::default(), cases).await;
}

#[test]
fn combining_requires_both_audiences() {
    let audience = |json: Value| Some(Audience::from(json));
    let compound = json!({ "type": "atomic", "audience": { "new_user": true } });
    let envelope = json!({ "selector": compound, "miss_behavior": "skip" });
    let device = json!({ "locale": ["en"] });
    let both = json!({
        "type": "and",
        "selectors": [{ "type": "atomic", "audience": device }, compound],
    });
    assert_eq!(Audience::combine(None, None), None);
    assert_eq!(
        Audience::combine(audience(device.clone()), None),
        audience(device.clone())
    );
    assert_eq!(
        Audience::combine(None, audience(envelope.clone())),
        audience(envelope.clone())
    );
    let null = audience(Value::Null);
    assert_eq!(
        Audience::combine(null, audience(envelope.clone())),
        audience(envelope.clone())
    );
    for compound in [envelope, compound] {
        let combined = Audience::combine(audience(device.clone()), audience(compound));
        assert_eq!(combined, audience(both.clone()));
    }
}

/// GPUI polls futures without a tokio context.
#[test]
fn evaluates_from_another_executor() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let harness = {
        let _tokio = runtime.enter();
        harness()
    };
    let evaluator =
        AudienceEvaluator::new(harness.context.clone(), FakeIdentity::default().shared());
    let audience = hash(buckets(9908, 9908), json!({})).into();
    let result = futures::executor::block_on(evaluator.evaluate(Some(&audience), 0, None));
    assert!(result.unwrap().is_match);
}
