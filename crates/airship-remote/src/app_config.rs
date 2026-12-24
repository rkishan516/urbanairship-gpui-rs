use airship_core::{Feature, FeatureSet, seams::RemoteDataPayload};
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::json::{lenient_default, lenient_option};

/// Applied in this order, so web settings replace the common ones.
const PAYLOAD_TYPES: [&str; 2] = ["app_config", "app_config:web"];

/// Settings Airship controls for the whole project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppConfig {
    /// Replaces the host for channel, contact and deferred requests.
    pub device_api_url: Option<String>,
    pub analytics_url: Option<String>,
    pub metered_usage_url: Option<String>,
    pub metered_usage_enabled: bool,
    /// Whether contact-scoped remote data exists for this project.
    pub fetch_contact_remote_data: bool,
    /// Features Airship has switched off. Already applied to `core.privacy`.
    pub disabled_features: FeatureSet,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Wire {
    #[serde(deserialize_with = "lenient_default")]
    airship_config: Urls,
    #[serde(deserialize_with = "lenient_default")]
    metered_usage: MeteredUsage,
    #[serde(deserialize_with = "lenient_default")]
    fetch_contact_remote_data: bool,
    #[serde(deserialize_with = "crate::json::lenient_items")]
    disabled_features: Vec<Feature>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Urls {
    #[serde(deserialize_with = "lenient_option")]
    device_api_url: Option<String>,
    #[serde(deserialize_with = "lenient_option")]
    analytics_url: Option<String>,
    #[serde(deserialize_with = "lenient_option")]
    metered_usage_url: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MeteredUsage {
    #[serde(deserialize_with = "lenient_default")]
    enabled: bool,
}

impl AppConfig {
    pub(crate) fn from_payloads(payloads: &[RemoteDataPayload]) -> Self {
        let mut merged = Map::new();
        for payload_type in PAYLOAD_TYPES {
            for payload in payloads.iter().filter(|p| p.payload_type == payload_type) {
                if let Value::Object(data) = &payload.data {
                    merged.extend(data.clone());
                }
            }
        }
        let wire = Wire::deserialize(Value::Object(merged)).unwrap_or_default();
        Self {
            device_api_url: wire.airship_config.device_api_url,
            analytics_url: wire.airship_config.analytics_url,
            metered_usage_url: wire.airship_config.metered_usage_url,
            metered_usage_enabled: wire.metered_usage.enabled,
            fetch_contact_remote_data: wire.fetch_contact_remote_data,
            disabled_features: wire.disabled_features.into_iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::app_payload;

    #[test]
    fn web_settings_replace_common_ones_whatever_the_payload_order() {
        let config = AppConfig::from_payloads(&[
            app_payload(
                "app_config:web",
                json!({ "disabled_features": ["push"], "metered_usage": { "enabled": true } }),
            ),
            app_payload(
                "app_config",
                json!({
                    "disabled_features": ["analytics"],
                    "fetch_contact_remote_data": true,
                    "airship_config": { "device_api_url": "https://device.example" }
                }),
            ),
        ]);
        assert_eq!(
            config,
            AppConfig {
                device_api_url: Some("https://device.example".into()),
                metered_usage_enabled: true,
                fetch_contact_remote_data: true,
                disabled_features: [Feature::Push].into(),
                ..AppConfig::default()
            }
        );
    }

    #[test]
    fn malformed_settings_fall_back_one_by_one() {
        let config = AppConfig::from_payloads(&[app_payload(
            "app_config",
            json!({
                "disabled_features": ["contacts", 4, "teleportation", "feature_flags"],
                "metered_usage": "yes",
                "airship_config": { "analytics_url": 7, "metered_usage_url": "https://usage.example" }
            }),
        )]);
        assert_eq!(
            config.disabled_features,
            [Feature::Contacts, Feature::FeatureFlags].into()
        );
        assert!(!config.metered_usage_enabled);
        assert_eq!(config.analytics_url, None);
        assert_eq!(
            config.metered_usage_url.as_deref(),
            Some("https://usage.example")
        );
    }
}
