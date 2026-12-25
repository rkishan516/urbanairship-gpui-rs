//! Preference centers: their configuration and the state of their toggles. No rendering.

mod model;
mod state;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use airship_core::{
    Error, Feature, Result,
    seams::{RemoteDataFeed, RemoteDataSnapshot},
};
use futures::{Stream, stream};
use tokio::sync::watch;

use crate::remote_data::RemoteData;

pub use model::{
    ActionButton, ActionMessage, Alert, AlertButton, AlertDisplay, ChannelSubscription, Condition,
    ContactLists, ContactManagement, ContactSubscription, ContactSubscriptionGroup, Display,
    EmailOptions, ErrorMessages, GroupComponent, Item, ItemSection, LabeledSectionBreak,
    ManagementAction, OptInStatus, Options, PreferenceCenter, Prompt, PromptButton, PromptDisplay,
    Registration, Resend, Scope, Section, SmsOptions, SmsSender,
};
pub use state::{ConditionState, PreferenceCenterState, SubscriptionEdit, Toggle, is_visible};

type Snapshots = watch::Receiver<Arc<RemoteDataSnapshot>>;

/// The preference centers configured for this project.
#[derive(Clone)]
pub struct PreferenceCenters {
    remote: RemoteData,
}

impl PreferenceCenters {
    pub fn new(remote: RemoteData) -> Self {
        Self { remote }
    }

    /// Any feature that is on will do. While all are off this fails with `FeatureDisabled`, as in
    /// the Web SDK. It names the contacts, which preference centers are mostly about. It fails with
    /// [`Error::MissingChannel`](airship_core::Error::MissingChannel) while there is no channel and
    /// none is being created.
    pub async fn list(&self) -> Result<Vec<PreferenceCenter>> {
        if !self.remote.is_data_collection_enabled() {
            return Err(Error::FeatureDisabled(Feature::Contacts));
        }
        Ok(model::preference_centers(&*self.remote.latest().await?))
    }

    /// The preference centers known now, and again each time one is added, edited or removed.
    ///
    /// Ends when the last handle to the remote data is dropped, and does not keep it alive.
    pub fn changes(&self) -> impl Stream<Item = Vec<PreferenceCenter>> + Send + Unpin + use<> {
        let next = |(mut snapshots, known): (Snapshots, Option<Vec<PreferenceCenter>>)| async move {
            loop {
                let current = {
                    let snapshot = snapshots.borrow_and_update();
                    snapshot
                        .is_loaded
                        .then(|| model::preference_centers(&snapshot))
                };
                if current.is_some() && current != known {
                    return current
                        .clone()
                        .map(|centers| (centers, (snapshots, current)));
                }
                snapshots.changed().await.ok()?;
            }
        };
        Box::pin(stream::unfold((self.remote.watch(), None), next))
    }

    /// `None` when no preference center has this id. Fails like [`Self::list`].
    pub async fn get(&self, id: &str) -> Result<Option<PreferenceCenter>> {
        let centers = self.list().await?;
        Ok(centers.into_iter().find(|center| center.id == id))
    }
}
