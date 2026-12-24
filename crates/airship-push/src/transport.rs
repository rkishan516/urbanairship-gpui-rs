use std::fmt;

use airship_core::{EventStream, Result};
use async_trait::async_trait;
use tokio::sync::watch;
use url::Url;

/// What Airship needs to push to this installation. Goes into the channel registration.
#[derive(Clone, PartialEq, Eq)]
pub struct PushSubscription {
    /// Where the push service accepts messages. Registered as the channel's push address.
    pub endpoint: String,
    /// The receiver's uncompressed P-256 public key, base64url without padding.
    pub p256dh: String,
    /// The shared auth secret, base64url without padding.
    pub auth: String,
}

impl fmt::Debug for PushSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushSubscription")
            .field("endpoint", &origin(&self.endpoint))
            .finish_non_exhaustive()
    }
}

/// Whoever knows the whole endpoint can use it, so only its origin may be shown.
fn origin(endpoint: &str) -> String {
    Url::parse(endpoint).map_or_else(
        |_| "not a URL".to_owned(),
        |url| url.origin().ascii_serialization(),
    )
}

/// A decrypted message, before anyone looked at its content.
#[derive(Clone, PartialEq, Eq)]
pub struct RawPush {
    /// The same for every delivery of one message, so a redelivery can be recognised.
    pub id: String,
    /// `None` when the sender attached no payload.
    pub data: Option<Vec<u8>>,
}

impl fmt::Debug for RawPush {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RawPush")
            .field("id", &self.id)
            .field("data_bytes", &self.data.as_ref().map(Vec::len))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
}

/// A way to receive Web Push messages. Implement it to use a push service of your own.
///
/// A new transport stays offline until [`subscribe`](Self::subscribe) is called, except to finish an
/// unsubscribe that the last run could not.
/// [`PushManager`](crate::PushManager) calls it at every start while the user is opted in.
#[async_trait]
pub trait PushTransport: Send + Sync + 'static {
    /// Connects and returns the subscription for `vapid_public_key`.
    ///
    /// Must return the existing subscription when the key has not changed, across restarts too.
    /// A different key replaces the subscription, because its endpoint only accepts messages
    /// signed with the key it was made for.
    async fn subscribe(&self, vapid_public_key: &str) -> Result<PushSubscription>;

    /// Drops the subscription and disconnects. Succeeds when there is none, and when offline.
    async fn unsubscribe(&self) -> Result<()>;

    /// Goes offline but keeps the subscription for the next [`subscribe`](Self::subscribe).
    async fn disconnect(&self);

    /// Messages may repeat, with the same id. Pass each one to
    /// [`acknowledge`](Self::acknowledge) once it is dealt with.
    fn messages(&self) -> EventStream<RawPush>;

    /// The subscription in effect. The push service may replace it at any time.
    fn subscription(&self) -> watch::Receiver<Option<PushSubscription>>;

    fn connection(&self) -> watch::Receiver<ConnectionState>;

    /// The receiver has dealt with the message, so the push service need not deliver it again.
    ///
    /// Called once for each delivery. A push service that repeats nothing can ignore it.
    fn acknowledge(&self, _id: &str) {}
}
