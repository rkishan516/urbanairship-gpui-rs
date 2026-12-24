//! Ties what was prepared to the contact it was prepared for.

use std::time::Duration;

use airship_core::{ContactId, seams::Identity};
use futures::FutureExt;

use super::{
    Engine,
    entry::{Entry, Stage},
    recent::Doer,
};
use crate::state::Transition;

/// Nothing tells that an identify was queued, so look while a view offers a message that is
/// meant for one contact.
const CONTACT_CHECK: Duration = Duration::from_secs(1);

impl Engine {
    /// Whether `contact` is no longer the one who uses the app. Nobody in particular never is.
    pub(super) fn has_left(&self, contact: Option<&ContactId>) -> bool {
        contact.is_some_and(|id| self.identity.current_contact_id().as_ref() != Some(id))
    }

    /// Settled once the server has confirmed the contact and nothing is about to replace it.
    pub(super) fn present_doer(&self) -> Doer {
        let Some(id) = self.identity.current_contact_id() else {
            return Doer::Unsettled(None);
        };
        match self.identity.contact().now_or_never() {
            Some(Ok(contact)) => Doer::Contact(contact.contact_id),
            _ => Doer::Unsettled(Some(id)),
        }
    }

    /// Takes back what was prepared for a contact who left. What covers the app stays.
    pub(super) fn withdraw_from_former_contact(&mut self) {
        let mut stale = Vec::new();
        let mut is_offered = false;
        for (id, entry) in &self.entries {
            if self.has_left(prepared_for(entry)) {
                stale.push(id.clone());
            } else {
                is_offered |=
                    matches!(entry.stage, Stage::Embedded { .. }) && prepared_for(entry).is_some();
            }
        }
        for id in stale {
            self.withdraw(&id);
            self.apply(&id, Transition::Invalidate);
        }
        if is_offered {
            let now_ms = self.core.clock.now_ms();
            self.wake_at(now_ms.saturating_add(CONTACT_CHECK.as_millis() as i64));
        }
    }
}

/// With what the server has said since about who did something.
pub(super) fn settled(identity: &dyn Identity, doer: &Doer) -> Doer {
    let Doer::Unsettled(Some(id)) = doer else {
        return doer.clone();
    };
    match identity.settled_contact_id(id).now_or_never() {
        Some(Ok(Some(contact))) => Doer::Contact(contact),
        _ => doer.clone(),
    }
}

fn prepared_for(entry: &Entry) -> Option<&ContactId> {
    let report = match &entry.stage {
        Stage::Ready { prepared, .. } | Stage::Confirming { prepared, .. } => &prepared.report,
        Stage::Embedded { .. } => entry.record.execution.as_ref()?,
        Stage::Rest | Stage::Held { .. } | Stage::Preparing { .. } | Stage::Running { .. } => {
            return None;
        }
    };
    report.contact_id.as_ref()
}
