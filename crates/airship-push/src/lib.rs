//! Receives Web Push messages without a browser and turns them into typed Airship pushes.
//!
//! [`PushManager`] is the entry point. It opts the installation in and out through a
//! [`PushTransport`] and emits a [`PushMessage`] for each Airship push. [`AutopushTransport`] is
//! the built-in transport. The wire formats are described in `docs/protocol/push.md`.

mod actions;
mod autopush;
mod backoff;
mod base64url;
pub mod crypto;
mod manager;
mod message;
mod transport;

pub use actions::{
    ActionSubject, OpenTarget, PushActions, PushCustomEvent, PushScene, SubscriptionChange,
    TagChange,
};
pub use autopush::AutopushTransport;
pub use manager::PushManager;
pub use message::{PushButton, PushMessage};
pub use transport::{ConnectionState, PushSubscription, PushTransport, RawPush};
