use std::{collections::VecDeque, sync::Arc};

use airship_core::{
    CoreContext, Emitter, Error, EventStream, Feature, Permission, PermissionStatus, Result,
    StorageExt, runtime::TaskGuard, seams::AppEvent,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, watch};

use crate::{
    backoff, base64url,
    message::PushMessage,
    transport::{ConnectionState, PushSubscription, PushTransport, RawPush},
};

const KEY: &str = "push.state";
/// Push services repeat a message soon after the first delivery, so a short memory is enough.
const REMEMBERED_IDS: usize = 200;
/// An uncompressed P-256 point.
const VAPID_KEY_BYTES: usize = 65;

/// Opts this installation in and out of push and emits the pushes it receives.
///
/// While the user is opted in, the manager stays connected from the moment it is created. It
/// goes offline while the `push` feature is off, but keeps the opt-in and the subscription, and
/// comes back when the feature does. A changed VAPID key replaces the subscription at the next
/// start.
///
/// The private key of the subscription lies in the SDK's storage as a plain file. Anyone who can
/// read the user's files can read the user's pushes with it. Opting out deletes it.
///
/// Clones share one state. Background work stops when the last clone is dropped.
#[derive(Clone)]
pub struct PushManager(Arc<Inner>);

struct Inner {
    shared: Arc<Shared>,
    _tasks: [TaskGuard; 2],
}

struct Shared {
    core: CoreContext,
    transport: Arc<dyn PushTransport>,
    messages: Emitter<PushMessage>,
    stored: Mutex<Stored>,
    opted_in: watch::Sender<bool>,
    /// Signals each opt-out to the opt-ins that began before it.
    opt_outs: watch::Sender<()>,
    /// Set for good when the app quits.
    closed: watch::Sender<bool>,
    /// Held while the subscription is being changed, so that opt in, opt out and the background
    /// task take turns.
    subscribing: Arc<AsyncMutex<()>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stored {
    opted_in: bool,
    /// Set by an opt-out after an opt-in, until the next opt-in.
    #[serde(default)]
    opted_out: bool,
    /// Ids of the latest pushes, oldest first.
    #[serde(default)]
    seen: VecDeque<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Online,
    Offline,
}

impl PushManager {
    pub fn new(core: &CoreContext, transport: Arc<dyn PushTransport>) -> Result<Self> {
        let stored: Stored = core.storage.read(KEY)?.unwrap_or_default();
        let subscribing = Arc::new(AsyncMutex::new(()));
        let first_turn = subscribing.clone().try_lock_owned().ok();
        let raw_pushes = transport.messages();
        let shared = Arc::new(Shared {
            core: core.clone(),
            transport,
            messages: Emitter::default(),
            opted_in: watch::Sender::new(stored.opted_in),
            opt_outs: watch::Sender::default(),
            closed: watch::Sender::default(),
            stored: Mutex::new(stored),
            subscribing,
        });
        let tasks = [
            core.runtime.spawn(shared.clone().receive(raw_pushes)),
            core.runtime
                .spawn(shared.clone().keep_connected(first_turn)),
        ];
        Ok(Self(Arc::new(Inner {
            shared,
            _tasks: tasks,
        })))
    }

    /// Asks for permission to show notifications if needed, then subscribes. Register the result
    /// with the channel.
    ///
    /// Without a permission delegate the platform is taken to need no permission.
    ///
    /// Fails with `DataCollectionDisabled` or `FeatureDisabled` when privacy forbids push,
    /// `InvalidConfiguration` without a usable VAPID key, `UserDeniedPermission` unless the user
    /// agrees, and with a retryable error when the push service cannot be reached. After a
    /// failure the user is as opted in as before. An [`opt_out`](Self::opt_out) in the meantime
    /// wins, and this fails with `UserDeniedPermission`.
    pub fn opt_in(&self) -> impl Future<Output = Result<PushSubscription>> + Send + use<> {
        let shared = self.0.shared.clone();
        let runtime = shared.core.runtime.clone();
        let opted_out = shared.opt_outs.subscribe();
        runtime.run(async move { shared.opt_in(opted_out).await })
    }

    /// Drops the subscription and its private key. Works offline and while push is disabled.
    ///
    /// The choice is stored before this returns the future.
    pub fn opt_out(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let shared = self.0.shared.clone();
        let runtime = shared.core.runtime.clone();
        let recorded = shared.record_opt_out();
        runtime.run(async move {
            recorded?;
            shared.drop_subscription().await
        })
    }

