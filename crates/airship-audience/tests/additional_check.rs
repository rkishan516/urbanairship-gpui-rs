mod common;

use std::{sync::Arc, time::Duration};

use airship_audience::{
    AdditionalAudienceCheckConfig, AdditionalAudienceCheckOverrides, AdditionalAudienceChecker,
};
use airship_core::{
    CoreContext, Error, HttpRequest, HttpResponse, Result, Runtime, Transport,
    testing::{TestHarness, harness, harness_with, json_body, test_config},
};
use async_trait::async_trait;
use common::{FakeIdentity, contact, response};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::Notify;

const URL: &str = "https://aswpapius.com/api/check";

fn checker(harness: &TestHarness) -> AdditionalAudienceChecker {
    AdditionalAudienceChecker::new(harness.context.clone(), FakeIdentity::default().shared())
}

fn config() -> AdditionalAudienceCheckConfig {
    serde_json::from_value(json!({ "enabled": true, "url": URL, "context": { "tier": 1 } }))
        .expect("config parses")
}

fn answer(harness: &TestHarness, allowed: bool) {
    let body = json!({ "allowed": allowed, "cache_seconds": 60 });
    harness
        .transport
        .set_handler(move |_| response(200, &[], body.clone()));
}

fn sent(harness: &TestHarness) -> usize {
    harness.transport.requests().len()
}

#[tokio::test]
async fn asks_the_configured_url() {
    let harness = harness();
    answer(&harness, true);
    assert_eq!(
        checker(&harness).check(Some(&config()), None, None).await,
        Ok(true)
    );
    let requests = harness.transport.requests();
    let request = &requests[0];
    assert_eq!(request.url, URL);
    assert_eq!(request.header("X-UA-Contact-ID"), Some("contactId"));
    assert_eq!(request.header("X-UA-Device-Family"), Some("web"));
    assert_eq!(request.header("X-UA-Appkey"), Some("test-app-key"));
    assert_eq!(
        json_body(request),
        json!({
            "channel_id": "some channel",
            "contact_id": "contactId",
            "url": URL,
            "context": { "tier": 1 },
        })
    );
}

#[tokio::test]
async fn an_automation_can_override_url_and_context() {
    const OTHER: &str = "https://aswpapius.com/api/other";
    let harness = harness();
    answer(&harness, false);
    let overrides: AdditionalAudienceCheckOverrides =
        serde_json::from_value(json!({ "url": OTHER, "context": "mine" })).unwrap();
    let given = contact("given");
    let allowed = checker(&harness)
        .check(Some(&config()), Some(&overrides), Some(&given))
        .await;
    assert_eq!(allowed, Ok(false));
    let request = &harness.transport.requests()[0];
    assert_eq!(request.url, OTHER);
    assert_eq!(request.header("X-UA-Contact-ID"), Some("given"));
    assert_eq!(
        json_body(request),
        json!({
            "channel_id": "some channel",
            "contact_id": "given",
            "url": OTHER,
            "context": "mine",
        })
    );
}

#[tokio::test]
async fn passes_without_a_request_when_off_or_bypassed() {
    let harness = harness();
    let checker = checker(&harness);
    let disabled = AdditionalAudienceCheckConfig {
        enabled: false,
        ..config()
    };
    let bypassed = AdditionalAudienceCheckConfig {
        bypass: true,
        ..config()
    };
    let bypass = |value| AdditionalAudienceCheckOverrides {
        bypass: Some(value),
        ..Default::default()
    };
    assert_eq!(checker.check(None, None, None).await, Ok(true));
    assert_eq!(checker.check(Some(&disabled), None, None).await, Ok(true));
    assert_eq!(checker.check(Some(&bypassed), None, None).await, Ok(true));
    let overridden = checker
        .check(Some(&config()), Some(&bypass(true)), None)
        .await;
    assert_eq!(overridden, Ok(true));
    assert_eq!(sent(&harness), 0);

    answer(&harness, false);
    let overridden = checker
        .check(Some(&bypassed), Some(&bypass(false)), None)
        .await;
    assert_eq!(overridden, Ok(false));
}

#[tokio::test]
async fn an_answer_is_reused_until_it_expires() {
    let first = harness();
    answer(&first, true);
    assert_eq!(
        checker(&first).check(Some(&config()), None, None).await,
        Ok(true)
    );

    let restarted = harness_with(test_config(), first.storage.clone());
    answer(&restarted, false);
    let checker = checker(&restarted);
    restarted.clock.advance(Duration::from_secs(59));
    assert_eq!(checker.check(Some(&config()), None, None).await, Ok(true));
    assert_eq!(sent(&restarted), 0);

    restarted.clock.advance(Duration::from_secs(1));
    assert_eq!(checker.check(Some(&config()), None, None).await, Ok(false));
    assert_eq!(sent(&restarted), 1);
}

