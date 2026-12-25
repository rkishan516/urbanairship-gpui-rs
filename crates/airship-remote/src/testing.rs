//! Doubles for the seams this crate reads from and writes to.

use std::{collections::BTreeSet, sync::Arc};

use airship_core::{
    ChannelId, ContactId, Error, HttpRequest, HttpResponse, Result,
    seams::{
        AnalyticsEvent, ContactInfo, EventSink, Identity, MeteredUsage, RemoteDataInfo,
        RemoteDataPayload, RemoteDataSource,
    },
    testing::{TEST_EPOCH_MS, TestHarness, json_response},
};
use async_trait::async_trait;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::RemoteData;

pub const APP_PATH: &str = "/api/remote-data/app/";
pub const CONTACT_PATH: &str = "/api/remote-data-contact/";
pub const FIRST_MODIFIED: &str = "Wed, 31 Dec 2025 10:00:00 GMT";

pub fn app_payload(payload_type: &str, data: Value) -> RemoteDataPayload {
    RemoteDataPayload {
        payload_type: payload_type.into(),
        timestamp_ms: TEST_EPOCH_MS,
        data,
        info: RemoteDataInfo {
            url: "/app".into(),
            last_modified: None,
            source: RemoteDataSource::App,
            contact_id: None,
        },
    }
}

pub struct FakeIdentity {
    pub contact_id: Mutex<ContactId>,
    pub token: Mutex<String>,
    /// Who the contact is once somebody asks for its token.
    pub contact_of_next_token: Mutex<Option<ContactId>>,
    /// While true, the contact does not settle.
    pub is_offline: watch::Sender<bool>,
    /// While false, nobody asked for a channel, and what needs one waits.
    pub has_channel: watch::Sender<bool>,
}

impl FakeIdentity {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            contact_id: Mutex::new("contact-1".into()),
            token: Mutex::new("token-1".into()),
            contact_of_next_token: Mutex::default(),
            is_offline: watch::Sender::new(false),
            has_channel: watch::Sender::new(true),
        })
    }
}

async fn until(state: &watch::Sender<bool>, wanted: bool) {
    let _ = state.subscribe().wait_for(|now| *now == wanted).await;
}

#[async_trait]
impl Identity for FakeIdentity {
    fn current_channel_id(&self) -> Option<ChannelId> {
        self.has_channel.borrow().then(|| "channel-1".into())
    }

    fn is_channel_expected(&self) -> bool {
        *self.has_channel.borrow()
    }

    fn current_contact_id(&self) -> Option<ContactId> {
        Some(self.contact_id.lock().clone())
    }

    async fn channel_id(&self) -> Result<ChannelId> {
        until(&self.has_channel, true).await;
        Ok("channel-1".into())
    }

    async fn contact(&self) -> Result<ContactInfo> {
        until(&self.has_channel, true).await;
        until(&self.is_offline, false).await;
        Ok(ContactInfo {
            contact_id: self.contact_id.lock().clone(),
            named_user_id: None,
            is_anonymous: true,
        })
    }

    async fn contact_token(&self) -> Result<(ContactId, String)> {
        if let Some(contact) = self.contact_of_next_token.lock().take() {
            *self.contact_id.lock() = contact;
        }
        Ok((self.contact_id.lock().clone(), self.token.lock().clone()))
    }

    async fn expire_contact_token(&self, token: &str) {
        let mut current = self.token.lock();
        if *current == token {
            *current = format!("{token}-renewed");
        }
    }

    fn device_tags(&self) -> BTreeSet<String> {
        BTreeSet::new()
    }

    fn is_push_opted_in(&self) -> bool {
        false
    }

    fn installed_at_ms(&self) -> i64 {
        TEST_EPOCH_MS
    }
}

#[derive(Default)]
pub struct RecordingSink {
    pub events: Mutex<Vec<AnalyticsEvent>>,
    pub usage: Mutex<Vec<MeteredUsage>>,
}

#[async_trait]
impl EventSink for RecordingSink {
    async fn record(&self, event: AnalyticsEvent) -> Result<()> {
        self.events.lock().push(event);
        Ok(())
    }

    async fn record_usage(&self, usage: MeteredUsage) -> Result<()> {
        self.usage.lock().push(usage);
        Ok(())
    }
}

pub fn listing(payloads: Value) -> Result<HttpResponse> {
    listing_modified(FIRST_MODIFIED, payloads)
}

pub fn listing_modified(last_modified: &str, payloads: Value) -> Result<HttpResponse> {
    let mut response = json_response(200, json!({ "ok": true, "payloads": payloads }))?;
    response
        .headers
        .push(("Last-Modified".into(), last_modified.into()));
    Ok(response)
}

pub fn payload(payload_type: &str, data: Value) -> Value {
    json!({ "type": payload_type, "timestamp": "2026-01-01T00:00:00Z", "data": data })
}

/// Answers the app listing with one payload and refuses everything else.
pub fn serve(harness: &TestHarness, payload_type: &'static str, data: Value) {
    harness.transport.set_handler(move |request: &HttpRequest| {
        if request.url.contains(APP_PATH) {
            listing(json!([payload(payload_type, data.clone())]))
        } else {
            Err(Error::Network("offline".into()))
        }
    });
}

pub fn remote_data(harness: &TestHarness) -> RemoteData {
    RemoteData::new(harness.context.clone(), FakeIdentity::new()).unwrap()
}

/// Lets every task that can make progress do so. The test runtime is single threaded.
pub async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}
