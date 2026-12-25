//! Shared state and durable documents.
//!
//! Work is written to storage before anything is sent, so a lane only ever looks at stored state
//! to decide what to do next.

use std::sync::Arc;

use airship_core::{
    ChannelId, CoreContext, Emitter, Error, Feature, FeatureSet, Permission, PermissionStatus,
    PrivacyObservation, Result, Storage, StorageExt,
    runtime::TaskGuard,
    seams::{AudienceOverrides, ContactInfo},
};
use parking_lot::{Mutex, MutexGuard};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::sync::{oneshot, watch};

use crate::{
    contact_channel_list::RecentChannels,
    contact_state::{ContactConflict, ContactRecord},
    edits::{AudienceEdits, DEVICE_GROUP, RecentEdits},
    lanes::{Flushes, Lane, Pauses, run_lane},
    lists::SubscriptionCache,
    registration::{ChannelRecord, Report},
};

const CHANNEL_KEY: &str = "channel.registration";
const CONTACT_KEY: &str = "channel.contact";
const LISTS_KEY: &str = "channel.subscriptions";

/// One stored document. Storage is written before the in-memory value changes.
pub(crate) struct Document<T> {
    key: &'static str,
    value: T,
    /// False for a new document, as nothing may be stored before the user consents.
    is_saved: bool,
    /// Storage refused the last write, so what it has is out of date.
    is_overdue: bool,
    storage: Arc<dyn Storage>,
}

impl<T: Clone + PartialEq + Serialize + DeserializeOwned> Document<T> {
    fn load(
        storage: &Arc<dyn Storage>,
        key: &'static str,
        initial: impl FnOnce() -> T,
    ) -> Result<Self> {
        let stored = storage.read(key)?;
        Ok(Self {
            key,
            is_saved: stored.is_some(),
            is_overdue: false,
            value: stored.unwrap_or_else(initial),
            storage: storage.clone(),
        })
    }

    /// Leaves the document as it was when storage fails.
    pub fn update<R>(&mut self, edit: impl FnOnce(&mut T) -> R) -> Result<R> {
        let mut next = self.value.clone();
        let result = edit(&mut next);
        if next != self.value {
            self.storage.write(self.key, &next)?;
            self.value = next;
            self.is_saved = true;
            self.is_overdue = false;
        }
        Ok(result)
    }

    /// Records something that already happened, so it counts even if storage fails.
    pub fn settle<R>(&mut self, edit: impl FnOnce(&mut T) -> R) -> R {
        let (result, saved) = self.enforce(edit);
        if let Err(error) = saved {
            tracing::error!(key = self.key, %error, "state was not saved");
        }
        result
    }

    /// Like [`Self::settle`], but returns the storage failure.
    fn enforce<R>(&mut self, edit: impl FnOnce(&mut T) -> R) -> (R, Result<()>) {
        let before = self.value.clone();
        let result = edit(&mut self.value);
        if self.value == before {
            return (result, Ok(()));
        }
        self.is_saved = false;
        (result, self.save())
    }

    /// Writes what storage does not have yet.
    fn save(&mut self) -> Result<()> {
        if !self.is_saved {
            self.is_overdue = true;
            self.storage.write(self.key, &self.value)?;
            self.is_saved = true;
            self.is_overdue = false;
        }
        Ok(())
    }

    fn save_overdue(&mut self) {
        if self.is_overdue && self.save().is_ok() {
            tracing::info!(key = self.key, "state was saved late");
        }
    }
}

impl<T> std::ops::Deref for Document<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

/// A stored operation. `seq` identifies it for as long as the process runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Queued<T> {
    pub seq: u64,
    pub op: T,
}

pub(crate) type Reply = oneshot::Sender<Result<()>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContactWait {
    /// The identify or reset with this sequence number was answered.
    Operation(u64),
    /// The contact is settled, with a token if one was wanted.
    Settled,
}