#[tokio::test]
async fn an_answer_is_only_for_the_same_question() {
    let harness = harness();
    answer(&harness, true);
    let checker = checker(&harness);
    checker.check(Some(&config()), None, None).await.unwrap();
    answer(&harness, false);
    let someone_else = contact("someone else");
    let allowed = checker
        .check(Some(&config()), None, Some(&someone_else))
        .await;
    assert_eq!(allowed, Ok(false));
}

#[tokio::test]
async fn simultaneous_checks_share_a_request() {
    let harness = harness();
    answer(&harness, true);
    let (one, two) = (checker(&harness), config());
    let results = tokio::join!(
        one.check(Some(&two), None, None),
        one.check(Some(&two), None, None),
    );
    assert_eq!(results, (Ok(true), Ok(true)));
    assert_eq!(sent(&harness), 1);
}

#[tokio::test]
async fn an_unreadable_answer_refuses_and_is_not_kept() {
    let harness = harness();
    harness
        .transport
        .set_handler(|_| response(200, &[], json!({ "allowed": "yes" })));
    let checker = checker(&harness);
    assert_eq!(checker.check(Some(&config()), None, None).await, Ok(false));
    answer(&harness, true);
    assert_eq!(checker.check(Some(&config()), None, None).await, Ok(true));
}

#[tokio::test]
async fn failures_are_errors_and_are_not_kept() {
    let harness = harness();
    let checker = checker(&harness);
    harness
        .transport
        .set_handler(|_| response(500, &[], Value::Null));
    let failed = checker.check(Some(&config()), None, None).await;
    assert!(
        matches!(failed, Err(Error::Http { status: 500, .. })),
        "{failed:?}"
    );
    harness.transport.set_handler(|_| Err(Error::Timeout));
    let failed = checker.check(Some(&config()), None, None).await;
    assert_eq!(failed, Err(Error::Timeout));
    answer(&harness, true);
    assert_eq!(checker.check(Some(&config()), None, None).await, Ok(true));
}

#[tokio::test]
async fn without_a_url_there_is_nothing_to_ask() {
    let harness = harness();
    let config = AdditionalAudienceCheckConfig {
        url: None,
        ..config()
    };
    let answer = checker(&harness).check(Some(&config), None, None).await;
    assert_eq!(answer, Ok(true));
    assert_eq!(sent(&harness), 0);
}

#[tokio::test]
async fn a_foreign_url_sends_nothing() {
    let harness = harness();
    let config = AdditionalAudienceCheckConfig {
        url: Some("https://attacker.example/".to_owned()),
        ..config()
    };
    let failed = checker(&harness).check(Some(&config), None, None).await;
    assert!(matches!(failed, Err(Error::InvalidValue(_))), "{failed:?}");
    assert_eq!(sent(&harness), 0);
}

/// Answers `/slow` only once told to.
struct Slow(Arc<Notify>, Mutex<Vec<String>>);

#[async_trait]
impl Transport for Slow {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.1.lock().push(request.url.to_string());
        if request.url.as_str().ends_with("/slow") {
            self.0.notified().await;
        }
        response(200, &[], json!({ "allowed": true, "cache_seconds": 60 }))
    }
}

#[tokio::test]
async fn a_slow_check_holds_only_the_same_question_up() {
    let go = Arc::new(Notify::new());
    let transport = Arc::new(Slow(go.clone(), Mutex::default()));
    let base = harness().context;
    let context = CoreContext::with_services(
        test_config().build().unwrap(),
        Runtime::current(),
        base.clock.clone(),
        base.storage.clone(),
        transport.clone(),
        "en-US".parse().unwrap(),
    )
    .unwrap();
    let checker = AdditionalAudienceChecker::new(context, FakeIdentity::default().shared());
    let with_url = |url: &str| AdditionalAudienceCheckConfig {
        url: Some(url.into()),
        ..config()
    };
    let (slow, quick) = (with_url("https://aswpapius.com/slow"), with_url(URL));

    let same = async {
        tokio::join!(
            checker.check(Some(&slow), None, None),
            checker.check(Some(&slow), None, None)
        )
    };
    let other = async {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        let answer = checker.check(Some(&quick), None, None);
        let answer = tokio::time::timeout(Duration::from_millis(200), answer).await;
        go.notify_one();
        answer
    };
    let (same, other) = tokio::join!(same, other);
    assert_eq!(other, Ok(Ok(true)));
    assert_eq!(same, (Ok(true), Ok(true)));
    assert_eq!(transport.1.lock().len(), 2);

    // Neither answer was lost to the other.
    for config in [&slow, &quick] {
        assert_eq!(checker.check(Some(config), None, None).await, Ok(true));
    }
    assert_eq!(transport.1.lock().len(), 2);
}
