//! Channel registration, contacts, and their tags, attributes and subscription lists.
//!
//! [`AirshipIdentity::start`] gives a [`Channel`] and a [`Contact`]. Edits are stored before they
//! are sent, survive a restart and are delivered in order. All work stops when the last handle is
//! dropped.

mod channel;
mod contact;
mod contact_channel_list;
mod contact_channels;
mod contact_lane;
mod contact_state;
mod editors;
mod edits;
mod engine;
mod lanes;
mod lists;
mod registration;

use std::collections::BTreeSet;

use airship_core::{
    ChannelId, ContactId, CoreContext, Result,
    seams::{AudienceOverrides, ContactInfo, Identity},
};
use async_trait::async_trait;

pub use channel::{Channel, ChannelSubscriptions};
pub use contact::{Contact, ContactSubscriptions};
pub use contact_channel_list::ContactChannel;
pub use contact_channels::{
    ChannelPlatform, CommercialConsent, EmailOptions, SmsSender, SmsValidation, TrackingConsent,
};
pub use contact_state::{AssociatedChannel, ContactConflict};
pub use editors::{
    AttributeEditor, AttributeValue, ScopedSubscriptionListEditor, SubscriptionListEditor,
    TagEditor,
};
pub use edits::{
    AttributeMutation, AudienceEdits, DEVICE_GROUP, Scope, SubscriptionAction,
    SubscriptionMutation, TagGroupChange, TagGroupMutation, TagMutations,
};
pub use registration::PushSubscription;

/// The channel and contact of this installation.
#[derive(Clone)]
pub struct AirshipIdentity {
    pub channel: Channel,
    pub contact: Contact,
}

impl AirshipIdentity {
    /// Restores stored state and starts delivering in the background.
    ///
    /// Nothing is sent until a channel is asked for, either now or in an earlier session.
    pub fn start(core: CoreContext) -> Result<Self> {
        let owner = engine::Owner::start(core)?;
        Ok(Self {
            channel: Channel::new(owner.clone()),
            contact: Contact::new(owner),
        })
    }

    /// Tries to deliver everything that is queued, without waiting for a retry delay to end.
    ///
    /// Fails with the first reason why something stays queued. Bound the wait yourself.
    pub async fn flush(&self) -> Result<()> {
        self.channel.engine().flush().await
    }
}

#[async_trait]
impl Identity for AirshipIdentity {
    fn current_channel_id(&self) -> Option<ChannelId> {
        self.channel.id()
    }

    fn has_channel(&self) -> bool {
        self.channel.exists()
    }

    fn is_channel_expected(&self) -> bool {
        self.channel.is_expected()
    }

    async fn channel_id(&self) -> Result<ChannelId> {
        self.channel.wait_for_id().await
    }

    fn current_contact_id(&self) -> Option<ContactId> {
        self.contact.latest_id()
    }

    fn reader_contact_id(&self) -> Option<ContactId> {
        self.contact.reader_id()
    }

    async fn settled_contact_id(&self, id: &ContactId) -> Result<Option<ContactId>> {
        self.contact.settled_id(id).await
    }

    async fn contact(&self) -> Result<ContactInfo> {
        self.contact.settled().await
    }

    async fn contact_token(&self) -> Result<(ContactId, String)> {
        self.contact.engine().contact_token().await
    }

    async fn expire_contact_token(&self, token: &str) {
        self.contact.expire_token(token);
    }

    fn device_tags(&self) -> BTreeSet<String> {
        self.channel.device_tags()
    }

    fn is_push_opted_in(&self) -> bool {
        self.channel.is_opted_in()
    }

    fn audience_overrides(&self) -> AudienceOverrides {
        self.channel.engine().audience_overrides()
    }

    fn installed_at_ms(&self) -> i64 {
        self.channel.installed_at_ms()
    }
}
