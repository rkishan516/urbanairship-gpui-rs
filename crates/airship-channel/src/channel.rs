use std::{collections::BTreeSet, sync::Arc};

use airship_core::{ChannelId, Error, EventStream, Feature, Permission, PermissionStatus, Result};

use crate::{
    editors::{AttributeEditor, SubscriptionListEditor, TagEditor, Target},
    engine::{Engine, Owner},
    lanes::is_refusal,
    registration::PushSubscription,
};

/// This installation, as Airship addresses it.
#[derive(Clone)]
pub struct Channel(Arc<Owner>);

impl Channel {
    pub(crate) fn new(owner: Arc<Owner>) -> Self {
        Self(owner)
    }

    pub(crate) fn engine(&self) -> &Engine {
        &self.0.engine
    }

    /// The channel id, if the channel exists already.
    pub fn id(&self) -> Option<ChannelId> {
        self.engine().state().channel.id.clone()
    }

    pub(crate) fn is_expected(&self) -> bool {
        let state = self.engine().state();
        state.channel.id.is_some() || state.channel.wanted
    }

    /// Also true while a channel that the server lost is being replaced.
    pub(crate) fn exists(&self) -> bool {
        let state = self.engine().state();
        let channel = &state.channel;
        channel.id.is_some() || (channel.wanted && channel.lost)
    }

    /// Waits until the channel exists. Does not create it.
    pub async fn wait_for_id(&self) -> Result<ChannelId> {
        self.engine()
            .wait_until(|engine| {
                let id = engine.state().channel.id.clone();
                if id.is_none() && engine.core.privacy.enabled().is_empty() {
                    return Err(Error::DataCollectionDisabled);
                }
                Ok(id)
            })
            .await
    }

    /// Registers this installation, unless it already is.
    ///
    /// After a failure that may pass, registration is tried again in the background.
    pub async fn create(&self) -> Result<ChannelId> {
        if let Some(id) = self.id() {
            return Ok(id);
        }
        let engine = self.engine();
        if engine.core.privacy.enabled().is_empty() {
            return Err(Error::DataCollectionDisabled);
        }
        engine
            .state()
            .channel
            .update(|channel| channel.wanted = true)?;
        engine.register().await?;
        self.id().ok_or(Error::MissingChannel)
    }

    /// Yields the id at once, also when it was restored from storage, and again whenever it
    /// changes: when the channel is created, and when Airship replaces it. `None` means that
    /// there is no channel.
    pub fn id_changes(&self) -> EventStream<Option<ChannelId>> {
        self.engine().channel_id.subscribe().into()
    }

    /// Emits the id when a channel is newly created, not when it is restored from storage.
    pub fn created(&self) -> EventStream<ChannelId> {
        self.engine().created.subscribe()
    }

    /// Lets Airship send push messages to `subscription`, creating the channel if needed.
    ///
    /// After a failure that may pass, the opt-in stands and is reported again later. Dropping the
    /// future does not stop the opt-in.
    pub async fn opt_in(&self, subscription: PushSubscription) -> Result<()> {
        let engine = self.0.engine.clone();
        let runtime = engine.core.runtime.clone();
        // An opt-in that is refused must be undone even if the caller stopped waiting.
        runtime
            .run(async move { engine.opt_in(subscription).await })
            .await
    }

    /// Stops push messages. Takes effect locally at once, even if the server cannot be told yet.
    pub async fn opt_out(&self) -> Result<()> {
        let engine = self.engine();
        let has_channel = {
            let mut state = engine.state();
            state.channel.update(|channel| channel.push = None)?;
            state.channel.id.is_some()
        };
        if !has_channel {
            engine.notify();
            return Ok(());
        }
        match engine.register().await {
            // The opt-out was already reported when data collection ended.
            Err(Error::DataCollectionDisabled) => Ok(()),
            outcome => outcome,
        }
    }

    pub fn is_opted_in(&self) -> bool {
        let engine = self.engine();
        engine.is_opted_in(&engine.state())
    }

    pub fn opt_in_changes(&self) -> EventStream<bool> {
        self.engine().opt_in_changes.subscribe()
    }

    /// Tags in the `device` group, edits still to be sent included.
    pub fn device_tags(&self) -> BTreeSet<String> {
        let engine = self.engine();
        if !engine.core.privacy.is_enabled(Feature::TagsAndAttributes) {
            return BTreeSet::new();
        }
        engine.state().channel.device_tags.clone()
    }

    /// When this installation first ran.
    pub fn installed_at_ms(&self) -> i64 {
        self.engine().state().channel.installed_at_ms
    }

    pub fn edit_tags(&self) -> TagEditor {
        TagEditor::new(self.0.clone(), Target::Channel)
    }

    pub fn edit_attributes(&self) -> AttributeEditor {
        AttributeEditor::new(self.0.clone(), Target::Channel)
    }

    pub fn subscriptions(&self) -> ChannelSubscriptions {
        ChannelSubscriptions(self.0.clone())
    }
}

impl Engine {
    async fn opt_in(&self, subscription: PushSubscription) -> Result<()> {
        self.core.privacy.require(Feature::Push)?;
        let permissions = &self.core.permissions;
        if permissions.check(&Permission::DisplayNotifications).await == PermissionStatus::Denied {
            return Err(Error::UserDeniedPermission);
        }
        let previous = {
            let mut state = self.state();
            let previous = state.channel.push.clone();
            state.channel.update(|channel| {
                channel.push = Some(subscription.clone());
                channel.wanted |= channel.id.is_none();
            })?;
            previous
        };
        let outcome = self.register().await;
        if outcome.as_ref().is_err_and(is_refusal) {
            self.state().channel.settle(|channel| {
                if channel.push.as_ref() == Some(&subscription) {
                    channel.push = previous;
                }
            });
            self.notify();
        }
        outcome
    }
}

/// The subscription lists of the channel.
#[derive(Clone)]
pub struct ChannelSubscriptions(Arc<Owner>);

impl ChannelSubscriptions {
    pub fn edit(&self) -> SubscriptionListEditor {
        SubscriptionListEditor::new(self.0.clone())
    }

    /// The lists the channel is subscribed to, edits still to be sent included.
    pub async fn list(&self) -> Result<Vec<String>> {
        let engine = self.0.engine.clone();
        let runtime = engine.core.runtime.clone();
        runtime
            .run(async move { engine.channel_lists().await })
            .await
    }
}
