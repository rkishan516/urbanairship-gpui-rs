//! Verdicts of sticky hash audiences, kept so that a later change to the buckets does not move
//! people who were already assigned.

use std::collections::BTreeMap;

use airship_core::{
    CoreContext, Feature, FeatureSet, PrivacyObservation, Result, Storage, storage::StorageExt,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hash::{HashSelector, Sticky};

const KEY: &str = "audience.sticky";

/// Every evaluator shares one document, whichever crate created it.
static DOCUMENT: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Verdict {
    is_match: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reporting_metadata: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at_ms: Option<i64>,
}

/// The remembered verdict for `id`, or a new one. Either way its expiry starts over.
pub(crate) fn evaluate(
    core: &CoreContext,
    selector: &HashSelector,
    sticky: &Sticky,
    id: &str,
) -> Result<(bool, Option<Value>)> {
    let now = core.clock.now_ms();
    let key = format!("{}:{id}:{}", selector.identifier.as_str(), sticky.id);

    let _guard = DOCUMENT.lock();
    let mut verdicts: BTreeMap<String, Verdict> = core.storage.read(KEY)?.unwrap_or_default();
    verdicts.retain(|_, verdict| verdict.expires_at_ms.is_none_or(|expiry| now <= expiry));

    let verdict = verdicts.entry(key).or_insert_with(|| Verdict {
        is_match: selector.contains(id, now),
        reporting_metadata: sticky.reporting_metadata.clone(),
        expires_at_ms: None,
    });
    verdict.expires_at_ms = sticky.last_access_ttl_ms.map(|ttl| now.saturating_add(ttl));
    let result = (verdict.is_match, verdict.reporting_metadata.clone());
    if is_used(&core.privacy.chosen()) {
        core.storage.write(KEY, &verdicts)?;
    }
    Ok(result)
}

/// Removes the verdicts once nothing that evaluates audiences is left on.
pub(crate) fn observe_privacy(core: &CoreContext) -> PrivacyObservation {
    if !is_used(&core.privacy.chosen()) {
        forget(&*core.storage);
    }
    let observed = core.storage.clone();
    core.privacy.observe(move |chosen| {
        if !is_used(chosen) {
            forget(&*observed);
        }
    })
}

fn is_used(chosen: &FeatureSet) -> bool {
    chosen.contains(&Feature::InAppAutomation) || chosen.contains(&Feature::FeatureFlags)
}

fn forget(storage: &dyn Storage) {
    let _guard = DOCUMENT.lock();
    if let Err(error) = storage.remove(KEY) {
        tracing::warn!(%error, "could not forget the sticky audiences");
    }
}