    /// Goes offline for good. A push that arrives from now on stays with the push service, which
    /// delivers it to the next run. No push is emitted once this returns.
    pub fn close(&self) {
        self.0.shared.closed.send_replace(true);
    }

    /// The user's choice. It stands while the `push` feature is off.
    pub fn is_opted_in(&self) -> bool {
        *self.0.shared.opted_in.borrow()
    }

    /// Whether the user opted in once and has opted out since. False for one who never chose.
    pub fn has_opted_out(&self) -> bool {
        self.0.shared.stored.lock().opted_out
    }

    /// The subscription in effect. Register each new value with the channel, because the push
    /// service may replace it at any time.
    ///
    /// Still set while the `push` feature is off. The channel must report itself opted out then.
    pub fn subscription(&self) -> watch::Receiver<Option<PushSubscription>> {
        self.0.shared.transport.subscription()
    }

    /// Emits each push once, silent ones included, even if the push service repeats it.
    ///
    /// A push that arrives while nobody listens is gone, so subscribe before opting in.
    pub fn messages(&self) -> EventStream<PushMessage> {
        self.0.shared.messages.subscribe()
    }

    pub fn connection(&self) -> watch::Receiver<ConnectionState> {
        self.0.shared.transport.connection()
    }
}

impl Shared {
    async fn opt_in(&self, mut opted_out: watch::Receiver<()>) -> Result<PushSubscription> {
        self.core.privacy.require(Feature::Push)?;
        if *self.closed.borrow() {
            return Err(Error::Shutdown);
        }
        let vapid_public_key = self.vapid_public_key()?;
        self.require_permission().await?;

        let _turn = self.subscribing.lock().await;
        let outcome = self.subscribe(vapid_public_key, &mut opted_out).await;
        if outcome.is_err()
            && !*self.opted_in.borrow()
            && let Err(error) = self.transport.unsubscribe().await
        {
            tracing::warn!(%error, "could not undo a failed push opt-in");
        }
        outcome
    }

    async fn subscribe(
        &self,
        vapid_public_key: &str,
        opted_out: &mut watch::Receiver<()>,
    ) -> Result<PushSubscription> {
        let subscription = tokio::select! {
            biased;
            _ = opted_out.changed() => return Err(Error::UserDeniedPermission),
            subscription = self.transport.subscribe(vapid_public_key) => subscription?,
        };
        // Privacy may have changed during the wait.
        self.core.privacy.require(Feature::Push)?;
        if *self.closed.borrow() {
            return Err(Error::Shutdown);
        }
        let mut stored = self.stored.lock();
        if opted_out.has_changed().unwrap_or(true) {
            return Err(Error::UserDeniedPermission);
        }
        self.set_opted_in(&mut stored, true)?;
        Ok(subscription)
    }

    /// Takes no turn, so that a subscribe that hangs cannot hold the choice back.
    fn record_opt_out(&self) -> Result<()> {
        let mut stored = self.stored.lock();
        self.set_opted_in(&mut stored, false)?;
        self.opt_outs.send_replace(());
        Ok(())
    }

    async fn drop_subscription(&self) -> Result<()> {
        let _turn = self.subscribing.lock().await;
        if *self.opted_in.borrow() {
            // A later opt-in was faster.
            return Ok(());
        }
        self.transport.unsubscribe().await
    }

    fn set_opted_in(&self, stored: &mut Stored, opted_in: bool) -> Result<()> {
        if stored.opted_in == opted_in {
            return Ok(());
        }
        let before = (stored.opted_in, stored.opted_out);
        (stored.opted_in, stored.opted_out) = (opted_in, !opted_in);
        if let Err(error) = self.core.storage.write(KEY, stored) {
            (stored.opted_in, stored.opted_out) = before;
            return Err(error);
        }
        self.opted_in.send_replace(opted_in);
        Ok(())
    }

    /// Returns false for a push that was seen before.
    fn remember(&self, id: String) -> bool {
        let mut stored = self.stored.lock();
        if stored.seen.contains(&id) {
            return false;
        }
        stored.seen.push_back(id);
        if stored.seen.len() > REMEMBERED_IDS {
            stored.seen.pop_front();
        }
        if let Err(error) = self.core.storage.write(KEY, &*stored) {
            tracing::warn!(%error, "a push may show up again after a restart");
        }
        true
    }

    fn vapid_public_key(&self) -> Result<&str> {
        let key = self.core.config.vapid_public_key.as_deref();
        key.filter(|key| base64url::decode(key).is_some_and(|key| key.len() == VAPID_KEY_BYTES))
            .ok_or_else(|| {
                Error::InvalidConfiguration("push needs a base64url VAPID public key".into())
            })
    }

