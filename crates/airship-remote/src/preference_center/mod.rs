//! Preference centers: their configuration and the state of their toggles. No rendering.

mod model;
mod state;
#[cfg(test)]
mod tests;

use airship_core::Result;

use crate::remote_data::RemoteData;

pub use model::{
    ActionButton, ActionMessage, Alert, AlertButton, AlertDisplay, ChannelSubscription, Condition,
    ContactLists, ContactManagement, ContactSubscription, ContactSubscriptionGroup, Display,
    EmailOptions, ErrorMessages, GroupComponent, Item, ItemSection, LabeledSectionBreak,
    ManagementAction, OptInStatus, Options, PreferenceCenter, Prompt, PromptButton, PromptDisplay,
    Registration, Resend, Scope, Section, SmsOptions, SmsSender,
};
pub use state::{ConditionState, PreferenceCenterState, SubscriptionEdit, Toggle, is_visible};

/// The preference centers configured for this project.
#[derive(Clone)]
pub struct PreferenceCenters {
    remote: RemoteData,
}

impl PreferenceCenters {
    pub fn new(remote: RemoteData) -> Self {
        Self { remote }
    }

    pub async fn list(&self) -> Result<Vec<PreferenceCenter>> {
        Ok(model::preference_centers(&*self.remote.latest().await?))
    }

    /// `None` when no preference center has this id.
    pub async fn get(&self, id: &str) -> Result<Option<PreferenceCenter>> {
        let centers = self.list().await?;
        Ok(centers.into_iter().find(|center| center.id == id))
    }
}
