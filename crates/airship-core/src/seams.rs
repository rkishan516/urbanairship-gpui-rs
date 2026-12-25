//! The only types feature crates share with each other.

use std::{collections::BTreeSet, sync::Arc};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::{
    error::Result,
    ids::{ChannelId, ContactId, NamedUserId},
};

/// Something the app or its user did. Automation triggers count these.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum AppEvent {
    /// The SDK started. Counts as an app launch.
    AppInit,
    Foreground,
    Background,
    ScreenView {
        name: Option<String>,
    },
    /// `body` is the event as reported, which trigger predicates match against.
    CustomEvent {
        name: String,
        value: Option<f64>,
        body: Value,
    },
    FeatureFlagInteraction {
        body: Value,
    },
    PushReceived {
        body: Value,
    },
    /// An `in_app_*` report, keyed by its event type.
    InApp {
        event_type: String,
        body: Value,
    },
}

/// One entry for the analytics queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsEvent {
    pub event_type: String,
    pub body: Map<String, Value>,
}

/// One billable use of a feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeteredUsage {
    pub event_id: String,
    /// `web_impression` for in-app messages. Feature flag interactions are not metered.
    pub usage_type: String,
    pub product: String,
    pub entity_id: String,
    pub reporting_context: Option<Value>,
    pub contact_id: Option<ContactId>,
    pub timestamp_ms: i64,
}

/// Implemented by `airship-analytics`.
#[async_trait]
pub trait EventSink: Send + Sync + 'static {
    /// Queues an event for delivery and publishes the matching [`AppEvent`].
    async fn record(&self, event: AnalyticsEvent) -> Result<()>;
    /// Metered usage is queued even when analytics are off, without channel or contact.
    async fn record_usage(&self, usage: MeteredUsage) -> Result<()>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactInfo {
    pub contact_id: ContactId,
    pub named_user_id: Option<NamedUserId>,
    pub is_anonymous: bool,
}

/// Tag and attribute edits made so recently that the server may not know them yet, in wire form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudienceOverrides {
    pub tags: Map<String, Value>,
    pub attributes: Vec<Value>,
}

/// Implemented by `airship-channel`.
#[async_trait]
pub trait Identity: Send + Sync + 'static {
    fn current_channel_id(&self) -> Option<ChannelId>;
    /// Whether this installation has a channel. It still does while the SDK replaces one that the
    /// server lost, although [`Self::current_channel_id`] is `None` then.
    fn has_channel(&self) -> bool {
        self.current_channel_id().is_some()
    }
    /// Whether there is a channel, or one is being created. Without that, whoever waits for the
    /// channel or a contact may wait for as long as the app runs.
    fn is_channel_expected(&self) -> bool {
        true
    }
    /// Waits for registration to finish.
    async fn channel_id(&self) -> Result<ChannelId>;
    /// The contact that what happens now belongs to. `None` only while contacts are turned off.
    ///
    /// The id may be a stand-in that the server does not know: before the first contact is
    /// confirmed, and for the contact that a queued identify or reset leads to. Keep it, and ask
    /// [`Self::settled_contact_id`] before sending it anywhere.
    fn current_contact_id(&self) -> Option<ContactId> {
        None
    }
    /// The contact whose stored content the user may see. Unlike [`Self::current_contact_id`] it
    /// stays the same while a queued identify names the user of the current contact again.
    fn reader_contact_id(&self) -> Option<ContactId> {
        self.current_contact_id()
    }
    /// The server's id for a contact that [`Self::current_contact_id`] returned.
    ///
    /// Waits until the change that leads to the contact is answered, but not for later ones.
    /// `None` if there is no such contact any more, because contacts were turned off or the
    /// server never learned of it. After an error the answer may still come later.
    async fn settled_contact_id(&self, id: &ContactId) -> Result<Option<ContactId>> {
        Ok(Some(id.clone()))
    }
    /// The contact after every queued identify or reset has settled.
    async fn contact(&self) -> Result<ContactInfo>;
    /// Bearer token for contact-scoped endpoints, refreshed when it is about to expire, and the
    /// contact it is for. The contact may have changed since the caller learned of one.
    async fn contact_token(&self) -> Result<(ContactId, String)>;
    /// Drops a token the server rejected.
    async fn expire_contact_token(&self, token: &str);
    /// Tags in the `device` group, pending edits included.
    fn device_tags(&self) -> BTreeSet<String>;
    fn is_push_opted_in(&self) -> bool;
    /// What to send along when the server decides something from tags or attributes.
    fn audience_overrides(&self) -> AudienceOverrides {
        AudienceOverrides::default()
    }
    /// When this installation first ran.
    fn installed_at_ms(&self) -> i64;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteDataSource {
    App,
    Contact,
}

/// Which fetch produced a payload, so stale content can be recognised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteDataInfo {
    pub url: String,
    pub last_modified: Option<String>,
    pub source: RemoteDataSource,
    pub contact_id: Option<ContactId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteDataPayload {
    #[serde(rename = "type")]
    pub payload_type: String,
    pub timestamp_ms: i64,
    pub data: Value,
    pub info: RemoteDataInfo,
}

/// Everything currently known, replaced whole on each refresh.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RemoteDataSnapshot {
    pub payloads: Vec<RemoteDataPayload>,
    /// False until the first refresh of this session ends or a cached listing is loaded.
    pub is_loaded: bool,
    /// Whether the server answered for the listing of the app since this run began, also if it only
    /// said that the cached one is still right.
    pub is_confirmed: bool,
}

impl RemoteDataSnapshot {
    pub fn of_type<'a>(
        &'a self,
        payload_type: &'a str,
    ) -> impl Iterator<Item = &'a RemoteDataPayload> {
        self.payloads
            .iter()
            .filter(move |p| p.payload_type == payload_type)
    }
}

/// Implemented by `airship-remote`.
#[async_trait]
pub trait RemoteDataFeed: Send + Sync + 'static {
    fn watch(&self) -> watch::Receiver<Arc<RemoteDataSnapshot>>;
    /// Refreshes if due, then reports whether `info` still matches the server.
    async fn is_current(&self, info: &RemoteDataInfo) -> bool;
    /// The server said content from `info` is out of date. Forces a refresh.
    async fn mark_outdated(&self, info: &RemoteDataInfo);
}
