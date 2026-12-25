use std::{collections::BTreeSet, sync::Arc};

use airship_core::{
    ChannelId, ContactId, Error, Result,
    seams::{AudienceOverrides, ContactInfo, Identity},
};
use async_trait::async_trait;

/// Answers [`Error::MissingChannel`] at once where the device would otherwise wait for a channel
/// that nobody asked for.
pub(crate) struct PromptIdentity(pub Arc<dyn Identity>);

impl PromptIdentity {
    async fn unless_channel_is_missing<T>(
        &self,
        answer: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            answer = answer => answer,
            () = std::future::ready(()), if !self.0.is_channel_expected() => {
                Err(Error::MissingChannel)
            }
        }
    }
}

#[async_trait]
impl Identity for PromptIdentity {
    async fn channel_id(&self) -> Result<ChannelId> {
        self.unless_channel_is_missing(self.0.channel_id()).await
    }

    async fn contact(&self) -> Result<ContactInfo> {
        self.unless_channel_is_missing(self.0.contact()).await
    }

    async fn contact_token(&self) -> Result<String> {
        self.unless_channel_is_missing(self.0.contact_token()).await
    }

    async fn settled_contact_id(&self, id: &ContactId) -> Result<Option<ContactId>> {
        let settled = self.0.settled_contact_id(id);
        self.unless_channel_is_missing(settled).await
    }

    fn is_channel_expected(&self) -> bool {
        self.0.is_channel_expected()
    }

    fn has_channel(&self) -> bool {
        self.0.has_channel()
    }

    fn current_channel_id(&self) -> Option<ChannelId> {
        self.0.current_channel_id()
    }

    fn current_contact_id(&self) -> Option<ContactId> {
        self.0.current_contact_id()
    }

    async fn expire_contact_token(&self, token: &str) {
        self.0.expire_contact_token(token).await;
    }

    fn device_tags(&self) -> BTreeSet<String> {
        self.0.device_tags()
    }

    fn is_push_opted_in(&self) -> bool {
        self.0.is_push_opted_in()
    }

    fn audience_overrides(&self) -> AudienceOverrides {
        self.0.audience_overrides()
    }

    fn installed_at_ms(&self) -> i64 {
        self.0.installed_at_ms()
    }
}
