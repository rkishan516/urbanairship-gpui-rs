//! Queueing, batching, retries, restarts and shutdown.

mod common;

use std::{collections::BTreeMap, time::Duration};

use airship_analytics::CustomEvent;
use airship_core::{
    Error, Result,
    seams::{EventSink, MeteredUsage},
    testing::{json_body, json_response},
};
use common::{Fixture, USAGE, WARP9, WEB_EVENTS, accept_all, answer, header, settle};
use serde_json::{Value, json};

impl Fixture {
    async fn track(&self, name: &str) {
        let tracked = self.analytics.track(CustomEvent::new(name)).await;
        tracked.expect("the event is recorded");
    }
}

fn usage(id: &str) -> MeteredUsage {
    MeteredUsage {
        event_id: id.into(),
        usage_type: "web_impression".into(),
        product: "product-1".into(),
        entity_id: "message-1".into(),
        reporting_context: None,
        contact_id: None,
        timestamp_ms: 0,
    }
}

#[tokio::test]
async fn events_close_together_share_a_request_and_are_sent_once() {
    let f = Fixture::new();
    f.track("one").await;
    f.advance(Duration::from_millis(100)).await;
    f.track("two").await;
    f.deliver().await;
    f.advance(Duration::from_secs(3600)).await;
    assert_eq!(f.sent_names(), ["one", "two"]);
    assert_eq!(f.requests(WARP9).len(), 1);

    let restarted = Fixture::restart(f.harness.storage.clone());
    restarted.advance(Duration::from_secs(3600)).await;
    assert!(restarted.requests("").is_empty());
}

#[tokio::test]
async fn a_long_queue_is_sent_in_batches_of_a_hundred() {
    let f = Fixture::new();
    for n in 0..150 {
        f.track(&n.to_string()).await;
    }
    f.deliver().await;
    assert_eq!(f.requests(WARP9).len(), 2);
    let expected: Vec<_> = (0..150).map(|n| n.to_string()).collect();
    assert_eq!(f.sent_names(), expected);
}

#[tokio::test]
async fn failures_are_retried_every_minute() {
    let f = Fixture::new();
    f.harness.transport.set_handler(answer(503));
    f.track("one").await;
    f.deliver().await;
    assert_eq!(f.requests(WARP9).len(), 1);

    // New events do not cut the wait short.
    f.track("two").await;
    f.advance(Duration::from_secs(60)).await;
    assert_eq!(f.requests(WARP9).len(), 1);

    f.advance(Duration::from_secs(1)).await;
    f.deliver().await;
    assert_eq!(f.requests(WARP9).len(), 2);

    f.harness
        .transport
        .set_handler(|_| Err(Error::Network("offline".into())));
    f.advance(Duration::from_secs(60)).await;
    f.deliver().await;
    assert_eq!(f.requests(WARP9).len(), 2);
    f.advance(Duration::from_secs(1)).await;
    f.deliver().await;
    assert_eq!(f.requests(WARP9).len(), 3);

    f.harness.transport.clear();
    f.harness.transport.set_handler(accept_all);
    f.advance(Duration::from_secs(61)).await;
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one", "two"]);
}

#[tokio::test]
async fn a_batch_the_server_had_no_time_for_is_kept() {
    for status in [408, 429] {
        let f = Fixture::new();
        f.harness.transport.set_handler(answer(status));
        f.track("one").await;
        f.deliver().await;
        f.harness.transport.clear();
        f.harness.transport.set_handler(accept_all);
        f.advance(Duration::from_secs(61)).await;
        f.deliver().await;
        assert_eq!(f.sent_names(), ["one"], "after {status}");
    }
}

