//! What depends on the clock and on dates the server leaves out.

use super::*;

#[tokio::test]
async fn a_row_without_a_creation_date_is_as_old_as_its_listing() {
    for (listed, is_new_user) in [
        ("2025-12-31T00:00:00Z", true),
        ("2026-01-02T00:00:00Z", false),
    ] {
        let mut undated = cool(json!({ "audience_selector": { "new_user": true } }));
        undated.as_object_mut().unwrap().remove("created");
        let mut payload = payload("feature_flags", json!({ "feature_flags": [undated] }));
        payload["timestamp"] = listed.into();
        let fixture = Fixture::new(&[]);
        let transport = &fixture.harness.transport;
        transport.set_handler(move |_| listing(json!([payload])));
        let flag = fixture.cool().await;
        assert!(flag.exists);
        assert_eq!(flag.eligible, is_new_user, "{listed}");
    }
}

#[tokio::test]
async fn an_answer_expires_even_if_the_clock_was_set_back() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([found(json!(1)), found(json!(2))]);
    assert_eq!(fixture.cool().await.data, Some(json!(1)));
    fixture
        .harness
        .clock
        .set_back(Duration::from_secs(365 * 86_400));
    assert_eq!(fixture.cool().await.data, Some(json!(2)));
}

#[tokio::test]
async fn a_server_delay_does_not_grow_when_the_clock_is_set_back() {
    let fixture = Fixture::new(&[cool_deferred(json!({}))]);
    fixture.answer([retry_after(503, "60"), found(json!(1))]);
    assert!(fixture.flags.get("cool").await.is_err());
    fixture
        .harness
        .clock
        .set_back(Duration::from_secs(365 * 86_400));
    assert_eq!(fixture.cool().await.data, Some(json!(1)));
}
