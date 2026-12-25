//! Push opt-in, notifications and clicks.

mod click;

use std::{sync::Arc, time::Duration};

use airship_channel::Channel;
use airship_core::{
    CoreContext, Emitter, Error, EventStream, Feature, Permission, PermissionStatus, Result,
    runtime::TaskGuard,
};
use airship_push::{ConnectionState, PushManager, PushMessage, PushSubscription};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};

pub(crate) use click::Clicks;

/// Web Push for this installation.
///
/// The app shows the notifications: follow [`events`](Self::events), and report clicks with
/// [`notification_clicked`](Self::notification_clicked) and
/// [`notification_button_clicked`](Self::notification_button_clicked).
#[derive(Clone)]
pub struct Push(Arc<Inner>);

/// What the app has to do with its notifications.
#[derive(Debug, Clone, PartialEq)]
pub enum PushEvent {
    /// Show a notification. One with the same [`tag`](PushMessage::tag) is replaced.
    Show(Arc<PushMessage>),
    /// Take a notification down. It was clicked, or it expired.
    Close {
        /// The [`PushMessage::push_id`] of the notification.
        push_id: String,
    },
}

/// What [`Push::notification_permission`] answers. The values of a browser's permission state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPermission {
    Granted,
    Denied,
    /// The user has not decided. [`Push::register`] asks.
    Prompt,
}

struct Inner {
    core: CoreContext,
    channel: Channel,
    /// `None` without a push service to connect to.
    manager: Option<PushManager>,
    clicks: Clicks,
    events: Emitter<PushEvent>,
    /// Open since the start, so that no message is missed. Taken by the task that reads it.
    messages: Mutex<Option<EventStream<PushMessage>>>,
    on_screen: Mutex<Vec<OnScreen>>,
    /// What the channel was last registered with. Held while registering.
    registered: tokio::sync::Mutex<Option<PushSubscription>>,
    check_again: Notify,
}

/// A notification the app was told to show.
struct OnScreen {
    push_id: String,
    tag: Option<String>,
    expires_at_ms: Option<i64>,
}

impl Push {
    pub(crate) fn new(
        core: CoreContext,
        channel: Channel,
        manager: Option<PushManager>,
        clicks: Clicks,
    ) -> Self {
        Self(Arc::new(Inner {
            messages: Mutex::new(manager.as_ref().map(PushManager::messages)),
            core,
            channel,
            manager,
            clicks,
            events: Emitter::default(),
            on_screen: Mutex::default(),
            registered: tokio::sync::Mutex::default(),
            check_again: Notify::new(),
        }))
    }

    /// Whether this installation can receive pushes: the SDK was given a push service, which
    /// stands in for the one a browser brings, and the project's VAPID key.
    pub fn is_supported(&self) -> bool {
        self.0.manager.is_some() && self.0.core.config.vapid_public_key.is_some()
    }

    /// Asks for permission if the app has a delegate for it, connects, and opts the channel in.
    pub async fn register(&self) -> Result<()> {
        let this = self.clone();
        let register = async move {
            let manager = this.manager()?;
            this.0.core.privacy.require(Feature::Push)?;
            let subscription = manager.opt_in().await?;
            let mut registered = this.0.registered.lock().await;
            if !manager.is_opted_in() {
                // An opt-out came in meanwhile.
                return Err(Error::UserDeniedPermission);
            }
            this.opt_channel_in(&mut registered, subscription).await
        };
        self.0.core.runtime.run(register).await
    }

    /// Ends push until the next [`register`](Self::register). The choice is stored before this
    /// returns the future, which waits until the server and the push service know.
    ///
    /// An error says why they do not know yet. The opt-out stands all the same and reaches them
    /// later.
    pub fn opt_out(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let transport = self.0.manager.as_ref().map(PushManager::opt_out);
        let this = self.clone();
        self.0.core.runtime.run(async move {
            let channel = {
                let mut registered = this.0.registered.lock().await;
                *registered = None;
                this.0.channel.opt_out().await
            };
            let transport = match transport {
                Some(dropped) => dropped.await,
                None => Ok(()),
            };
            channel.and(transport)
        })
    }

    /// False while the push feature is disabled.
    pub fn is_opted_in(&self) -> bool {
        // The channel hears of an opt-out a moment later.
        self.0.channel.is_opted_in() && !self.has_opted_out()
    }

    /// Whether the user opted in once and has opted out since. False for one who never chose.
    pub fn has_opted_out(&self) -> bool {
        let manager = self.0.manager.as_ref();
        manager.is_some_and(PushManager::has_opted_out)
    }

    /// Emits the new value each time [`is_opted_in`](Self::is_opted_in) changes.
    pub fn opt_in_changes(&self) -> EventStream<bool> {
        self.0.channel.opt_in_changes()
    }