#[tokio::test]
async fn the_server_can_ask_for_a_longer_pause() {
    // Shorter than the usual delay, longer, a date, and more than is reasonable.
    let day = 24 * 3600;
    let cases = [
        ("5", 61),
        ("600", 600),
        ("2026-01-01T00:10:00.500Z", 600),
        ("18446744073709551615", day),
    ];
    for (asked, pause) in cases {
        let f = Fixture::new();
        f.harness.transport.set_handler(move |_| {
            let mut response = json_response(503, json!({}))?;
            let header = ("retry-after".into(), asked.into());
            response.headers.push(header);
            Ok(response)
        });
        f.track("one").await;
        f.deliver().await;
        f.advance(Duration::from_secs(pause - 1)).await;
        f.deliver().await;
        assert_eq!(f.requests(WARP9).len(), 1, "{asked}: too early");
        f.advance(Duration::from_millis(500)).await;
        f.deliver().await;
        assert_eq!(f.requests(WARP9).len(), 2, "{asked}: too late");
    }
}

#[tokio::test]
async fn a_rejected_batch_is_dropped_and_the_rest_continues() {
    let f = Fixture::new();
    f.harness.transport.set_handler(answer(400));
    f.track("bad").await;
    f.deliver().await;
    assert_eq!(f.sent_names(), ["bad"]);

    f.harness.transport.clear();
    f.harness.transport.set_handler(accept_all);
    f.track("good").await;
    f.deliver().await;
    assert_eq!(f.sent_names(), ["good"]);
}

#[tokio::test]
async fn one_bad_event_does_not_take_the_others_with_it() {
    for status in [400, 422] {
        let f = Fixture::new();
        f.harness.transport.set_handler(move |request| {
            let body = json_body(request);
            let is_bad = |it: &Value| it["data"]["event_name"] == "70";
            let rejected = body.as_array().is_some_and(|it| it.iter().any(is_bad));
            json_response(if rejected { status } else { 200 }, json!({}))
        });
        for n in 0..100 {
            f.track(&n.to_string()).await;
        }
        f.deliver().await;
        let requests = f.requests(WARP9);
        assert!(requests.len() <= 25, "{status}: {}", requests.len());

        f.harness.transport.clear();
        f.harness.transport.set_handler(accept_all);
        f.track("last").await;
        f.deliver().await;
        assert_eq!(f.sent_names(), ["last"], "{status}: nothing else was left");
        let accepted = requests.iter().map(json_body).filter(|body| {
            let events = body.as_array().unwrap();
            events.iter().all(|it| it["data"]["event_name"] != "70")
        });
        let accepted: usize = accepted.map(|body| body.as_array().unwrap().len()).sum();
        assert_eq!(accepted, 99, "{status}");
    }
}

#[tokio::test]
async fn a_server_that_rejects_everything_gets_few_requests_and_most_reports_are_kept() {
    for status in [400, 413, 422] {
        let f = Fixture::new();
        f.harness.transport.set_handler(answer(status));
        for n in 0..100 {
            f.track(&n.to_string()).await;
        }
        f.deliver().await;
        let at_once = f.requests(WARP9).len();
        assert!(at_once <= 10, "{status}: {at_once}");
        // Each pause is twice as long as the one before.
        for pause in [61, 122, 244] {
            f.harness.transport.clear();
            f.advance(Duration::from_secs(pause - 1)).await;
            f.deliver().await;
            assert_eq!(f.requests(WARP9).len(), 0, "{status}: too early");
            f.advance(Duration::from_millis(500)).await;
            f.deliver().await;
            let again = f.requests(WARP9).len();
            assert!((1..=10).contains(&again), "{status}: {again}");
        }

        f.harness.transport.clear();
        f.harness.transport.set_handler(accept_all);
        f.advance(Duration::from_secs(3600)).await;
        f.deliver().await;
        assert!(f.sent_names().len() >= 80, "{status}");
    }
}

#[tokio::test]
async fn a_refusal_that_is_not_about_the_reports_keeps_them() {
    for status in [401, 403, 404, 407] {
        let f = Fixture::new();
        f.harness.transport.set_handler(answer(status));
        f.track("one").await;
        f.deliver().await;
        // Each pause is twice as long as the one before, up to an hour.
        for (pause, attempts) in [(61, 2), (122, 3), (244, 4)] {
            f.advance(Duration::from_secs(pause - 1)).await;
            f.deliver().await;
            assert_eq!(f.requests(WARP9).len(), attempts - 1, "{status}: too early");
            f.advance(Duration::from_millis(500)).await;
            f.deliver().await;
            assert_eq!(f.requests(WARP9).len(), attempts, "{status}: too late");
        }
        f.harness.transport.clear();
        f.harness.transport.set_handler(accept_all);
        f.advance(Duration::from_secs(3600)).await;
        f.deliver().await;
        assert_eq!(f.sent_names(), ["one"], "after {status}");
    }
}

