use std::{
    collections::{HashMap, HashSet},
    pin::pin,
    sync::Arc,
    time::Duration,
};

use airship_core::{Clock, CoreContext, Error, Result, Storage, StorageExt};
use futures::future::BoxFuture;
use tokio::sync::{mpsc, oneshot};
use url::Url;

use super::{
    Outputs,
    socket::Socket,
    state::State,
    wire::{
        AckCode, ClientMessage, Delivery, Notification, PING, Registered, ServerMessage,
        Unregistered,
    },
};
use crate::{
    backoff,
    transport::{ConnectionState, PushSubscription, RawPush},
};

const KEY: &str = "push.autopush";
/// The server hangs up on clients that ping more than about once a minute.
const PING_INTERVAL: Duration = Duration::from_secs(5 * 60);
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);
/// A connection that lasted this long proves the server healthy, so backoff starts over.
const STABLE_AFTER_MS: i64 = 60_000;
/// After this many server errors for one channel the server keeps it. Nothing listens to it, so
/// that does no harm.
const MOST_REFUSALS: u32 = 10;

pub(super) enum Command {
    Subscribe {
        vapid_public_key: String,
        reply: oneshot::Sender<Result<PushSubscription>>,
    },
    Unsubscribe {
        reply: oneshot::Sender<Result<()>>,
    },
    Disconnect {
        reply: oneshot::Sender<Result<()>>,
    },
    /// The message with this version was dealt with.
    Acknowledge(String),
}

/// Owns the connection. Commands change what is wanted, and the session brings the server in
/// line with it.
pub(super) struct Worker {
    server: Url,
    clock: Arc<dyn Clock>,
    storage: Arc<dyn Storage>,
    commands: mpsc::UnboundedReceiver<Command>,
    outputs: Outputs,
    state: State,
    may_connect: bool,
    waiting: Vec<oneshot::Sender<Result<PushSubscription>>>,
    /// Handed out on this connection and not dealt with yet.
    delivered: Vec<Delivery>,
    /// Dealt with, but the server does not know yet.
    accepted: Vec<Delivery>,
    /// Retired channels that the server failed to drop on this connection.
    refused: HashSet<String>,
    /// How often it failed in this run, by channel.
    refusals: HashMap<String, u32>,
}

impl Worker {
    pub(super) fn new(
        core: &CoreContext,
        server: Url,
        commands: mpsc::UnboundedReceiver<Command>,
        outputs: Outputs,
    ) -> Result<Self> {
        let state = core
            .storage
            .read::<State>(KEY)?
            .filter(|state| state.server == server.as_str())
            .unwrap_or_else(|| State::new(server.to_string()));
        outputs.subscription.send_replace(state.subscription());
        Ok(Self {
            server,
            clock: core.clock.clone(),
            storage: core.storage.clone(),
            commands,
            outputs,
            // Finishes an unsubscribe that the last run could not tell the server about.
            may_connect: state.registration.is_none(),
            state,
            waiting: Vec::new(),
            delivered: Vec::new(),
            accepted: Vec::new(),
            refused: HashSet::new(),
            refusals: HashMap::new(),
        })
    }

    pub(super) async fn run(mut self) {
        let mut failures = 0;
        loop {
            if !self.wants_connection() {
                failures = 0;
                match self.commands.recv().await {
                    Some(command) => self.apply(command),
                    None => return,
                }
                continue;
            }
            let started_ms = self.clock.now_ms();
            let outcome = self.session().await;
            self.set_connection(ConnectionState::Disconnected);
            if let Err(error) = outcome {
                tracing::debug!(%error, "lost the push connection");
                self.answer_waiting(Err(error));
                if self.clock.now_ms() - started_ms >= STABLE_AFTER_MS {
                    failures = 0;
                }
                self.back_off(failures).await;
                failures += 1;
            }
        }
    }

    fn wants_connection(&self) -> bool {
        self.may_connect && self.state.has_work()
    }

