//! What refreshes do after a failure, a change of contact or a corrected clock.

use std::{collections::BTreeSet, sync::mpsc, thread, time::Duration};

use airship_core::{
    ChannelId, MemoryStorage, Storage,
    seams::{AppEvent, ContactInfo},
    testing::{TestHarness, harness, json_response},
};
use serde_json::{Value, json};

use super::{
    tests::{answer_with_contact, serve_with_contact, types},
    *,
};
use crate::testing::{APP_PATH, FakeIdentity, remote_data, serve, settle};

const CONTACT_KEY: &str = "remote_data.contact";
const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

struct CountingIdentity {
    inner: Arc<FakeIdentity>,
    contact_calls: Mutex<usize>,
}

#[async_trait]
impl Identity for CountingIdentity {
    fn current_channel_id(&self) -> Option<ChannelId> {
        self.inner.current_channel_id()
    }

    async fn channel_id(&self) -> Result<ChannelId> {
        self.inner.channel_id().await
    }

    async fn contact(&self) -> Result<ContactInfo> {
        *self.contact_calls.lock() += 1;
        self.inner.contact().await
    }

    async fn contact_token(&self) -> Result<(ContactId, String)> {
        self.inner.contact_token().await
    }

    async fn expire_contact_token(&self, token: &str) {
        self.inner.expire_contact_token(token).await;
    }

    fn device_tags(&self) -> BTreeSet<String> {
        self.inner.device_tags()
    }

    fn is_push_opted_in(&self) -> bool {
        self.inner.is_push_opted_in()
    }

    fn installed_at_ms(&self) -> i64 {
        self.inner.installed_at_ms()
    }
}

#[tokio::test]
async fn the_loop_rests_after_a_failure_that_left_the_listing_current() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = Arc::new(CountingIdentity {
        inner: FakeIdentity::new(),
        contact_calls: Mutex::default(),
    });
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.start();
    settle().await;

    identity.inner.is_offline.send_replace(true);
    harness.context.app_events.emit(AppEvent::Foreground);
    settle().await;
    harness.clock.advance(Duration::from_secs(16));
    settle().await;
    identity.inner.is_offline.send_replace(false);
    harness.clock.advance(Duration::from_secs(5));
    settle().await;

    let before = *identity.contact_calls.lock();
    settle().await;
    assert_eq!(*identity.contact_calls.lock(), before);
}

/// Lets the contact change while a listing is being written.
struct SwitchingStorage {
    inner: MemoryStorage,
    remote: Mutex<Option<RemoteData>>,
    switch: Mutex<Option<thread::JoinHandle<()>>>,
}

impl Storage for SwitchingStorage {
    fn get(&self, key: &str) -> Result<Option<Value>> {
        self.inner.get(key)
    }

    fn set(&self, key: &str, value: Value) -> Result<()> {
        if key == CONTACT_KEY
            && let Some(remote) = self.remote.lock().take()
        {
            let (done, wait) = mpsc::channel();
            *self.switch.lock() = Some(thread::spawn(move || {
                remote.contact_changed(&"contact-2".into());
                let _ = done.send(());
            }));
            // Runs out when the change has to wait for this write.
            let _ = wait.recv_timeout(Duration::from_millis(5));
        }
        self.inner.set(key, value)
    }

    fn remove(&self, key: &str) -> Result<()> {
        self.inner.remove(key)
    }

    fn clear(&self) -> Result<()> {
        self.inner.clear()
    }
}

#[tokio::test]
async fn a_contact_change_during_the_write_leaves_nothing_of_the_previous_contact() {
    let harness = harness();
    serve_with_contact(&harness);
    let storage = Arc::new(SwitchingStorage {
        inner: harness.storage.clone(),
        remote: Mutex::default(),
        switch: Mutex::default(),
    });
    let mut context = harness.context.clone();
    context.storage = storage.clone();
    let remote = RemoteData::new(context, FakeIdentity::new()).unwrap();
    *storage.remote.lock() = Some(remote.clone());

    remote.latest().await.unwrap();
    let switch = storage
        .switch
        .lock()
        .take()
        .expect("the listing was written");
    switch.join().unwrap();

    assert_eq!(types(&remote), ["app_config"]);
    assert_eq!(harness.storage.get(CONTACT_KEY).unwrap(), None);
}