#[tokio::test]
async fn a_batch_that_is_too_large_is_sent_in_parts() {
    let f = Fixture::new();
    f.harness.transport.set_handler(|request| {
        let body = json_body(request);
        let is_too_large = body.as_array().is_some_and(|events| {
            events.len() > 2 || events.iter().any(|it| it["data"]["event_name"] == "huge")
        });
        json_response(if is_too_large { 413 } else { 200 }, json!({}))
    });
    for name in ["1", "2", "huge", "3", "4", "5", "6"] {
        f.track(name).await;
    }
    f.deliver().await;
    let batches: Vec<Vec<Value>> = (f.requests(WARP9).iter())
        .map(|request| {
            let events = json_body(request);
            let events = events.as_array().unwrap();
            let names = events.iter().map(|it| it["data"]["event_name"].clone());
            names.collect()
        })
        .collect();
    let expected = json!([
        ["1", "2", "huge", "3", "4", "5", "6"],
        ["1", "2", "huge"],
        ["1"],
        ["2"],
        ["huge"],
        ["3"],
        ["4", "5"],
        ["6"]
    ]);
    assert_eq!(json!(batches), expected);
    f.advance(Duration::from_secs(3600)).await;
    assert_eq!(f.requests(WARP9).len(), 8);
}

#[tokio::test]
async fn a_failing_endpoint_does_not_hold_up_the_other() {
    let f = Fixture::new();
    f.analytics.app_init();
    f.harness.transport.set_handler(|request| {
        let status = if request.url.contains(WARP9) {
            503
        } else {
            200
        };
        json_response(status, json!({}))
    });
    f.track("one").await;
    f.deliver().await;
    f.advance(Duration::from_secs(61)).await;
    f.deliver().await;
    assert_eq!(f.requests(WARP9).len(), 2);
    assert_eq!(f.sent(WEB_EVENTS).len(), 1);
}

#[tokio::test]
async fn unsent_events_survive_a_restart() {
    let f = Fixture::new();
    f.harness.transport.set_handler(answer(500));
    f.track("one").await;
    f.deliver().await;
    let ids: Vec<_> = f
        .sent(WARP9)
        .iter()
        .map(|e| e["event_id"].clone())
        .collect();

    let restarted = Fixture::restart(f.harness.storage.clone());
    restarted.identity.set_contact("contact-2");
    restarted.deliver().await;
    let sent = restarted.sent(WARP9);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["event_id"], ids[0]);
    assert_eq!(sent[0]["data"]["device"]["contact_id"], "contact-1");
}

#[tokio::test]
async fn events_wait_for_a_channel_even_across_a_restart() {
    let f = Fixture::patient(Default::default());
    f.identity.channel.send_replace(None);
    f.track("one").await;
    f.advance(Duration::from_secs(3600)).await;
    assert!(f.requests("").is_empty());

    let restarted = Fixture::patient(f.harness.storage.clone());
    restarted.identity.channel.send_replace(None);
    settle().await;
    restarted
        .identity
        .channel
        .send_replace(Some("channel-9".into()));
    restarted.deliver().await;
    assert_eq!(restarted.sent_names(), ["one"]);
    let request = &restarted.requests(WARP9)[0];
    assert_eq!(header(request, "X-UA-Channel-ID"), Some("channel-9"));
}

#[tokio::test]
async fn each_event_keeps_the_contact_it_happened_under() {
    let f = Fixture::new();
    f.track("before").await;
    settle().await;
    f.identity.set_contact("contact-2");
    f.track("after").await;
    f.deliver().await;

    let requests = f.requests(WARP9);
    let contacts: Vec<_> = requests
        .iter()
        .map(|request| header(request, "X-UA-Contact-ID"))
        .collect();
    assert_eq!(contacts, [Some("contact-1"), Some("contact-2")]);
    assert_eq!(f.sent_names(), ["before", "after"]);
}