pub(crate) struct State {
    pub channel: Document<ChannelRecord>,
    pub contact: Document<ContactRecord>,
    pub subscriptions: Document<SubscriptionCache>,
    pub recent_channels: RecentChannels,
    /// The registration the server refused. It is not sent again until something changes.
    pub refused: Option<Report>,
    /// How often in a row the server answered a creation without creating a channel.
    pub unconfirmed_creations: u32,
    pub registration_waiters: Vec<Reply>,
    pub contact_waiters: Vec<(ContactWait, Reply)>,
    pub channel_edits_in_flight: Option<u64>,
    pub contact_edits_in_flight: Option<u64>,
    /// `None` until the app edits something in this process. Stored edits do not wait.
    pub last_edit_ms: Option<i64>,
    /// Why the last contact request failed. Present until the contact lane tries again.
    pub contact_failure: Option<Error>,
    /// Someone needs a fresh contact token. Set at start so a session begins with a resolve.
    pub token_wanted: bool,
    announced_opt_in: bool,
    announced_contact: ContactInfo,
    next_seq: u64,
    closed: bool,
}

impl State {
    pub fn next_seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    pub fn ensure_open(&self) -> Result<()> {
        if self.closed {
            Err(Error::Shutdown)
        } else {
            Ok(())
        }
    }

    /// Has the contact lane resolve the contact again.
    pub fn renew_contact_token(&mut self) {
        self.contact.settle(|contact| contact.token = None);
        self.token_wanted = true;
    }

    pub fn wait_for_contact(&mut self, wait: ContactWait) -> oneshot::Receiver<Result<()>> {
        let (reply, answer) = oneshot::channel();
        self.contact_waiters.retain(|(_, reply)| !reply.is_closed());
        self.contact_waiters.push((wait, reply));
        answer
    }

    fn queue_channel_edits(&mut self, edits: AudienceEdits) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let seq = self.next_seq();
        let in_flight = self.channel_edits_in_flight;
        self.channel.update(|channel| {
            channel.device_tags = edits.tags.apply_to(DEVICE_GROUP, &channel.device_tags);
            match channel.edits.last_mut() {
                Some(last) if Some(last.seq) != in_flight => last.op.merge(edits),
                _ => channel.edits.push(Queued { seq, op: edits }),
            }
        })
    }

    fn queue_contact_edits(&mut self, edits: AudienceEdits) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let seq = self.next_seq();
        let in_flight = self.contact_edits_in_flight;
        self.contact
            .update(|contact| contact.queue_edits(edits, seq, in_flight))
    }

    /// The channel lane does not get to these callers soon.
    pub fn answer_registration_waiters(&mut self, error: &Error) {
        for reply in self.registration_waiters.drain(..) {
            let _ = reply.send(Err(error.clone()));
        }
    }

    /// The contact lane pauses because of `error`.
    pub fn fail_contact(&mut self, error: Error) {
        self.contact_failure = Some(error.clone());
        self.answer_contact_waiters(|_| true, &Err(error));
    }

    pub fn answer_contact_waiters(
        &mut self,
        answers: impl Fn(ContactWait) -> bool,
        outcome: &Result<()>,
    ) {
        for (wait, reply) in std::mem::take(&mut self.contact_waiters) {
            if answers(wait) {
                let _ = reply.send(outcome.clone());
            } else {
                self.contact_waiters.push((wait, reply));
            }
        }
    }
}

pub(crate) struct Engine {
    pub core: CoreContext,
    state: Mutex<State>,
    pub changed: watch::Sender<u64>,
    /// Bumped to end a retry delay early, but not a pause that the server asked for.
    pub urgent: watch::Sender<u64>,
    /// Bumped to end either, for one lane each.
    pub insistent: [watch::Sender<u64>; 2],
    pub pauses: Pauses,
    pub flushes: Flushes,
    pub channel_id: watch::Sender<Option<ChannelId>>,
    pub created: Emitter<ChannelId>,
    pub opt_in_changes: Emitter<bool>,
    pub contact_changes: Emitter<ContactInfo>,
    pub conflicts: Emitter<ContactConflict>,
    /// Held while subscription lists are fetched, so concurrent callers share one request.
    pub list_fetch: tokio::sync::Mutex<()>,
}

