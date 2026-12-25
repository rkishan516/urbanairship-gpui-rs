//! The redirect, retry and conflict cases follow DeferredResolverTest in the Airship Android SDK
//! (Apache-2.0).

mod common;

use std::time::Duration;

use airship_audience::{DeferredOutcome, DeferredRequest, DeferredResolver};
use airship_core::{
    Error, HttpResponse, Result, Site,
    seams::AudienceOverrides,
    testing::{TestHarness, harness, harness_with, json_body, test_config},
};
use common::{FakeIdentity, contact, response};
use serde_json::{Value, json};

const URL: &str = "https://aswpapius.com/api/deferred/original";
const MOVED: &str = "https://aswpapius.com/api/deferred/moved";

fn resolver(harness: &TestHarness, identity: FakeIdentity) -> DeferredResolver {
    DeferredResolver::new(harness.context.clone(), identity.shared())
}

fn request(url: &str) -> DeferredRequest {
    DeferredRequest {
        url: url.into(),
        contact: None,
        trigger: None,
    }
}

fn urls(harness: &TestHarness) -> Vec<String> {
    let requests = harness.transport.requests();
    requests.into_iter().map(|request| request.url).collect()
}

/// Resolves [`URL`] once against a server that always gives `answer`.
async fn resolve_once(
    answer: impl Fn() -> Result<HttpResponse> + Send + Sync + 'static,
) -> (Result<DeferredOutcome>, Vec<String>) {
    let harness = harness();
    harness.transport.set_handler(move |_| answer());
    let resolver = resolver(&harness, FakeIdentity::default());
    let outcome = resolver.resolve(request(URL)).await;
    (outcome, urls(&harness))
}

#[tokio::test]
async fn a_flag_request() {
    let config = test_config().app_version("1.2.3");
    let harness = harness_with(config, Default::default());
    harness
        .transport
        .set_handler(|_| response(200, &[], json!({ "is_eligible": true })));
    let identity = FakeIdentity {
        push_opted_in: true,
        ..FakeIdentity::default()
    };
    let outcome = resolver(&harness, identity).resolve(request(URL)).await;
    let content = json!({ "is_eligible": true });
    assert_eq!(outcome, Ok(DeferredOutcome::Resolved(content)));

    let sent = &harness.transport.requests()[0];
    assert_eq!(
        json_body(sent),
        json!({
            "platform": "web",
            "channel_id": "some channel",
            "contact_id": "contactId",
            "tag_overrides": {},
            "attribute_overrides": [],
            "state_overrides": {
                "notification_opt_in": true,
                "app_version": "1.2.3",
                "sdk_version": "2.25.2",
            },
        })
    );
    assert_eq!(sent.timeout, Duration::from_secs(61));
    assert_eq!(sent.header("X-UA-Appkey"), Some("test-app-key"));
    assert!(sent.header("Authorization").is_some());
}

/// As measured on the Web SDK, compared as text because the order of the members counts here.
#[tokio::test]
async fn a_message_request_without_edits_reads_as_that_of_the_web_sdk() {
    let config = test_config().app_version("1.2.3");
    let harness = harness_with(config, Default::default());
    let request = DeferredRequest {
        trigger: Some(json!({
            "event": { "event_name": "points_redeemed", "properties": { "points": 40 } },
            "goal": 1,
            "type": "custom_event_count",
        })),
        ..request(URL)
    };
    let resolver = resolver(&harness, FakeIdentity::default());
    resolver.resolve(request).await.unwrap();
    let body = harness.transport.requests()[0].body.clone().unwrap();
    assert_eq!(
        String::from_utf8(body).unwrap(),
        concat!(
            r#"{"platform":"web","channel_id":"some channel","contact_id":"contactId","#,
            r#""tag_overrides":{},"attribute_overrides":[],"#,
            r#""state_overrides":{"notification_opt_in":false,"app_version":"1.2.3","#,
            r#""sdk_version":"2.25.2","locale_country":"US","locale_language":"en"},"#,
            r#""trigger":{"event":{"event_name":"points_redeemed","properties":{"points":40}},"#,
            r#""goal":1,"type":"custom_event_count"}}"#,
        )
    );
}

