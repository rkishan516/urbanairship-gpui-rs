//! What is kept about the user once the features that need it are off.

mod common;

use airship_audience::{
    AdditionalAudienceCheckConfig, AdditionalAudienceChecker, Audience, AudienceEvaluator,
};
use airship_core::{
    Feature, Storage,
    testing::{TestHarness, harness, harness_with, json_response, test_config},
};
use common::FakeIdentity;
use serde_json::json;

const CHECK: &str = "audience.additional_check";
const STICKY: &str = "audience.sticky";

fn is_kept(harness: &TestHarness, key: &str) -> bool {
    harness.storage.documents().contains_key(key)
}

fn checker(harness: &TestHarness) -> AdditionalAudienceChecker {
    AdditionalAudienceChecker::new(harness.context.clone(), FakeIdentity::default().shared())
}

fn evaluator(harness: &TestHarness) -> AudienceEvaluator {
    AudienceEvaluator::new(harness.context.clone(), FakeIdentity::default().shared())
}

async fn check(checker: &AdditionalAudienceChecker) {
    let config = AdditionalAudienceCheckConfig {
        enabled: true,
        url: Some("https://aswpapius.com/api/check".into()),
        ..Default::default()
    };
    assert_eq!(checker.check(Some(&config), None, None).await, Ok(true));
}

async fn evaluate(evaluator: &AudienceEvaluator) {
    evaluate_for(evaluator, "contact").await;
}

async fn evaluate_for(evaluator: &AudienceEvaluator, identifier: &str) {
    let audience = Audience::from(json!({ "hash": {
        "audience_hash": {
            "hash_prefix": "a:", "num_hash_buckets": 16384,
            "hash_identifier": identifier, "hash_algorithm": "farm_hash"
        },
        "audience_subset": { "min_hash_bucket": 0, "max_hash_bucket": 16383 },
        "sticky": { "id": "split", "last_access_ttl": 10_000 }
    }}));
    let verdict = evaluator.evaluate(Some(&audience), 0, None).await;
    assert!(verdict.expect("a verdict").is_match);
}

fn allow(harness: &TestHarness) {
    harness
        .transport
        .set_handler(|_| json_response(200, json!({ "allowed": true, "cache_seconds": 60 })));
}

#[tokio::test]
async fn an_opt_out_removes_the_answers_about_the_user() {
    let harness = harness();
    allow(&harness);
    let (checker, evaluator) = (checker(&harness), evaluator(&harness));
    check(&checker).await;
    evaluate(&evaluator).await;

    let privacy = &harness.context.privacy;
    privacy.set_remotely_disabled(Feature::ALL.into());
    assert!(is_kept(&harness, CHECK) && is_kept(&harness, STICKY));
    privacy.disable([Feature::InAppAutomation]).expect("off");
    assert!(!is_kept(&harness, CHECK));
    assert!(is_kept(&harness, STICKY), "feature flags still use it");
    privacy.disable([Feature::FeatureFlags]).expect("off");
    assert!(!is_kept(&harness, STICKY));

    evaluate(&evaluator).await;
    assert!(!is_kept(&harness, STICKY));
}

#[tokio::test]
async fn an_answer_that_comes_after_the_opt_out_is_not_kept() {
    for feature in [Feature::InAppAutomation, Feature::Contacts] {
        let harness = harness();
        let privacy = harness.context.privacy.clone();
        harness.transport.set_handler(move |_| {
            privacy.disable([feature]).expect("off");
            json_response(200, json!({ "allowed": true, "cache_seconds": 60 }))
        });
        check(&checker(&harness)).await;
        assert!(!is_kept(&harness, CHECK), "{feature:?}");
    }
}

fn sticky_keys(harness: &TestHarness) -> Vec<String> {
    let documents = harness.storage.documents();
    let verdicts = documents.get(STICKY).and_then(|it| it.as_object());
    verdicts.map_or(Vec::new(), |it| it.keys().cloned().collect())
}

#[tokio::test]
async fn sticky_verdicts_about_the_contact_go_with_contacts() {
    let harness = harness();
    let evaluator = evaluator(&harness);
    evaluate_for(&evaluator, "channel").await;
    evaluate(&evaluator).await;
    let kept = sticky_keys(&harness);
    let [channel, contact] = &kept[..] else {
        panic!("{kept:?}");
    };
    assert!(contact.starts_with("contact:"));
    let left = harness.storage.documents();

    harness
        .context
        .privacy
        .disable([Feature::Contacts])
        .expect("off");
    assert_eq!(sticky_keys(&harness), std::slice::from_ref(channel));
    evaluate(&evaluator).await;
    assert_eq!(sticky_keys(&harness), std::slice::from_ref(channel));

    let config = test_config().enabled_features([Feature::FeatureFlags].into());
    let next = harness_with(config, Default::default());
    next.storage.set(STICKY, left[STICKY].clone()).expect("set");
    let _evaluator = AudienceEvaluator::new(next.context.clone(), FakeIdentity::default().shared());
    assert_eq!(sticky_keys(&next), std::slice::from_ref(channel));
}

#[tokio::test]
async fn answers_are_removed_when_the_app_starts_without_the_contact() {
    let first = harness();
    allow(&first);
    check(&checker(&first)).await;
    let config = test_config().enabled_features([Feature::InAppAutomation].into());
    let next = harness_with(config, first.storage.clone());
    let _checker = checker(&next);
    assert!(!is_kept(&next, CHECK));
}

#[tokio::test]
async fn answers_are_removed_when_the_app_starts_with_the_features_off() {
    let first = harness();
    allow(&first);
    check(&checker(&first)).await;
    evaluate(&evaluator(&first)).await;

    let next = harness_with(test_config(), first.storage.clone());
    let privacy = &next.context.privacy;
    privacy.set_data_collection_enabled(false).expect("off");
    let _handles = (checker(&next), evaluator(&next));
    assert!(!is_kept(&next, CHECK) && !is_kept(&next, STICKY));
}