/// Keeps the lanes running. They stop when the last public handle is dropped.
pub(crate) struct Owner {
    pub engine: Arc<Engine>,
    _privacy: PrivacyObservation,
    _tasks: [TaskGuard; 3],
}

impl Drop for Owner {
    fn drop(&mut self) {
        {
            let mut state = self.engine.state();
            state.closed = true;
            state.registration_waiters.clear();
            state.contact_waiters.clear();
        }
        self.engine.changed.send_modify(|n| *n += 1);
    }
}

impl Owner {
    pub fn start(core: CoreContext) -> Result<Arc<Self>> {
        let engine = Arc::new(Engine::load(core)?);
        let privacy = observe_privacy(&engine);
        engine.apply_privacy(&engine.core.privacy.chosen())?;
        let tasks = [
            engine
                .core
                .runtime
                .spawn(follow_environment(engine.clone())),
            engine
                .core
                .runtime
                .spawn(run_lane(engine.clone(), Lane::Channel)),
            engine
                .core
                .runtime
                .spawn(run_lane(engine.clone(), Lane::Contact)),
        ];
        Ok(Arc::new(Self {
            engine,
            _privacy: privacy,
            _tasks: tasks,
        }))
    }
}

impl Engine {
    fn load(core: CoreContext) -> Result<Self> {
        let now_ms = core.clock.now_ms();
        let channel = Document::load(&core.storage, CHANNEL_KEY, || {
            ChannelRecord::installed_at(now_ms)
        })?;
        let contact = Document::load(&core.storage, CONTACT_KEY, ContactRecord::provisional)?;
        let subscriptions = Document::load(&core.storage, LISTS_KEY, SubscriptionCache::default)?;
        let next_seq = channel
            .edits
            .iter()
            .map(|e| e.seq)
            .chain(contact.ops.iter().map(|op| op.seq))
            .max()
            .unwrap_or(0);
        let announced_contact = contact.info(now_ms, core.config.named_user_ttl);
        let channel_id = watch::Sender::new(channel.id.clone());
        let engine = Self {
            state: Mutex::new(State {
                channel,
                contact,
                subscriptions,
                recent_channels: RecentChannels::default(),
                refused: None,
                unconfirmed_creations: 0,
                registration_waiters: Vec::new(),
                contact_waiters: Vec::new(),
                channel_edits_in_flight: None,
                contact_edits_in_flight: None,
                last_edit_ms: None,
                contact_failure: None,
                token_wanted: true,
                announced_opt_in: false,
                announced_contact,
                next_seq,
                closed: false,
            }),
            core,
            changed: watch::Sender::new(0),
            urgent: watch::Sender::new(0),
            insistent: Default::default(),
            pauses: Pauses::default(),
            flushes: Flushes::default(),
            channel_id,
            created: Emitter::default(),
            opt_in_changes: Emitter::default(),
            contact_changes: Emitter::default(),
            conflicts: Emitter::default(),
            list_fetch: tokio::sync::Mutex::default(),
        };
        let opted_in = engine.is_opted_in(&engine.state());
        engine.state().announced_opt_in = opted_in;
        Ok(engine)
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock()
    }

    pub fn now_ms(&self) -> i64 {
        self.core.clock.now_ms()
    }

    pub fn is_opted_in(&self, state: &State) -> bool {
        state.channel.id.is_some()
            && state.channel.push.is_some()
            && self.core.privacy.is_enabled(Feature::Push)
    }