#[tokio::test]
async fn an_automation_request_adds_locale_trigger_and_overrides() {
    let harness = harness();
    let trigger = json!({ "type": "custom_event_count", "goal": 1, "event": { "name": "buy" } });
    let tags = json!({ "add": { "group": ["tag"] } });
    let attribute = json!({ "action": "remove", "key": "city" });
    let identity = FakeIdentity {
        overrides: AudienceOverrides {
            tags: tags.as_object().unwrap().clone(),
            attributes: vec![attribute.clone()],
        },
        ..FakeIdentity::default()
    };
    let request = DeferredRequest {
        contact: Some(contact("chosen contact")),
        trigger: Some(trigger.clone()),
        ..request(URL)
    };
    let resolver = resolver(&harness, identity);
    resolver.resolve(request).await.unwrap();
    assert_eq!(
        json_body(&harness.transport.requests()[0]),
        json!({
            "tag_overrides": tags,
            "attribute_overrides": [attribute],
            "platform": "web",
            "channel_id": "some channel",
            "contact_id": "chosen contact",
            "state_overrides": {
                "notification_opt_in": false,
                "sdk_version": "2.25.2",
                "locale_language": "en",
                "locale_country": "US",
            },
            "trigger": trigger,
        })
    );
}

#[tokio::test]
async fn statuses() {
    let seconds = |s| Some(Duration::from_secs(s));
    let after = |value: &'static str| vec![("Retry-After", value)];
    for (status, headers, expected) in [
        (404, vec![], DeferredOutcome::NotFound),
        (409, vec![], DeferredOutcome::OutOfDate),
        (429, vec![], DeferredOutcome::Retry(None)),
        (429, after("123"), DeferredOutcome::Retry(seconds(123))),
        (
            429,
            after("2026-01-01T00:01:00"),
            DeferredOutcome::Retry(seconds(60)),
        ),
        (429, after("soon"), DeferredOutcome::Retry(None)),
        (307, vec![], DeferredOutcome::Retry(None)),
        (500, vec![], DeferredOutcome::Retry(None)),
        (503, after("5"), DeferredOutcome::Retry(seconds(5))),
    ] {
        let (outcome, sent) = resolve_once({
            let headers = headers.clone();
            move || response(status, &headers, Value::Null)
        })
        .await;
        assert_eq!(outcome, Ok(expected), "{status} {headers:?}");
        assert_eq!(sent, [URL]);
    }
}

#[tokio::test]
async fn failures_without_a_status() {
    let (outcome, _) = resolve_once(|| Err(Error::Timeout)).await;
    assert_eq!(outcome, Ok(DeferredOutcome::TimedOut));
    let (outcome, _) = resolve_once(|| Err(Error::Network("offline".into()))).await;
    assert_eq!(outcome, Ok(DeferredOutcome::TimedOut));
    let (outcome, _) = resolve_once(|| {
        let mut broken = response(200, &[], Value::Null)?;
        broken.body = b"<html>".to_vec();
        Ok(broken)
    })
    .await;
    assert_eq!(outcome, Ok(DeferredOutcome::Retry(None)));
}

