//! Flags on a device without a channel. The clock stands still, so a wait would never end.

use futures::FutureExt;

use super::*;

fn split_by(identifier: &str) -> Value {
    json!({ "hash": {
        "audience_hash": {
            "hash_identifier": identifier,
            "hash_algorithm": "farm_hash",
            "hash_prefix": "a:",
            "num_hash_buckets": 100,
        },
        "audience_subset": { "min_hash_bucket": 0, "max_hash_bucket": 99 },
    } })
}

fn without_channel(rows: &[Value]) -> Fixture {
    let fixture = Fixture::new(rows);
    *fixture.identity.has_no_channel.lock() = true;
    fixture
}

#[tokio::test]
async fn a_flag_that_needs_no_channel_is_decided_at_once() {
    for (audience, eligible) in [(everybody(), true), (nobody(), false)] {
        let fixture = without_channel(&[cool(json!({ "audience_selector": audience }))]);
        assert_eq!(fixture.cool().await.eligible, eligible);
        assert!(!fixture.flags.get("other").await.unwrap().exists);
    }
}

#[tokio::test]
async fn a_flag_that_needs_a_channel_fails_at_once() {
    let rows = [
        cool(json!({ "audience_selector": split_by("channel") })),
        cool(json!({ "audience_selector": split_by("contact") })),
        cool_deferred(json!({})),
    ];
    for row in rows {
        let fixture = without_channel(std::slice::from_ref(&row));
        let outcome = fixture.flags.get("cool").await;
        assert_eq!(outcome, Err(Error::MissingChannel), "{row}");
        assert_eq!(fixture.asked(), 0);
    }
}

#[tokio::test]
async fn a_flag_waits_for_the_contact_while_the_channel_is_being_created() {
    let fixture = Fixture::new(&[cool(json!({ "audience_selector": split_by("contact") }))]);
    *fixture.identity.is_offline.lock() = true;
    let flags = fixture.flags.clone();
    let asked = tokio::spawn(async move { flags.get("cool").await });
    crate::testing::settle().await;
    assert_eq!(asked.now_or_never().map(|_| ()), None);
}
