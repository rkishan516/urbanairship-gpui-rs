use std::{future::Future, pin::Pin, sync::Arc};

use airship_core::{
    CoreContext, Locale, Permission, PermissionStatus, Result,
    privacy::Feature,
    seams::{ContactInfo, Identity},
};
use base64::{
    Engine,
    alphabet::STANDARD,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    AudienceMatch,
    hash::{HashIdentifier, HashSelector},
    selector::{DeviceSelector, Selector},
    sticky,
};

/// How this SDK identifies itself to `device_types` selectors and in version predicates.
const DEVICE_TYPE: &str = "web";

/// A test device is named by this much of its channel id's SHA-256 digest.
const TEST_DEVICE_DIGEST_LEN: usize = 16;

const LENIENT_BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

pub(crate) struct Evaluation {
    pub core: CoreContext,
    pub identity: Arc<dyn Identity>,
    pub created_ms: i64,
    pub contact: Option<ContactInfo>,
}

impl Evaluation {
    /// Metadata comes from every selector that was evaluated, matched or not.
    pub(crate) fn check<'a>(
        &'a self,
        selector: &'a Selector,
    ) -> Pin<Box<dyn Future<Output = Result<AudienceMatch>> + Send + 'a>> {
        Box::pin(async move {
            match selector {
                Selector::Device(device) => self.check_device(device).await,
                Selector::Not(child) => {
                    let mut result = self.check(child).await?;
                    result.is_match = !result.is_match;
                    Ok(result)
                }
                Selector::And(children) => self.check_until(children, false).await,
                Selector::Or(children) => self.check_until(children, true).await,
            }
        })
    }

    /// Stops at the first child whose verdict is `decisive`.
    async fn check_until(&self, children: &[Selector], decisive: bool) -> Result<AudienceMatch> {
        let mut result = AudienceMatch {
            is_match: !decisive,
            reporting_metadata: Vec::new(),
        };
        for child in children {
            let child = self.check(child).await?;
            result.reporting_metadata.extend(child.reporting_metadata);
            if child.is_match == decisive {
                result.is_match = decisive;
                break;
            }
        }
        Ok(result)
    }

    async fn check_device(&self, selector: &DeviceSelector) -> Result<AudienceMatch> {
        if !self.meets_conditions(selector).await {
            return Ok(AudienceMatch::default());
        }
        match &selector.hash {
            Some(hash) => self.check_hash(hash).await,
            None => Ok(AudienceMatch::matched()),
        }
    }

    async fn meets_conditions(&self, selector: &DeviceSelector) -> bool {
        let equals = |required: Option<bool>, actual: bool| {
            required.is_none_or(|required| required == actual)
        };
        let is_new_user = self.identity.installed_at_ms() >= self.created_ms;
        selector
            .device_types
            .as_ref()
            .is_none_or(|types| types.iter().any(|t| t == DEVICE_TYPE))
            && self.is_test_device(&selector.test_devices)
            && equals(
                selector.notification_opt_in,
                self.identity.is_push_opted_in(),
            )
            && speaks(&selector.locales, &self.core.locale.get())
            && selector
                .tags
                .as_ref()
                .is_none_or(|tags| tags.matches(&self.identity.device_tags()))
            && (!selector.requires_analytics || self.core.privacy.is_enabled(Feature::Analytics))
            && selector.app_version.as_ref().is_none_or(|predicate| {
                predicate.matches(&json!({
                    DEVICE_TYPE: { "version": self.core.config.app_version },
                }))
            })
            && equals(selector.new_user, is_new_user)
            && self.has_permissions(selector).await
    }

    fn is_test_device(&self, test_devices: &[String]) -> bool {
        if test_devices.is_empty() {
            return true;
        }
        let Some(channel_id) = self.identity.current_channel_id() else {
            return false;
        };
        let digest = Sha256::digest(channel_id.as_str().as_bytes());
        test_devices.iter().any(|encoded| {
            LENIENT_BASE64
                .decode(encoded)
                .is_ok_and(|device| device == digest[..TEST_DEVICE_DIGEST_LEN])
        })
    }

    async fn has_permissions(&self, selector: &DeviceSelector) -> bool {
        let permissions = &self.core.permissions;
        if let Some(required) = selector.location_opt_in {
            let status = permissions.check(&Permission::Location).await;
            if required != (status == PermissionStatus::Granted) {
                return false;
            }
        }
        let Some(predicate) = &selector.permissions else {
            return true;
        };
        let statuses = permissions.check_all().await;
        let statuses = statuses
            .into_iter()
            .map(|(permission, status)| (permission.as_str().to_owned(), json!(status)))
            .collect();
        predicate.matches(&Value::Object(statuses))
    }

    async fn check_hash(&self, selector: &HashSelector) -> Result<AudienceMatch> {
        let id = match selector.identifier {
            HashIdentifier::Channel => String::from(self.identity.channel_id().await?.as_str()),
            HashIdentifier::Contact => match &self.contact {
                Some(contact) => String::from(contact.contact_id.as_str()),
                None => String::from(self.identity.contact().await?.contact_id.as_str()),
            },
        };
        let Some(sticky) = &selector.sticky else {
            return Ok(AudienceMatch {
                is_match: selector.contains(&id, self.core.clock.now_ms()),
                reporting_metadata: Vec::new(),
            });
        };
        let (is_match, metadata) = sticky::evaluate(&self.core, selector, sticky, &id)?;
        Ok(AudienceMatch {
            is_match,
            reporting_metadata: metadata.into_iter().collect(),
        })
    }
}

/// A tag without a country matches every country. Malformed tags match nothing.
fn speaks(tags: &[String], locale: &Locale) -> bool {
    tags.is_empty()
        || tags.iter().any(|tag| {
            tag.trim_end_matches(['-', '_'])
                .parse::<Locale>()
                .is_ok_and(|tag| {
                    tag.language() == locale.language()
                        && (tag.country().is_none() || tag.country() == locale.country())
                })
        })
}