    /// `NotSupported` when the app has no delegate for the permission. Push needs none then.
    pub async fn permission(&self) -> PermissionStatus {
        let permissions = self.0.core.permissions.clone();
        let check = async move { Ok(permissions.check(&Permission::DisplayNotifications).await) };
        let status = self.0.core.runtime.run(check).await;
        status.unwrap_or(PermissionStatus::NotSupported)
    }

    /// The permission to show notifications, told the way a browser tells it.
    ///
    /// `None` where the host has no such permission to report: no delegate is set for
    /// [`Permission::DisplayNotifications`], or the delegate says `NotSupported`. Push needs no
    /// permission then.
    pub async fn notification_permission(&self) -> Option<NotificationPermission> {
        match self.permission().await {
            PermissionStatus::Granted => Some(NotificationPermission::Granted),
            PermissionStatus::Denied => Some(NotificationPermission::Denied),
            PermissionStatus::NotDetermined => Some(NotificationPermission::Prompt),
            PermissionStatus::NotSupported => None,
        }
    }

    /// Notifications to show and to close. Silent and expired pushes never get here.
    pub fn events(&self) -> EventStream<PushEvent> {
        self.0.events.subscribe()
    }

    /// Every push as it arrives, silent and expired ones included.
    pub fn messages(&self) -> EventStream<PushMessage> {
        let messages = self.0.manager.as_ref().map(PushManager::messages);
        messages.unwrap_or_else(|| Emitter::default().subscribe())
    }

    /// `None` when push is not supported.
    pub fn connection(&self) -> Option<watch::Receiver<ConnectionState>> {
        self.0.manager.as_ref().map(PushManager::connection)
    }

    /// Call when the user clicked the body of a notification, before
    /// [`Airship::foreground`](crate::Airship::foreground) if the click brought the app forward.
    ///
    /// Applies the push's tag and list changes, reports the click, tracks its custom event, shows
    /// its scene and opens its URL. The work goes on if the future is dropped. When the push
    /// names no URL ([`OpenTarget::App`](airship_push::OpenTarget::App)), bring your window
    /// forward.
    pub fn notification_clicked(
        &self,
        push: &PushMessage,
    ) -> impl Future<Output = ()> + Send + use<> {
        self.close(&push.push_id);
        self.0.clicks.handle(push, None, &push.actions)
    }

    /// Like [`notification_clicked`](Self::notification_clicked), for one of its buttons.
    pub fn notification_button_clicked(
        &self,
        push: &PushMessage,
        button_id: &str,
    ) -> impl Future<Output = ()> + Send + use<> {
        self.close(&push.push_id);
        let button = push.button(button_id);
        if button.is_none() {
            tracing::warn!(button_id, "a clicked button is not part of the push");
        }
        let actions = button.map(|it| it.actions.clone()).unwrap_or_default();
        self.0.clicks.handle(push, Some(button_id), &actions)
    }

    /// Call when a notification went away without a click.
    pub fn notification_dismissed(&self, push: &PushMessage) {
        self.0
            .on_screen
            .lock()
            .retain(|shown| shown.push_id != push.push_id);
    }

    /// Looks at the permission again, which the user may have changed meanwhile.
    pub(crate) fn check_again(&self) {
        self.0.check_again.notify_one();
    }

    /// Leaves the pushes that arrive from now on to the next run.
    pub(crate) fn stop_receiving(&self) {
        if let Some(manager) = &self.0.manager {
            manager.close();
        }
    }

    /// The tasks behind the promises above. They stop when the guards are dropped.
    pub(crate) fn start(&self) -> Vec<TaskGuard> {
        let runtime = &self.0.core.runtime;
        let messages = self.0.messages.lock().take();
        let (Some(manager), Some(messages)) = (self.0.manager.clone(), messages) else {
            return Vec::new();
        };
        vec![
            runtime.spawn(self.clone().show_notifications(messages)),
            runtime.spawn(self.clone().keep_registered(manager)),
            runtime.spawn(self.clone().register_when_allowed()),
        ]
    }

    fn manager(&self) -> Result<&PushManager> {
        self.0.manager.as_ref().ok_or_else(|| {
            Error::InvalidConfiguration("push needs a push server or transport".into())
        })
    }

    /// The channel's push address follows the subscription, and its opt-in the permission.
    async fn keep_registered(self, manager: PushManager) {
        let mut subscription = manager.subscription();
        loop {
            if let Err(error) = self.reconcile(&manager).await {
                tracing::warn!(%error, "the channel's push registration is not up to date");
            }
            tokio::select! {
                changed = subscription.changed() => if changed.is_err() { return },
                () = self.0.check_again.notified() => {}
            }
        }
    }

