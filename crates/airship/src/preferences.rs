//! Preference centers and the subscriptions behind their toggles.

use airship_channel::{Channel, Contact};
use airship_core::{Feature, PrivacyManager, Result};
use airship_remote::preference_center::{
    self as model, ConditionState, ContactLists, PreferenceCenter, PreferenceCenterState, Scope,
    SubscriptionEdit,
};

#[derive(Clone)]
pub struct PreferenceCenters {
    pub(crate) centers: model::PreferenceCenters,
    pub(crate) channel: Channel,
    pub(crate) contact: Contact,
    pub(crate) privacy: PrivacyManager,
}

impl PreferenceCenters {
    pub async fn list(&self) -> Result<Vec<PreferenceCenter>> {
        self.centers.list().await
    }

    /// `None` when no preference center has this id.
    pub async fn get(&self, id: &str) -> Result<Option<PreferenceCenter>> {
        self.centers.get(id).await
    }

    /// The preference center together with the subscriptions its toggles show.
    pub async fn open(&self, id: &str) -> Result<Option<PreferenceCenterState>> {
        let Some(center) = self.get(id).await? else {
            return Ok(None);
        };
        let mut state = PreferenceCenterState::new(center);
        state.set_conditions(self.conditions());
        if state.uses_channel_lists() {
            state.set_channel_lists(self.channel_lists().await?);
        }
        if state.uses_contact_lists() {
            state.set_contact_lists(self.contact_lists().await?);
        }
        Ok(Some(state))
    }

    /// What decides which parts of a preference center show.
    pub fn conditions(&self) -> ConditionState {
        ConditionState {
            is_notification_opted_in: self.channel.is_opted_in(),
        }
    }

    /// The lists of this channel, with saved edits that are still on their way.
    pub async fn channel_lists(&self) -> Result<Vec<String>> {
        self.channel.subscriptions().list().await
    }

    /// The lists of the contact, with saved edits that are still on their way.
    pub async fn contact_lists(&self) -> Result<ContactLists> {
        let lists = self.contact.subscriptions().list().await?;
        Ok(lists
            .into_iter()
            .map(|(list, scopes)| (list, scopes.into_iter().map(scope_from_channel).collect()))
            .collect())
    }

    /// Applies the edits in order, or none of them if one is not allowed.
    pub fn save(&self, edits: &[SubscriptionEdit]) -> Result<()> {
        let is_contact = |edit: &SubscriptionEdit| matches!(edit, SubscriptionEdit::Contact { .. });
        self.privacy.require(Feature::TagsAndAttributes)?;
        if edits.iter().any(is_contact) {
            self.privacy.require(Feature::Contacts)?;
        }
        let mut channel = self.channel.subscriptions().edit();
        let mut contact = self.contact.subscriptions().edit();
        for edit in edits {
            match edit {
                SubscriptionEdit::Channel { list_id, subscribe } => {
                    channel = if *subscribe {
                        channel.subscribe(list_id)
                    } else {
                        channel.unsubscribe(list_id)
                    };
                }
                SubscriptionEdit::Contact {
                    list_id,
                    scopes,
                    subscribe,
                } => {
                    for scope in scopes.iter().map(|scope| scope_to_channel(*scope)) {
                        contact = if *subscribe {
                            contact.subscribe(list_id, scope)
                        } else {
                            contact.unsubscribe(list_id, scope)
                        };
                    }
                }
            }
        }
        if edits.iter().any(|edit| !is_contact(edit)) {
            channel.apply()?;
        }
        if edits.iter().any(is_contact) {
            contact.apply()?;
        }
        Ok(())
    }
}

fn scope_to_channel(scope: Scope) -> airship_channel::Scope {
    match scope {
        Scope::App => airship_channel::Scope::App,
        Scope::Web => airship_channel::Scope::Web,
        Scope::Email => airship_channel::Scope::Email,
        Scope::Sms => airship_channel::Scope::Sms,
    }
}

fn scope_from_channel(scope: airship_channel::Scope) -> Scope {
    match scope {
        airship_channel::Scope::App => Scope::App,
        airship_channel::Scope::Web => Scope::Web,
        airship_channel::Scope::Email => Scope::Email,
        airship_channel::Scope::Sms => Scope::Sms,
    }
}
