use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    sync::Arc,
};

use airship_core::{
    ContactId, Error, EventStream, Feature, NamedUserId, Result, seams::ContactInfo,
};
use tokio::sync::oneshot;

use crate::{
    contact_channel_list::ContactChannel,
    contact_channels::{ChannelPlatform, EmailOptions, SmsSender, SmsValidation},
    contact_state::{ContactConflict, ContactRecord, Fate},
    editors::{AttributeEditor, ScopedSubscriptionListEditor, TagEditor, Target},
    edits::Scope,
    engine::{ContactWait, Engine, Owner, State},
    lanes::Lane,
};

/// The person using this installation.
///
/// Starts anonymous. [`Contact::identify`] ties it to one of the app's own users.
#[derive(Clone)]
pub struct Contact(Arc<Owner>);

impl Contact {
    pub(crate) fn new(owner: Arc<Owner>) -> Self {
        Self(owner)
    }

    pub(crate) fn engine(&self) -> &Engine {
        &self.0.engine
    }

    /// Runs on the SDK's runtime, which the network needs.
    fn run<T, F>(&self, work: impl FnOnce(Arc<Engine>) -> F) -> impl Future<Output = Result<T>>
    where
        T: Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        let engine = self.0.engine.clone();
        let runtime = engine.core.runtime.clone();
        runtime.run(work(engine))
    }

    /// The contact in use now. Its id is a local one until the server has confirmed it.
    pub fn current(&self) -> Result<ContactInfo> {
        let engine = self.engine();
        engine.core.privacy.require(Feature::Contacts)?;
        Ok(engine.info(&engine.state()))
    }

    pub fn id(&self) -> Option<ContactId> {
        self.current().ok().map(|info| info.contact_id)
    }

    /// The contact that the last queued identify or reset leads to, or else the current one.
    pub(crate) fn latest_id(&self) -> Option<ContactId> {
        let engine = self.engine();
        engine.core.privacy.require(Feature::Contacts).ok()?;
        Some(engine.state().contact.latest_id().clone())
    }

    pub(crate) fn reader_id(&self) -> Option<ContactId> {
        let engine = self.engine();
        engine.core.privacy.require(Feature::Contacts).ok()?;
        Some(engine.state().contact.reader_id().clone())
    }

    /// What the server calls the contact that [`Self::latest_id`] returned earlier.
    pub(crate) async fn settled_id(&self, id: &ContactId) -> Result<Option<ContactId>> {
        self.engine()
            .wait_until(|engine| {
                let state = engine.state();
                if !engine.core.privacy.is_enabled(Feature::Contacts) {
                    return Ok(Some(None));
                }
                match (state.contact.fate_of(id), &state.contact_failure) {
                    (Fate::Known(id), _) => Ok(Some(Some(id))),
                    (Fate::Gone, _) => Ok(Some(None)),
                    (Fate::Pending, Some(error)) => Err(error.clone()),
                    (Fate::Pending, None) => Ok(None),
                }
            })
            .await
    }

    pub fn named_user_id(&self) -> Option<NamedUserId> {
        self.current().ok()?.named_user_id
    }

    /// The contact once the server has confirmed it and settled every identify and reset.
    ///
    /// Waits for a channel if there is none.
    pub async fn settled(&self) -> Result<ContactInfo> {
        self.engine().contact_info().await
    }

    /// Ties the contact to `named_user`. Does nothing if it already is.
    ///
    /// Without a channel this returns at once and the change is sent once a channel exists. After
    /// a failure that may pass, it is tried again in the background. While the server asks to be
    /// left alone, that failure is returned at once.
    pub async fn identify(&self, named_user: &str) -> Result<()> {
        if named_user.trim().is_empty() {
            return Err(Error::Validation("a named user must not be blank".into()));
        }
        let engine = self.engine();
        let named_user = NamedUserId::from(named_user);
        let now_ms = engine.now_ms();
        let ttl = engine.core.config.named_user_ttl;
        engine
            .change_contact(|contact, seq| contact.queue_identify(named_user, seq, now_ms, ttl))
            .await
    }

    /// Leaves the contact and continues with a new anonymous one. After a failure it goes on as
    /// [`identify`](Self::identify) does.
    pub async fn reset(&self) -> Result<()> {
        let engine = self.engine();
        let has_channel = engine.state().channel.id.is_some();
        engine
            .change_contact(|contact, seq| {
                if has_channel || !contact.ops.is_empty() {
                    contact.queue_reset(seq);
                } else {
                    // The server has never heard of this contact.
                    contact.start_over();
                }
            })
            .await
    }

    /// Emits the contact each time its id or named user changes.
    pub fn changes(&self) -> EventStream<ContactInfo> {
        self.engine().contact_changes.subscribe()
    }

    /// Emits what was known about the previous contact when the server moved this installation
    /// to another one.
    pub fn conflicts(&self) -> EventStream<ContactConflict> {
        self.engine().conflicts.subscribe()
    }

    /// Bearer token for contact endpoints, refreshed when it is about to expire.
    pub async fn token(&self) -> Result<String> {
        let (_, token) = self.engine().contact_token().await?;
        Ok(token)
    }

    /// Drops `token` because a server rejected it.
    pub fn expire_token(&self, token: &str) {
        self.engine().expire_token(token);
    }

    pub fn edit_tags(&self) -> TagEditor {
        TagEditor::new(self.0.clone(), Target::Contact)
    }

    pub fn edit_attributes(&self) -> AttributeEditor {
        AttributeEditor::new(self.0.clone(), Target::Contact)
    }

    pub fn subscriptions(&self) -> ContactSubscriptions {
        ContactSubscriptions(self.clone())
    }

    /// Adds an existing channel to the contact.
    pub async fn associate_channel(
        &self,
        platform: ChannelPlatform,
        channel_id: &str,
    ) -> Result<()> {
        let channel_id = channel_id.to_owned();
        self.run(async move |engine: Arc<Engine>| {
            let contact = engine.contact_for_association().await?;
            engine.associate(&contact, platform, &channel_id).await
        })
        .await
    }

    /// Registers an email address and adds it to the contact. Returns its channel id.
    pub async fn register_email(&self, address: &str, options: EmailOptions) -> Result<String> {
        let address = address.to_owned();
        self.run(async move |engine: Arc<Engine>| engine.register_email(&address, options).await)
            .await
    }

    /// Registers a phone number and adds it to the contact. Returns its channel id.
    ///
    /// `sender` is the number the app sends from, as configured with Airship.
    pub async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String> {
        let (msisdn, sender) = (msisdn.to_owned(), sender.to_owned());
        self.run(async move |engine: Arc<Engine>| engine.register_sms(&msisdn, &sender).await)
            .await
    }

    /// Registers an address on an open platform and adds it to the contact. Returns its channel
    /// id.
    pub async fn register_open(
        &self,
        address: &str,
        platform_name: &str,
        identifiers: BTreeMap<String, String>,
    ) -> Result<String> {
        let (address, platform_name) = (address.to_owned(), platform_name.to_owned());
        self.run(async move |engine: Arc<Engine>| {
            engine
                .register_open(&address, &platform_name, identifiers)
                .await
        })
        .await
    }

    /// The email addresses and phone numbers of the contact.
    ///
    /// Asks the server each time. What was registered or removed here is taken into account
    /// although the server may take some minutes to do so.
    pub async fn channels(&self) -> Result<Vec<ContactChannel>> {
        self.run(async move |engine: Arc<Engine>| engine.contact_channels().await)
            .await
    }

    /// Sends the message again that asks the person to confirm an email address or phone number.
    pub async fn resend_opt_in(&self, platform: ChannelPlatform, channel_id: &str) -> Result<()> {
        let channel_id = channel_id.to_owned();
        self.run(async move |engine: Arc<Engine>| engine.resend_opt_in(platform, &channel_id).await)
            .await
    }

    /// Opts a channel out and takes it from the contact. Fails with
    /// [`Error::MissingChannel`] before this installation has a channel of its own.
    pub async fn disassociate_channel(
        &self,
        platform: ChannelPlatform,
        channel_id: &str,
    ) -> Result<()> {
        let channel_id = channel_id.to_owned();
        self.run(async move |engine: Arc<Engine>| engine.disassociate(platform, &channel_id).await)
            .await
    }

    /// Asks Airship whether `msisdn` is a phone number that messages can be sent to.
    pub async fn validate_sms(&self, msisdn: &str, sender: SmsSender) -> Result<SmsValidation> {
        let msisdn = msisdn.to_owned();
        self.run(async move |engine: Arc<Engine>| engine.validate_sms(&msisdn, sender).await)
            .await
    }
}