    async fn require_permission(&self) -> Result<()> {
        let permission = Permission::DisplayNotifications;
        let mut status = self.core.permissions.check(&permission).await;
        if status == PermissionStatus::NotDetermined {
            status = self.core.permissions.request(permission, false).await;
        }
        match status {
            PermissionStatus::Granted | PermissionStatus::NotSupported => Ok(()),
            PermissionStatus::Denied | PermissionStatus::NotDetermined => {
                Err(Error::UserDeniedPermission)
            }
        }
    }

    /// Follows the opt-in and the privacy settings.
    async fn keep_connected(self: Arc<Self>, first_turn: Option<OwnedMutexGuard<()>>) {
        let mut privacy = self.core.privacy.changes();
        let mut opted_in = self.opted_in.subscribe();
        let mut closed = self.closed.subscribe();
        // Left behind if an opt-in was interrupted before it was recorded.
        if !*opted_in.borrow_and_update()
            && self.transport.subscription().borrow().is_some()
            && let Err(error) = self.transport.unsubscribe().await
        {
            tracing::warn!(%error, "could not drop an unused push subscription");
        }
        drop(first_turn);

        loop {
            let wanted = self.wanted();
            let act = async {
                match wanted {
                    Wanted::Online => self.stay_subscribed().await,
                    Wanted::Offline if *self.opted_in.borrow() || *self.closed.borrow() => {
                        self.transport.disconnect().await;
                    }
                    Wanted::Offline => {}
                }
                std::future::pending::<()>().await;
            };
            let change = async {
                while self.wanted() == wanted {
                    tokio::select! {
                        Some(_) = privacy.recv() => {}
                        Ok(()) = opted_in.changed() => {}
                        Ok(()) = closed.changed() => {}
                    }
                }
            };
            tokio::select! {
                () = act => {}
                () = change => {}
            }
        }
    }

    fn wanted(&self) -> Wanted {
        if self.may_receive() && !*self.closed.borrow() {
            Wanted::Online
        } else {
            Wanted::Offline
        }
    }

    fn may_receive(&self) -> bool {
        *self.opted_in.borrow() && self.core.privacy.is_enabled(Feature::Push)
    }

    /// Subscribes with the current VAPID key, however long that takes, and again whenever the push
    /// service takes the subscription away.
    async fn stay_subscribed(&self) {
        let mut subscription = self.transport.subscription();
        let mut failures = 0;
        loop {
            let attempt = async {
                let vapid_public_key = self.vapid_public_key()?;
                let _turn = self.subscribing.lock().await;
                match self.wanted() {
                    Wanted::Online => self.transport.subscribe(vapid_public_key).await.map(drop),
                    Wanted::Offline => Ok(()),
                }
            };
            match attempt.await {
                Ok(()) => {
                    failures = 0;
                    loop {
                        if subscription.changed().await.is_err() {
                            return;
                        }
                        if subscription.borrow_and_update().is_none() {
                            break;
                        }
                    }
                }
                // A refusal is final for one subscription, and the next attempt makes another.
                Err(error) if error.is_retryable() || error.is_client_error() => {
                    tracing::debug!(%error, "could not restore the push subscription yet");
                }
                Err(error) => {
                    tracing::warn!(%error, "could not restore the push subscription");
                    return;
                }
            }
            self.core.clock.sleep(backoff::delay(failures)).await;
            failures += 1;
        }
    }

    async fn receive(self: Arc<Self>, mut raw_pushes: EventStream<RawPush>) {
        while let Some(raw) = raw_pushes.recv().await {
            // Has `close` wait until this push is through.
            let closed = self.closed.borrow();
            if *closed {
                return;
            }
            let id = raw.id.clone();
            if self.may_receive() {
                self.accept(raw);
            }
            // Last, so that the push service repeats a push that a crash kept from the app.
            self.transport.acknowledge(&id);
        }
    }

    fn accept(&self, raw: RawPush) {
        let defaults = &self.core.config.notification_defaults;
        let message = raw
            .data
            .and_then(|data| serde_json::from_slice(&data).ok())
            .and_then(|payload| PushMessage::parse(payload, defaults));
        let Some(message) = message else {
            tracing::debug!("ignoring a push that is not from Airship");
            return;
        };
        // Recorded first: after a crash in between, a push is lost rather than shown twice.
        if !self.remember(raw.id) {
            tracing::debug!(message.push_id, "ignoring a repeated push");
            return;
        }
        self.core.app_events.emit(AppEvent::PushReceived {
            body: message.raw.clone(),
        });
        self.messages.emit(message);
    }
}