    /// Ends early when someone starts waiting for a subscription.
    async fn back_off(&mut self, failures: u32) {
        let mut pause = self.sleep(backoff::delay(failures));
        while self.wants_connection() && self.waiting.is_empty() {
            tokio::select! {
                () = &mut pause => return,
                Some(command) = self.commands.recv() => self.apply(command),
            }
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Subscribe {
                vapid_public_key,
                reply,
            } => {
                self.may_connect = true;
                if !self.state.is_for(&vapid_public_key) {
                    self.cancel_waiting();
                    self.state.register(&vapid_public_key);
                    if let Err(error) = self.save() {
                        let _ = reply.send(Err(error));
                        return;
                    }
                }
                match self.state.subscription() {
                    Some(subscription) if self.state.unconfirmed().is_none() => {
                        let _ = reply.send(Ok(subscription));
                    }
                    _ => self.waiting.push(reply),
                }
            }
            Command::Unsubscribe { reply } => {
                self.cancel_waiting();
                self.may_connect = true;
                self.state.retire();
                self.publish_subscription();
                let _ = reply.send(self.save());
            }
            Command::Disconnect { reply } => {
                self.may_connect = false;
                self.cancel_waiting();
                let _ = reply.send(Ok(()));
            }
            Command::Acknowledge(version) => {
                let mut delivered = self.delivered.iter();
                if let Some(index) = delivered.position(|delivery| delivery.version == version) {
                    self.accepted.push(self.delivered.remove(index));
                }
            }
        }
    }

    /// Runs one connection. Ends well only when the connection is no longer wanted.
    async fn session(&mut self) -> Result<()> {
        self.set_connection(ConnectionState::Connecting);
        // The server repeats what an earlier connection left unacknowledged.
        self.delivered.clear();
        self.accepted.clear();
        self.refused.clear();
        let opening = Socket::open(
            self.server.clone(),
            self.state.uaid.clone(),
            self.clock.clone(),
        );
        let Some((mut socket, hello)) = self.while_wanted(opening).await? else {
            return Ok(());
        };
        let uaid = match hello.uaid {
            Some(uaid) if hello.status == 200 => uaid,
            _ => {
                return Err(Error::Http {
                    status: hello.status,
                    body: "the push service refused the hello".into(),
                });
            }
        };
        self.state.adopt_uaid(uaid);
        self.save_or_warn();
        self.set_connection(ConnectionState::Connected);

        let mut unanswered = HashSet::new();
        let mut pinged = false;
        let mut timer = self.sleep(PING_INTERVAL);
        loop {
            for delivery in std::mem::take(&mut self.accepted) {
                let acknowledgement = ClientMessage::ack(&delivery, AckCode::Delivered);
                socket.send(&acknowledgement).await?;
            }
            if self.request_changes(&mut socket, &mut unanswered).await? {
                timer = self.sleep(REPLY_TIMEOUT);
            }
            if !self.wants_connection() {
                socket.close().await;
                return Ok(());
            }
            // A subscription in use is worth more than a dropped channel, so it keeps its
            // connection.
            if unanswered.is_empty()
                && !self.refused.is_empty()
                && self.state.registration.is_none()
            {
                return Err(Error::Network(
                    "the push service kept a dropped channel".into(),
                ));
            }
            tokio::select! {
                Some(command) = self.commands.recv() => self.apply(command),
                message = socket.receive() => {
                    self.handle(message?, &mut socket, &mut unanswered).await?;
                    pinged = false;
                    if unanswered.is_empty() {
                        timer = self.sleep(PING_INTERVAL);
                    }
                }
                () = &mut timer => {
                    if pinged || !unanswered.is_empty() {
                        return Err(Error::Timeout);
                    }
                    socket.send_text(PING.to_owned()).await?;
                    pinged = true;
                    timer = self.sleep(REPLY_TIMEOUT);
                }
            }
        }
    }

    /// Drives `step` while taking commands. `None` when they made the connection unwanted.
    async fn while_wanted<T>(
        &mut self,
        step: impl Future<Output = Result<T>>,
    ) -> Result<Option<T>> {
        let mut step = pin!(step);
        let mut timeout = self.sleep(REPLY_TIMEOUT);
        while self.wants_connection() {
            tokio::select! {
                result = &mut step => return result.map(Some),
                () = &mut timeout => return Err(Error::Timeout),
                Some(command) = self.commands.recv() => self.apply(command),
            }
        }
        Ok(None)
    }

    /// Asks the server for every change it has not been asked for on this connection. Returns
    /// whether there were any.
    async fn request_changes(
        &self,
        socket: &mut Socket,
        unanswered: &mut HashSet<String>,
    ) -> Result<bool> {
        let mut asked = false;
        for channel_id in &self.state.retired {
            if !self.refused.contains(channel_id) && unanswered.insert(channel_id.clone()) {
                socket.send(&ClientMessage::unregister(channel_id)).await?;
                asked = true;
            }
        }
        if let Some(registration) = self.state.unconfirmed()
            && unanswered.insert(registration.channel_id.clone())
        {
            let request = ClientMessage::Register {
                channel_id: &registration.channel_id,
                key: &registration.vapid_public_key,
            };
            socket.send(&request).await?;
            asked = true;
        }
        Ok(asked)
    }

