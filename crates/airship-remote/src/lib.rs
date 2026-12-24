//! Remote data and the features Airship configures through it: app config, feature flags and
//! preference centers.
//!
//! The wire format is described in `docs/protocol/remote.md`.

mod app_config;
pub mod feature_flags;
mod json;
pub mod preference_center;
mod prompt_identity;
mod remote_data;
mod wait;

pub use app_config::AppConfig;
pub use feature_flags::{FeatureFlag, FeatureFlags};
pub use preference_center::{PreferenceCenter, PreferenceCenterState, PreferenceCenters};
pub use remote_data::{RemoteData, restore_remote_switches};

#[cfg(test)]
mod testing;