/// The subscription lists of the contact, per kind of channel.
#[derive(Clone)]
pub struct ContactSubscriptions(Contact);

impl ContactSubscriptions {
    pub fn edit(&self) -> ScopedSubscriptionListEditor {
        ScopedSubscriptionListEditor::new(self.0.0.clone())
    }

    /// The scopes in which the contact is subscribed, by list. Edits still to be sent are
    /// included.
    pub async fn list(&self) -> Result<BTreeMap<String, BTreeSet<Scope>>> {
        self.0
            .run(async move |engine: Arc<Engine>| engine.contact_lists().await)
            .await
    }
}

impl Engine {
    pub(crate) fn info(&self, state: &State) -> ContactInfo {
        state
            .contact
            .info(self.now_ms(), self.core.config.named_user_ttl)
    }

    /// Fails at once while the contact lane pauses after a failure. Asking often must not make it
    /// send more often.
    pub(crate) async fn contact_info(&self) -> Result<ContactInfo> {
        self.core.privacy.require(Feature::Contacts)?;
        let settled = {
            let mut state = self.state();
            state.ensure_open()?;
            if state.contact.is_settled() {
                return Ok(self.info(&state));
            }
            if let Some(error) = &state.contact_failure {
                return Err(error.clone());
            }
            state.wait_for_contact(ContactWait::Settled)
        };
        self.notify();
        self.answer(settled).await?;
        Ok(self.info(&self.state()))
    }

