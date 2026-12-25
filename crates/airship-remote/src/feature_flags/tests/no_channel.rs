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

#[tokio::test]
async fn no_flag_is_decided_before_the_app_wants_a_channel() {
    let rows = [
        cool(json!({})),
        cool(json!({ "audience_selector": split_by("contact") })),
        cool_deferred(json!({})),
    ];
    for row in rows {
        // The listing is there, from a run that had a channel.
        let earlier = Fixture::new(std::slice::from_ref(&row));
        earlier.flags.get("other").await.unwrap();
        let storage = earlier.harness.storage.clone();
        let fixture = Fixture::on(
            harness_with(test_config(), storage),
            std::slice::from_ref(&row),
        );
        fixture.identity.has_channel.send_replace(false);
        for name in ["cool", "other"] {
            let outcome = fixture.flags.get(name).await;
            assert_eq!(outcome, Err(Error::MissingChannel), "{row}");
        }
        assert!(fixture.harness.transport.requests().is_empty());
    }
}

#[tokio::test]
async fn a_flag_waits_for_the_contact_while_the_channel_is_being_created() {
    let fixture = Fixture::new(&[cool(json!({ "audience_selector": split_by("contact") }))]);
    fixture.identity.is_offline.send_replace(true);
    let flags = fixture.flags.clone();
    let asked = tokio::spawn(async move { flags.get("cool").await });
    crate::testing::settle().await;
    assert_eq!(asked.now_or_never().map(|_| ()), None);
}