/// The wait is the server's, not that of the contact it answered.
#[tokio::test]
async fn a_contact_change_does_not_shorten_the_wait_that_the_server_asked_for() {
    let harness = harness();
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    let to_switch = Mutex::new(Some(remote.clone()));
    harness.transport.set_handler(move |request| {
        if request.url.contains("contact-1")
            && let Some(remote) = to_switch.lock().take()
        {
            *identity.contact_id.lock() = "contact-2".into();
            remote.contact_changed(&"contact-2".into());
            let mut refusal = json_response(429, Value::Null)?;
            refusal.headers.push(("Retry-After".into(), "60".into()));
            return Ok(refusal);
        }
        answer_with_contact(request)
    });
    remote.start();
    settle().await;
    harness.clock.advance(Duration::from_secs(59));
    settle().await;
    assert_eq!(harness.transport.requests_to("contact-2").len(), 0);
    harness.clock.advance(Duration::from_secs(1));
    settle().await;
    assert_eq!(types(&remote), ["app_config", "for_contact_2"]);
}

#[tokio::test]
async fn refreshes_go_on_after_the_clock_was_set_back() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({ "feature_flags": [] }));
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    let requests = || harness.transport.requests().len();
    assert_eq!(requests(), 1);

    harness.clock.set_back(YEAR);
    for expected in [2, 3] {
        harness.clock.advance(Duration::from_secs(5 * 60));
        settle().await;
        assert_eq!(requests(), expected);
    }
}

#[tokio::test]
async fn a_failure_does_not_block_refreshes_for_long_after_the_clock_was_set_back() {
    let harness = harness();
    let remote = remote_data(&harness);
    assert!(remote.latest().await.is_err());

    harness.clock.set_back(YEAR);
    serve(&harness, "feature_flags", json!({}));
    remote.latest().await.unwrap();
}

fn requests_to(harness: &TestHarness, path: &str) -> usize {
    let requests = harness.transport.requests();
    requests.iter().filter(|r| r.url.contains(path)).count()
}

#[tokio::test]
async fn a_new_contact_gets_a_fresh_app_listing_too() {
    let harness = harness();
    serve_with_contact(&harness);
    let identity = FakeIdentity::new();
    let remote = RemoteData::new(harness.context.clone(), identity.clone()).unwrap();
    remote.start();
    settle().await;
    assert_eq!(requests_to(&harness, APP_PATH), 1);

    *identity.contact_id.lock() = "contact-2".into();
    remote.contact_changed(&"contact-2".into());
    settle().await;
    assert_eq!(requests_to(&harness, APP_PATH), 2);
}

#[tokio::test]
async fn the_first_contact_of_a_run_costs_no_second_app_listing() {
    let harness = harness();
    serve(&harness, "feature_flags", json!({}));
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    remote.contact_changed(&"contact-1".into());
    settle().await;
    assert_eq!(requests_to(&harness, APP_PATH), 1);
}

/// Answers every request with an overload that asks for `retry_after`.
fn overload(harness: &TestHarness, retry_after: &'static str) {
    harness.transport.set_handler(move |_| {
        let mut response = json_response(503, Value::Null)?;
        let header = ("Retry-After".into(), retry_after.into());
        response.headers.push(header);
        Ok(response)
    });
}

#[tokio::test]
async fn an_overloaded_server_is_left_alone_for_as_long_as_it_asks() {
    let harness = harness();
    overload(&harness, "600");
    let remote = remote_data(&harness);
    remote.start();
    settle().await;
    assert_eq!(requests_to(&harness, APP_PATH), 1);

    // Neither the usual retries nor a trigger may cut the wait short.
    harness.clock.advance(Duration::from_secs(300));
    settle().await;
    let french = "fr-FR".parse().unwrap();
    harness.context.locale.set(french).unwrap();
    settle().await;
    assert!(remote.refresh().await.is_err());
    assert_eq!(requests_to(&harness, APP_PATH), 1);

    serve(&harness, "feature_flags", json!({}));
    harness.clock.advance(Duration::from_secs(300));
    settle().await;
    assert_eq!(requests_to(&harness, APP_PATH), 2);
    assert_eq!(types(&remote), ["feature_flags"]);
}

#[tokio::test]
async fn a_server_cannot_stop_refreshes_for_more_than_a_day() {
    let harness = harness();
    overload(&harness, "31536000");
    let remote = remote_data(&harness);
    assert!(remote.latest().await.is_err());

    serve(&harness, "feature_flags", json!({}));
    harness.clock.advance(Duration::from_secs(24 * 60 * 60));
    remote.latest().await.unwrap();
}
