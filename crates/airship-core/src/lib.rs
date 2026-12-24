//! UI-agnostic foundation of the Airship SDK.
//!
//! Every feature crate is built on [`CoreContext`] and talks to its siblings only through the
//! traits in [`seams`].

pub mod api;
pub mod clock;
pub mod config;
pub mod context;
pub mod emitter;
pub mod error;
pub mod ids;
pub mod locale;
pub mod permissions;
pub mod privacy;
pub mod runtime;
pub mod seams;
pub mod storage;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod transport;

pub use api::{ApiClient, ApiRequest, Auth};
pub use clock::{Clock, SystemClock};
pub use config::{Config, ConfigBuilder, Site};
pub use context::CoreContext;
pub use emitter::{Emitter, EventStream};
pub use error::{Error, Result};
pub use ids::{ChannelId, ContactId, NamedUserId};
pub use locale::{Locale, LocaleManager};
pub use permissions::{
    Permission, PermissionChange, PermissionDelegate, PermissionStatus, PermissionsManager,
};
pub use privacy::{Feature, FeatureSet, PrivacyManager, PrivacyObservation};
pub use runtime::Runtime;
pub use storage::{FileStorage, MemoryStorage, Storage, StorageExt};
pub use transport::{HttpRequest, HttpResponse, Method, ReqwestTransport, Transport};

/// Airship Web SDK release whose behaviour and wire format this SDK follows.
pub const PARITY_VERSION: &str = "2.25.2";