    /// Like [`Self::contact_info`], but ends such a pause unless the server asked for it.
    pub(crate) async fn contact_info_now(&self) -> Result<ContactInfo> {
        let is_paused = {
            let mut state = self.state();
            self.held(Lane::Contact).is_none() && state.contact_failure.take().is_some()
        };
        if is_paused {
            self.notify_urgent();
        }
        self.contact_info().await
    }

    pub(crate) fn expire_token(&self, token: &str) {
        self.state().contact.settle(|contact| {
            contact.token.take_if(|current| current.value == token);
        });
    }

    /// The contact and a token for it.
    pub(crate) async fn contact_token(&self) -> Result<(ContactId, String)> {
        self.contact_info_now().await?;
        let refreshed = {
            let now_ms = self.now_ms();
            let mut state = self.state();
            state.ensure_open()?;
            if let Some(token) = state.contact.token.as_ref().filter(|t| t.is_fresh(now_ms)) {
                return Ok((state.contact.id.clone(), token.value.clone()));
            }
            if let Some(error) = self.held(Lane::Contact) {
                return Err(error);
            }
            state.token_wanted = true;
            state.wait_for_contact(ContactWait::Settled)
        };
        self.notify_urgent();
        self.answer(refreshed).await?;
        let state = self.state();
        match &state.contact.token {
            Some(token) => Ok((state.contact.id.clone(), token.value.clone())),
            None => Err(Error::InvalidResponse("the contact has no token".into())),
        }
    }

    /// Queues an identify or reset and waits for the server's answer if there is a channel and
    /// the server did not ask to be left alone.
    async fn change_contact<R>(
        &self,
        change: impl FnOnce(&mut ContactRecord, u64) -> R,
    ) -> Result<()> {
        let answer = {
            let mut state = self.state();
            self.core.privacy.require(Feature::Contacts)?;
            state.ensure_open()?;
            let seq = state.next_seq();
            state.contact.update(|contact| change(contact, seq))?;
            let pending = state.contact.pending_identity();
            match self.held(Lane::Contact) {
                Some(error) if pending.is_some() => {
                    drop(state);
                    self.notify();
                    return Err(error);
                }
                Some(_) => {}
                None => state.contact_failure = None,
            }
            pending
                .filter(|_| state.channel.id.is_some())
                .map(|seq| state.wait_for_contact(ContactWait::Operation(seq)))
        };
        self.notify_urgent();
        match answer {
            Some(answer) => self.answer(answer).await,
            None => Ok(()),
        }
    }

    /// Waiters are dropped unanswered when contacts are turned off or the SDK stops.
    async fn answer(&self, answer: oneshot::Receiver<Result<()>>) -> Result<()> {
        match answer.await {
            Ok(outcome) => outcome,
            Err(_) => {
                self.state().ensure_open()?;
                Err(Error::FeatureDisabled(Feature::Contacts))
            }
        }
    }
}