    async fn handle(
        &mut self,
        message: ServerMessage,
        socket: &mut Socket,
        unanswered: &mut HashSet<String>,
    ) -> Result<()> {
        match message {
            ServerMessage::Register(reply) => {
                unanswered.remove(&reply.channel_id);
                self.registered(reply)
            }
            ServerMessage::Unregister(reply) => {
                unanswered.remove(&reply.channel_id);
                self.unregistered(&reply);
                Ok(())
            }
            ServerMessage::Notification(notification) => {
                match self.deliver(&notification) {
                    Ok(()) => {
                        self.delivered.push(notification.delivery);
                        Ok(())
                    }
                    // The server sends nothing more until each message is acknowledged, and
                    // repeats it after a reconnect. So an unreadable one is acknowledged too.
                    Err(code) => {
                        let acknowledgement = ClientMessage::ack(&notification.delivery, code);
                        socket.send(&acknowledgement).await
                    }
                }
            }
            ServerMessage::Hello(_) | ServerMessage::Other => Ok(()),
        }
    }

    fn registered(&mut self, reply: Registered) -> Result<()> {
        let is_awaited = self
            .state
            .unconfirmed()
            .is_some_and(|registration| registration.channel_id == reply.channel_id);
        if !is_awaited {
            return Ok(());
        }
        match (reply.status, reply.endpoint) {
            (200, Some(endpoint)) => {
                self.state.set_endpoint(endpoint);
                self.save_or_warn();
                self.publish_subscription();
                if let Some(subscription) = self.state.subscription() {
                    self.answer_waiting(Ok(subscription));
                }
                Ok(())
            }
            (200, None) => Err(Error::InvalidResponse(
                "the push service sent no endpoint".into(),
            )),
            (status, _) => {
                let error = Error::Http {
                    status,
                    body: "the push service refused the registration".into(),
                };
                if !error.is_client_error() {
                    return Err(error);
                }
                tracing::warn!(status, "the push service rejects this registration");
                self.state.registration = None;
                self.save_or_warn();
                self.publish_subscription();
                self.answer_waiting(Err(error));
                Ok(())
            }
        }
    }

    /// A channel that the server failed to drop is tried again on the next connection, unless a
    /// subscription is in use or it failed too often.
    fn unregistered(&mut self, reply: &Unregistered) {
        let channel_id = &reply.channel_id;
        if reply.status != 200 {
            tracing::warn!(reply.status, "the push service kept a dropped channel");
            let error = Error::Http {
                status: reply.status,
                body: String::new(),
            };
            if error.is_retryable() && self.state.registration.is_none() {
                let refusals = self.refusals.entry(channel_id.clone()).or_default();
                *refusals += 1;
                if *refusals < MOST_REFUSALS {
                    self.refused.insert(channel_id.clone());
                    return;
                }
            }
        }
        self.refusals.remove(channel_id);
        self.state.retired.retain(|id| id != channel_id);
        self.save_or_warn();
    }

    /// Fails with the code that tells the server why nobody will get the message.
    fn deliver(&self, notification: &Notification) -> Result<(), AckCode> {
        let Some(registration) = self
            .state
            .registration
            .as_ref()
            .filter(|registration| registration.channel_id == notification.delivery.channel_id)
        else {
            return Err(AckCode::NotDelivered);
        };
        let data = notification
            .encrypted()
            .and_then(|message| message.map(|m| registration.keys.decrypt(&m)).transpose());
        match data {
            Ok(data) => {
                self.outputs.messages.emit(RawPush {
                    id: notification.delivery.version.clone(),
                    data,
                });
                Ok(())
            }
            Err(error) => {
                tracing::warn!(%error, "dropping an undecryptable push");
                Err(AckCode::DecryptionFailed)
            }
        }
    }

    fn answer_waiting(&mut self, answer: Result<PushSubscription>) {
        for waiting in self.waiting.drain(..) {
            let _ = waiting.send(answer.clone());
        }
    }

    fn cancel_waiting(&mut self) {
        self.answer_waiting(Err(Error::Network(
            "the push subscription was cancelled".into(),
        )));
    }

    fn publish_subscription(&self) {
        self.outputs
            .subscription
            .send_replace(self.state.subscription());
    }

    fn set_connection(&self, state: ConnectionState) {
        self.outputs.connection.send_replace(state);
    }

    fn save(&self) -> Result<()> {
        self.storage.write(KEY, &self.state)
    }

    /// For changes the server made. They hold for this run even if they cannot be stored.
    fn save_or_warn(&self) {
        if let Err(error) = self.save() {
            tracing::warn!(%error, "could not store the push registration");
        }
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<'static, ()> {
        let clock = self.clock.clone();
        Box::pin(async move { clock.sleep(duration).await })
    }
}
