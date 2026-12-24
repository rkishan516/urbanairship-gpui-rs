//! What is kept about the user once the features that need it are off.

mod common;

use airship_audience::{
    AdditionalAudienceCheckConfig, AdditionalAudienceChecker, Audience, AudienceEvaluator,
};
use airship_core::{
    Feature,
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
    let audience = Audience::from(json!({ "hash": {
        "audience_hash": {
            "hash_prefix": "a:", "num_hash_buckets": 16384,
            "hash_identifier": "contact", "hash_algorithm": "farm_hash"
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
    let harness = harness();
    let privacy = harness.context.privacy.clone();
    harness.transport.set_handler(move |_| {
        privacy.disable([Feature::InAppAutomation]).expect("off");
        json_response(200, json!({ "allowed": true, "cache_seconds": 60 }))
    });
    check(&checker(&harness)).await;
    assert!(!is_kept(&harness, CHECK));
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