#[tokio::test]
async fn a_contact_the_server_has_yet_to_name_holds_up_only_its_own_reports() {
    let f = Fixture::new();
    let refused = Error::Http {
        status: 403,
        body: String::new(),
    };
    let unreadable = Error::InvalidResponse("a login page".into());
    f.identity.settled.send_replace(BTreeMap::from([
        ("ann".into(), Some(Err(unreadable))),
        ("bob".into(), Some(Ok(Some("contact-bob".into())))),
        ("cid".into(), Some(Ok(None))),
        ("dan".into(), Some(Err(refused))),
    ]));
    f.analytics.set_metered_usage_enabled(true);
    for name in ["ann", "bob", "cid", "dan"] {
        f.identity.set_contact(name);
        f.track(name).await;
        let used = usage(name);
        f.analytics.record_usage(used).await.unwrap();
    }
    f.identity.set_contact("eve");
    f.deliver().await;

    let contacts = |f: &Fixture| -> Vec<(String, Value)> {
        let events = f.sent(WARP9).into_iter().map(|event| {
            let name = event["data"]["event_name"].as_str().unwrap().to_owned();
            (name, event["data"]["device"]["contact_id"].clone())
        });
        let used = f.sent(USAGE).into_iter().map(|used| {
            let name = used["event_id"].as_str().unwrap().to_owned();
            (name, used["contact_id"].clone())
        });
        events.chain(used).collect()
    };
    let bob = ("bob".to_owned(), json!("contact-bob"));
    let cid = ("cid".to_owned(), Value::Null);
    let dan = ("dan".to_owned(), Value::Null);
    let known = [bob, cid, dan];
    assert_eq!(contacts(&f), [known.clone(), known].concat());

    let named = Ok(Some("contact-ann".into()));
    f.identity.settle("ann", Some(named));
    f.advance(Duration::from_secs(61)).await;
    f.deliver().await;
    let ann = ("ann".to_owned(), json!("contact-ann"));
    let all = contacts(&f);
    assert_eq!((&all[3], &all[7]), (&ann, &ann));
}

#[tokio::test]
async fn an_event_that_waits_for_its_contact_leaves_as_soon_as_the_contact_changes() {
    let f = Fixture::new();
    f.identity.settle("contact-1", Some(Err(Error::Timeout)));
    f.track("one").await;
    f.deliver().await;
    assert!(f.requests(WARP9).is_empty());

    let named = Ok(Some("contact-ann".into()));
    f.identity.settle("contact-1", Some(named));
    f.analytics.contact_changed();
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one"]);
}

/// A refused identify leaves the contact as it was, so no change is announced.
#[tokio::test]
async fn an_event_leaves_soon_after_its_contact_settled_without_a_change() {
    let f = Fixture::new();
    f.identity.settle("ann", Some(Err(Error::Timeout)));
    f.identity.set_contact("ann");
    f.track("one").await;
    f.deliver().await;
    assert!(f.requests(WARP9).is_empty());

    let stayed = Ok(Some("contact-1".into()));
    f.identity.settle("ann", Some(stayed));
    f.advance(Duration::from_secs(5)).await;
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one"]);
}

#[tokio::test]
async fn what_happened_while_contacts_were_off_names_no_contact() {
    let f = Fixture::new();
    f.identity.contact.send_replace(None);
    f.track("one").await;
    f.identity.set_contact("contact-2");
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one"]);
    assert_eq!(header(&f.requests(WARP9)[0], "X-UA-Contact-ID"), None);
    assert_eq!(
        f.sent(WARP9)[0]["data"]["device"],
        json!({"channel_id": "channel-1"})
    );
}

#[tokio::test]
async fn flush_sends_without_waiting_for_the_schedule() {
    let f = Fixture::new();
    f.track("one").await;
    f.analytics.flush(Duration::from_secs(5)).await.unwrap();
    assert_eq!(f.sent_names(), ["one"]);
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one"]);

    f.harness.transport.set_handler(answer(500));
    f.track("two").await;
    let result = f.analytics.flush(Duration::from_secs(5)).await;
    assert_eq!(result.unwrap_err().status(), Some(500));
}

