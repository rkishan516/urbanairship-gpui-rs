//! Verdicts of sticky hash audiences, kept so that a later change to the buckets does not move
//! people who were already assigned.

use std::collections::BTreeMap;

use airship_core::{
    CoreContext, Feature, FeatureSet, PrivacyObservation, Result, Storage, storage::StorageExt,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hash::{HashIdentifier, HashSelector, Sticky};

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
    let chosen = core.privacy.chosen();
    if is_used(&chosen) {
        verdicts.retain(|key, _| may_keep(key, &chosen));
        core.storage.write(KEY, &verdicts)?;
    }
    Ok(result)
}

/// Removes the verdicts once nothing that evaluates audiences is left on, and those that name the
/// contact once contacts are off.
pub(crate) fn observe_privacy(core: &CoreContext) -> PrivacyObservation {
    forget(&*core.storage, &core.privacy.chosen());
    let observed = core.storage.clone();
    core.privacy
        .observe(move |chosen| forget(&*observed, chosen))
}

fn is_used(chosen: &FeatureSet) -> bool {
    chosen.contains(&Feature::InAppAutomation) || chosen.contains(&Feature::FeatureFlags)
}

fn may_keep(key: &str, chosen: &FeatureSet) -> bool {
    let is_contact = key.split(':').next() == Some(HashIdentifier::Contact.as_str());
    !is_contact || chosen.contains(&Feature::Contacts)
}

/// Removes what `chosen` does not allow to be kept.
fn forget(storage: &dyn Storage, chosen: &FeatureSet) {
    let _guard = DOCUMENT.lock();
    let forgotten = if is_used(chosen) {
        forget_contacts(storage, chosen)
    } else {
        storage.remove(KEY)
    };
    if let Err(error) = forgotten {
        tracing::warn!(%error, "could not forget the sticky audiences");
    }
}

fn forget_contacts(storage: &dyn Storage, chosen: &FeatureSet) -> Result<()> {
    if chosen.contains(&Feature::Contacts) {
        return Ok(());
    }
    let mut verdicts: BTreeMap<String, Verdict> = storage.read(KEY)?.unwrap_or_default();
    verdicts.retain(|key, _| may_keep(key, chosen));
    if verdicts.is_empty() {
        storage.remove(KEY)
    } else {
        storage.write(KEY, &verdicts)
    }
}