    async fn reconcile(&self, manager: &PushManager) -> Result<()> {
        let is_push_enabled = self.0.core.privacy.is_enabled(Feature::Push);
        if !is_push_enabled {
            // The channel reports itself opted out while the feature is off.
            return Ok(());
        }
        let permissions = &self.0.core.permissions;
        let status = permissions.check(&Permission::DisplayNotifications).await;
        let mut registered = self.0.registered.lock().await;
        if manager.is_opted_in() && allows_notifications(status) {
            let subscription = manager.subscription().borrow().clone();
            return match subscription {
                Some(subscription) => self.opt_channel_in(&mut registered, subscription).await,
                None => Ok(()),
            };
        }
        *registered = None;
        if self.0.channel.is_opted_in() {
            return self.0.channel.opt_out().await;
        }
        Ok(())
    }

    async fn opt_channel_in(
        &self,
        registered: &mut Option<PushSubscription>,
        subscription: PushSubscription,
    ) -> Result<()> {
        if registered.as_ref() == Some(&subscription) && self.0.channel.is_opted_in() {
            return Ok(());
        }
        let PushSubscription {
            endpoint,
            p256dh,
            auth,
        } = subscription.clone();
        self.0
            .channel
            .opt_in(airship_channel::PushSubscription {
                endpoint,
                p256dh,
                auth,
            })
            .await?;
        *registered = Some(subscription);
        Ok(())
    }

    /// An action or the app may ask for the permission and want push once it is granted.
    async fn register_when_allowed(self) {
        let mut requests = self.0.core.permissions.requests();
        while let Some(change) = requests.recv().await {
            if change.permission != Permission::DisplayNotifications {
                continue;
            }
            if change.enable_usage_on_grant
                && allows_notifications(change.status)
                && let Err(error) = self.register().await
            {
                tracing::warn!(%error, "push was allowed but could not be set up");
            }
            self.check_again();
        }
    }

    async fn show_notifications(self, mut messages: EventStream<PushMessage>) {
        let clock = self.0.core.clock.clone();
        let mut features = self.0.core.privacy.changes();
        loop {
            let next_expiry_ms = self.close_expired();
            let expiry = async {
                match next_expiry_ms {
                    Some(at_ms) => {
                        let wait_ms = (at_ms - clock.now_ms()).max(0) as u64;
                        // A push has expired once its time has passed.
                        clock.sleep(Duration::from_millis(wait_ms + 1)).await;
                    }
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                message = messages.recv() => match message {
                    Some(message) => self.show(message),
                    None => return,
                },
                enabled = features.recv() => match enabled {
                    Some(enabled) if !enabled.contains(&Feature::Push) => self.close_all(),
                    Some(_) => {}
                    None => return,
                },
                () = expiry => {}
            }
        }
    }

    fn show(&self, push: PushMessage) {
        let is_enabled = self.0.core.privacy.is_enabled(Feature::Push);
        if !is_enabled || push.is_silent() || push.is_expired(self.0.core.clock.now_ms()) {
            return;
        }
        let mut on_screen = self.0.on_screen.lock();
        on_screen.retain(|shown| {
            shown.push_id != push.push_id && (push.tag.is_none() || shown.tag != push.tag)
        });
        on_screen.push(OnScreen {
            push_id: push.push_id.clone(),
            tag: push.tag.clone(),
            expires_at_ms: push.expires_at_ms,
        });
        drop(on_screen);
        self.0.events.emit(PushEvent::Show(Arc::new(push)));
    }

    /// Returns when the next notification expires.
    fn close_expired(&self) -> Option<i64> {
        let now_ms = self.0.core.clock.now_ms();
        let mut on_screen = self.0.on_screen.lock();
        let is_expired = |shown: &OnScreen| shown.expires_at_ms.is_some_and(|at| at < now_ms);
        let expired: Vec<_> = on_screen
            .extract_if(.., |shown| is_expired(shown))
            .collect();
        let next = on_screen.iter().filter_map(|it| it.expires_at_ms).min();
        drop(on_screen);
        for OnScreen { push_id, .. } in expired {
            self.0.events.emit(PushEvent::Close { push_id });
        }
        next
    }

    fn close_all(&self) {
        let shown = std::mem::take(&mut *self.0.on_screen.lock());
        for OnScreen { push_id, .. } in shown {
            self.0.events.emit(PushEvent::Close { push_id });
        }
    }

    fn close(&self, push_id: &str) {
        self.0
            .on_screen
            .lock()
            .retain(|shown| shown.push_id != push_id);
        let push_id = push_id.to_owned();
        self.0.events.emit(PushEvent::Close { push_id });
    }
}

/// Without a delegate the platform is taken to need no permission.
fn allows_notifications(status: PermissionStatus) -> bool {
    matches!(
        status,
        PermissionStatus::Granted | PermissionStatus::NotSupported
    )
}