#[tokio::test]
async fn flush_leaves_events_that_have_no_channel_yet() {
    let f = Fixture::patient(Default::default());
    f.track("one").await;
    settle().await;
    f.identity.channel.send_replace(None);
    f.track("two").await;
    f.analytics.flush(Duration::from_secs(5)).await.unwrap();
    assert_eq!(f.sent_names(), ["one"]);

    f.identity.channel.send_replace(Some("channel-1".into()));
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one", "two"]);
}

#[tokio::test]
async fn flush_gives_up_at_its_limit_and_keeps_the_events() {
    let f = Fixture::new();
    f.identity.settle("contact-1", None);
    f.track("one").await;
    let analytics = f.analytics.clone();
    let limit = Duration::from_secs(5);
    let flush = tokio::spawn(async move { analytics.flush(limit).await });
    f.advance(limit).await;
    assert_eq!(flush.await.unwrap(), Err(Error::Timeout));
    assert!(f.requests(WARP9).is_empty());

    f.identity.settle("contact-1", Some(Ok(None)));
    f.deliver().await;
    assert_eq!(f.sent_names(), ["one"]);
}

#[tokio::test]
async fn nothing_is_sent_after_the_last_handle_is_dropped() {
    let f = Fixture::new();
    f.track("one").await;
    settle().await;
    let Fixture {
        analytics,
        harness,
        identity: _identity,
    } = f;
    let clone = analytics.clone();
    drop(analytics);
    drop(clone);
    settle().await;
    harness.clock.advance(Duration::from_secs(3600));
    settle().await;
    assert!(harness.transport.requests().is_empty());

    let restarted = Fixture::restart(harness.storage.clone());
    restarted.deliver().await;
    assert_eq!(restarted.sent_names(), ["one"]);
}

#[test]
fn calls_can_be_awaited_outside_tokio() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let f = {
        let _inside = runtime.enter();
        Fixture::new()
    };
    let result: Result<()> = futures::executor::block_on(async {
        f.analytics.track(CustomEvent::new("one")).await?;
        f.analytics.track_screen("home").await?;
        f.analytics.flush(Duration::from_secs(60)).await
    });
    result.unwrap();
    assert_eq!(f.sent_names(), ["one"]);
}

#[tokio::test]
async fn what_happened_before_there_was_a_channel_keeps_its_contact() {
    let f = Fixture::patient(Default::default());
    f.identity.channel.send_replace(None);
    f.track("one").await;
    f.analytics.set_metered_usage_enabled(true);
    f.analytics.record_usage(usage("use-1")).await.unwrap();
    f.identity.set_contact("contact-2");
    f.track("two").await;
    f.identity.channel.send_replace(Some("channel-1".into()));
    f.deliver().await;

    let requests = f.requests(WARP9);
    let contacts: Vec<_> = requests
        .iter()
        .map(|request| header(request, "X-UA-Contact-ID"))
        .collect();
    assert_eq!(contacts, [Some("contact-1"), Some("contact-2")]);
    let sent = f.sent(WARP9);
    let device = json!({ "channel_id": "channel-1", "contact_id": "contact-1" });
    assert_eq!(sent[0]["data"]["device"], device);
    let usage = f.requests(USAGE);
    let usage = airship_core::testing::json_body(&usage[0]);
    assert_eq!(usage["usage"][0]["contact_id"], "contact-1");
}

#[tokio::test]
async fn a_custom_event_is_refused_while_there_is_no_channel() {
    let f = Fixture::new();
    f.identity.channel.send_replace(None);
    let refused = f.analytics.track(CustomEvent::new("one")).await;
    assert_eq!(refused, Err(Error::MissingChannel));

    f.identity.channel.send_replace(Some("channel-1".into()));
    f.track("two").await;
    f.deliver().await;
    assert_eq!(f.sent_names(), ["two"]);
}
