//! Audience evaluation and deferred resolution, shared by feature flags and in-app automation.

use std::sync::Arc;

use airship_core::{
    CoreContext, PrivacyObservation, Result,
    seams::{ContactInfo, Identity},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod additional_check;
mod deferred;
mod evaluate;
mod farm_hash;
mod hash;
mod json;
mod predicate;
mod selector;
mod sticky;
mod version;

pub use additional_check::{
    AdditionalAudienceCheckConfig, AdditionalAudienceCheckOverrides, AdditionalAudienceChecker,
};
pub use deferred::{DeferredOutcome, DeferredRequest, DeferredResolver};
pub use predicate::{JsonMatcher, JsonPredicate, ValueMatcher};
pub use version::{VersionMatcher, compare_versions};

use crate::{evaluate::Evaluation, selector::Selector};

/// A `device_audience`, `compound_audience` or legacy `audience` selector as sent by Airship.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Audience(Value);

impl Audience {
    /// Both selectors must match when an item carries a device audience and a compound one.
    pub fn combine(device: Option<Self>, compound: Option<Self>) -> Option<Self> {
        let present = |audience: Option<Self>| audience.filter(|audience| !audience.0.is_null());
        let (Self(device), Self(compound)) = match (present(device), present(compound)) {
            (Some(device), Some(compound)) => (device, compound),
            (device, compound) => return device.or(compound),
        };
        let compound = match compound.get("selector") {
            Some(selector) if compound.get("type").is_none() => selector.clone(),
            _ => compound,
        };
        Some(Self(json!({
            "type": "and",
            "selectors": [{ "type": "atomic", "audience": device }, compound],
        })))
    }

    pub fn as_value(&self) -> &Value {
        &self.0
    }
}

impl From<Value> for Audience {
    fn from(selector: Value) -> Self {
        Self(selector)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudienceMatch {
    pub is_match: bool,
    /// Hash reporting metadata to attach to reports about the matched item.
    pub reporting_metadata: Vec<Value>,
}

impl AudienceMatch {
    fn matched() -> Self {
        Self {
            is_match: true,
            reporting_metadata: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub struct AudienceEvaluator {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    _privacy: Arc<PrivacyObservation>,
}

impl AudienceEvaluator {
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Self {
        Self {
            _privacy: Arc::new(sticky::observe_privacy(&core)),
            core,
            identity,
        }
    }

    /// No audience matches everyone. One that this SDK cannot understand matches nobody.
    ///
    /// `created_ms` is when the item was created, which `new_user` selectors compare against.
    /// `contact` replaces the current contact for hashing when given.
    ///
    /// Waits for channel registration, or for the contact to settle, only when a hash needs it.
    pub async fn evaluate(
        &self,
        audience: Option<&Audience>,
        created_ms: i64,
        contact: Option<&ContactInfo>,
    ) -> Result<AudienceMatch> {
        let Some(Audience(audience)) = audience.filter(|audience| !audience.0.is_null()) else {
            return Ok(AudienceMatch::matched());
        };
        let selector = match Selector::parse(audience) {
            Ok(selector) => selector,
            Err(error) => {
                tracing::warn!(%error, "an audience that cannot be read matches nobody");
                return Ok(AudienceMatch::default());
            }
        };
        let evaluation = Evaluation {
            core: self.core.clone(),
            identity: self.identity.clone(),
            created_ms,
            contact: contact.cloned(),
        };
        self.core
            .runtime
            .run(async move { evaluation.check(&selector).await })
            .await
    }
}