    /// Call after every state change, without holding the state lock.
    pub fn notify(&self) {
        let (opt_in, contact) = {
            let mut state = self.state();
            state.channel.save_overdue();
            state.contact.save_overdue();
            state.subscriptions.save_overdue();
            self.channel_id.send_if_modified(|known| {
                replace_if_new(known, state.channel.id.clone()).is_some()
            });
            let opted_in = self.is_opted_in(&state);
            let opt_in = replace_if_new(&mut state.announced_opt_in, opted_in);
            // A change made while contacts are off is announced once they are back on.
            let contact = self
                .core
                .privacy
                .is_enabled(Feature::Contacts)
                .then(|| self.info(&state))
                .and_then(|contact| replace_if_new(&mut state.announced_contact, contact));
            (opt_in, contact)
        };
        if let Some(opted_in) = opt_in {
            self.opt_in_changes.emit(opted_in);
        }
        if let Some(contact) = contact {
            self.contact_changes.emit(contact);
        }
        self.changed.send_modify(|n| *n += 1);
    }

    /// Like [`Self::notify`], and also ends a retry delay.
    pub fn notify_urgent(&self) {
        self.urgent.send_modify(|n| *n += 1);
        self.notify();
    }

    /// Like [`Self::notify_urgent`], but for `lane` only. Also ends a pause that the server
    /// asked for.
    pub fn notify_insistent(&self, lane: Lane) {
        self.insistent[lane as usize].send_modify(|n| *n += 1);
        self.notify();
    }

    /// Waits until `ready` returns something. Safe to cancel, and works on any executor.
    pub async fn wait_until<T>(
        &self,
        ready: impl Fn(&Self) -> Result<Option<T>> + Send,
    ) -> Result<T> {
        let mut changed = self.changed.subscribe();
        loop {
            self.state().ensure_open()?;
            if let Some(value) = ready(self)? {
                return Ok(value);
            }
            if changed.changed().await.is_err() {
                return Err(Error::Shutdown);
            }
        }
    }

    /// Tag and attribute edits that are queued or were accepted only lately, as far as the
    /// features in effect let them be used.
    pub fn audience_overrides(&self) -> AudienceOverrides {
        let now_ms = self.now_ms();
        let enabled = self.core.privacy.enabled();
        if !enabled.contains(&Feature::TagsAndAttributes) {
            return AudienceOverrides::default();
        }
        let state = self.state();
        let (channel, contact) = (&*state.channel, &*state.contact);
        let mut edits = AudienceEdits::default();
        let queued = channel.edits.iter().map(|queued| &queued.op);
        for recent in channel.recent.iter(now_ms).chain(queued) {
            edits.merge(recent.clone());
        }
        if enabled.contains(&Feature::Contacts) {
            let latest = contact.latest_id();
            if *latest == contact.id {
                for recent in contact.recent.iter(now_ms) {
                    edits.merge(recent.clone());
                }
            }
            edits.merge(contact.pending_edits(latest));
        }
        AudienceOverrides {
            tags: edits.tags.to_json(),
            attributes: edits.attributes.iter().map(|a| a.to_json()).collect(),
        }
    }

    /// Queues all of the edits, or none of them if one is not allowed or cannot be stored.
    pub fn queue_edits(
        &self,
        channel: Option<AudienceEdits>,
        contact: Option<AudienceEdits>,
    ) -> Result<()> {
        {
            // Privacy is checked under the lock, so a change is applied either before the check
            // or after the edits are queued.
            let mut state = self.state();
            if contact.is_some() {
                self.core.privacy.require(Feature::Contacts)?;
            }
            self.core.privacy.require(Feature::TagsAndAttributes)?;
            state.ensure_open()?;
            let before = state.channel.clone();
            state.queue_channel_edits(channel.unwrap_or_default())?;
            if let Err(error) = state.queue_contact_edits(contact.unwrap_or_default()) {
                state.channel.settle(|channel| *channel = before);
                return Err(error);
            }
            state.last_edit_ms = Some(self.now_ms());
        }
        self.notify();
        Ok(())
    }