#[tokio::test]
async fn a_refused_request_is_permanent() {
    let (outcome, _) = resolve_once(|| response(400, &[], json!("bad"))).await;
    assert!(
        matches!(outcome, Err(Error::Http { status: 400, .. })),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn an_outdated_url_is_not_asked_again() {
    let harness = harness();
    harness
        .transport
        .set_handler(|_| response(409, &[], Value::Null));
    let resolver = resolver(&harness, FakeIdentity::default());
    for _ in 0..2 {
        let outcome = resolver.clone().resolve(request(URL)).await;
        assert_eq!(outcome, Ok(DeferredOutcome::OutOfDate));
    }
    assert_eq!(urls(&harness), [URL]);
}

#[tokio::test]
async fn a_redirect_is_followed_once_and_remembered() {
    let harness = harness();
    harness
        .transport
        .set_handler(|sent| match sent.url.as_str() {
            URL => response(307, &[("Location", MOVED)], Value::Null),
            _ => response(200, &[], json!({ "ok": true })),
        });
    let resolver = resolver(&harness, FakeIdentity::default());
    let resolved = Ok(DeferredOutcome::Resolved(json!({ "ok": true })));
    assert_eq!(resolver.resolve(request(URL)).await, resolved);
    assert_eq!(resolver.resolve(request(URL)).await, resolved);
    assert_eq!(urls(&harness), [URL, MOVED, MOVED]);
    let requests = harness.transport.requests();
    assert_eq!(requests[0].body, requests[1].body);
}

#[tokio::test]
async fn a_second_redirect_waits_for_the_next_attempt() {
    const ELSEWHERE: &str = "https://aswpapius.com/elsewhere/moved";
    const FINAL: &str = "https://aswpapius.com/elsewhere/final";
    let harness = harness();
    harness
        .transport
        .set_handler(|sent| match sent.url.as_str() {
            URL => response(
                307,
                &[("Location", ELSEWHERE), ("Retry-After", "0")],
                Value::Null,
            ),
            ELSEWHERE => response(307, &[("Location", "final")], Value::Null),
            _ => response(200, &[], json!({})),
        });
    let resolver = resolver(&harness, FakeIdentity::default());
    let first = resolver.resolve(request(URL)).await;
    assert_eq!(first, Ok(DeferredOutcome::Retry(None)));
    let second = resolver.resolve(request(URL)).await;
    assert_eq!(second, Ok(DeferredOutcome::Resolved(json!({}))));
    assert_eq!(urls(&harness), [URL, ELSEWHERE, FINAL]);
}

#[tokio::test]
async fn a_delayed_move_is_used_by_the_retry() {
    for status in [307, 429] {
        let harness = harness();
        harness
            .transport
            .set_handler(move |sent| match sent.url.as_str() {
                URL => response(
                    status,
                    &[("Location", MOVED), ("Retry-After", "123")],
                    Value::Null,
                ),
                _ => response(200, &[], json!({})),
            });
        let resolver = resolver(&harness, FakeIdentity::default());
        let delay = Some(Duration::from_secs(123));
        let first = resolver.resolve(request(URL)).await;
        assert_eq!(first, Ok(DeferredOutcome::Retry(delay)));
        let second = resolver.resolve(request(URL)).await;
        assert_eq!(second, Ok(DeferredOutcome::Resolved(json!({}))));
        assert_eq!(urls(&harness), [URL, MOVED]);
    }
}

#[tokio::test]
async fn a_redirect_cannot_carry_the_request_to_another_origin() {
    for location in [
        "https://attacker.example/collect",
        "http://aswpapius.com/api/deferred/moved",
        "https://aswpapius.com.attacker.example/",
        "//attacker.example/collect",
    ] {
        for status in [307, 429] {
            let harness = harness();
            harness
                .transport
                .set_handler(move |_| response(status, &[("Location", location)], Value::Null));
            let resolver = resolver(&harness, FakeIdentity::default());
            for _ in 0..2 {
                let outcome = resolver.resolve(request(URL)).await;
                assert!(
                    matches!(outcome, Err(Error::InvalidResponse(_))),
                    "{outcome:?}"
                );
            }
            assert_eq!(urls(&harness), [URL, URL], "{location} was not remembered");
        }
    }
}

#[tokio::test]
async fn a_payload_is_asked_at_the_host_it_names() {
    let domain = "https://go.example.test/airship";
    let site = Site::Custom(domain.parse().unwrap());
    let harness = harness_with(test_config().site(site), Default::default());
    let resolver = resolver(&harness, FakeIdentity::default());
    let own = "https://go.example.test/deferred/original";
    for url in [URL, own, "/deferred/original"] {
        resolver.resolve(request(url)).await.unwrap();
    }
    let below = format!("{domain}/deferred/original");
    assert_eq!(urls(&harness), [URL, own, &below]);
}

#[tokio::test]
async fn a_payload_cannot_name_another_origin() {
    let harness = harness();
    let resolver = resolver(&harness, FakeIdentity::default());
    let outcome = resolver.resolve(request("https://attacker.example/")).await;
    assert!(
        matches!(outcome, Err(Error::InvalidValue(_))),
        "{outcome:?}"
    );
    assert!(harness.transport.requests().is_empty());
}

#[tokio::test]
async fn nothing_is_sent_without_a_channel() {
    let harness = harness();
    let unregistered = FakeIdentity {
        channel_id: None,
        ..FakeIdentity::default()
    };
    let outcome = resolver(&harness, unregistered).resolve(request(URL)).await;
    assert_eq!(outcome, Err(Error::MissingChannel));
    assert!(harness.transport.requests().is_empty());
}