    /// Forgets what the chosen features no longer allow. Running it again changes nothing.
    ///
    /// Everything is forgotten in memory even if some of it cannot be saved.
    fn apply_privacy(&self, chosen: &FeatureSet) -> Result<()> {
        let mut state = self.state();
        state.refused = None;
        let mut saved = Vec::new();
        if !chosen.contains(&Feature::TagsAndAttributes) {
            saved.push(state.channel.enforce(|channel| {
                // An edit on its way may still reach the server.
                let edits_device_tags =
                    |queued: &Queued<AudienceEdits>| queued.op.tags.0.contains_key(DEVICE_GROUP);
                channel.replace_tags |= channel.id.is_some()
                    && (!channel.device_tags.is_empty()
                        || channel.edits.iter().any(edits_device_tags));
                channel.device_tags.clear();
                channel.edits.clear();
                channel.recent = RecentEdits::default();
            }));
            saved.push(state.contact.enforce(ContactRecord::forget_edits));
            let forget_lists =
                |cache: &mut SubscriptionCache| *cache = SubscriptionCache::default();
            saved.push(state.subscriptions.enforce(forget_lists));
        }
        if chosen.contains(&Feature::Contacts) {
            saved.push(state.contact.enforce(ContactRecord::turn_on));
        } else {
            let channel_exists = state.channel.id.is_some();
            let seq = state.next_seq();
            let turn_off = |contact: &mut ContactRecord| {
                contact.turn_off(channel_exists, seq);
                if chosen.is_empty() {
                    contact.forget_earlier();
                }
            };
            saved.push(state.contact.enforce(turn_off));
            state.contact_waiters.clear();
        }
        let mut saved = saved.into_iter().try_for_each(|((), saved)| saved);
        if !chosen.is_empty() {
            saved = saved
                .and(state.channel.save())
                .and(state.contact.save())
                .and(state.subscriptions.save());
        }
        saved
    }

    /// A revoked permission ends the opt-in, as the platform no longer shows anything.
    async fn respect_permission(&self) {
        let permissions = &self.core.permissions;
        let status = permissions.check(&Permission::DisplayNotifications).await;
        if status == PermissionStatus::Denied {
            self.state().channel.settle(|channel| channel.push = None);
        }
    }
}

fn replace_if_new<T: Clone + PartialEq>(known: &mut T, now: T) -> Option<T> {
    let is_new = *known != now;
    *known = now;
    is_new.then(|| known.clone())
}

/// Applies each privacy change before the call that made it returns, so whatever is accepted
/// after a feature came back is kept.
fn observe_privacy(engine: &Arc<Engine>) -> PrivacyObservation {
    let observer = Arc::downgrade(engine);
    engine.core.privacy.observe(move |chosen| {
        let Some(engine) = observer.upgrade() else {
            return;
        };
        if let Err(error) = engine.apply_privacy(chosen) {
            tracing::error!(%error, "the privacy change was not saved");
        }
        // An opt-out must not wait for anything.
        engine.notify_insistent(Lane::Channel);
        engine.notify_insistent(Lane::Contact);
    })
}

/// Reacts to the user's locale and permission choices.
async fn follow_environment(engine: Arc<Engine>) {
    let mut locale = engine.core.locale.changes();
    let mut permissions = engine.core.permissions.requests();
    // A change may have arrived between loading and subscribing.
    engine.respect_permission().await;
    loop {
        engine.notify_urgent();
        tokio::select! {
            Some(_) = locale.recv() => {}
            Some(change) = permissions.recv() => {
                if change.permission == Permission::DisplayNotifications
                    && change.status == PermissionStatus::Denied
                {
                    engine.state().channel.settle(|channel| channel.push = None);
                }
            }
            else => return,
        }
    }
}
