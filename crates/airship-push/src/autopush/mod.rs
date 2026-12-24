mod socket;
mod state;
mod wire;
mod worker;

use std::sync::Arc;

use airship_core::{CoreContext, Emitter, Error, EventStream, Result, runtime::TaskGuard};
use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot, watch};
use url::{Host, Url};

use crate::transport::{ConnectionState, PushSubscription, PushTransport, RawPush};
use worker::{Command, Worker};

/// Receives pushes over the autopush WebSocket protocol, the one Firefox uses.
///
/// There is no default server, because someone has to run it:
///
/// - `autopush-rs`, Mozilla's server, is open source and can be self-hosted. This is the safe
///   choice.
/// - Mozilla also runs a production instance for its own products. Whether another app may use it
///   is a question about Mozilla's terms. Settle that with Mozilla before pointing a shipped app
///   there.
///
/// Airship must be able to reach the endpoints the server hands out.
///
/// While subscribed, the transport keeps one connection open, reconnects with backoff, and
/// registers again when the server has forgotten this installation. The subscription, including
/// its private key, is kept in the SDK's storage.
///
/// The server repeats a message after a reconnect until it is passed to
/// [`acknowledge`](PushTransport::acknowledge), and holds stored ones back meanwhile.
/// [`PushManager`](crate::PushManager) does that by itself.
///
/// Clones share one connection. It closes when the last clone is dropped.
#[derive(Clone)]
pub struct AutopushTransport(Arc<Inner>);

struct Inner {
    commands: mpsc::UnboundedSender<Command>,
    outputs: Outputs,
    _worker: TaskGuard,
}

#[derive(Clone, Default)]
struct Outputs {
    messages: Emitter<RawPush>,
    subscription: watch::Sender<Option<PushSubscription>>,
    connection: watch::Sender<ConnectionState>,
}

impl AutopushTransport {
    /// `server` is a `wss` URL. Plain `ws` is accepted for a loopback address only.
    ///
    /// Connects on the first [`subscribe`](PushTransport::subscribe). Before that it connects only
    /// to tell the server about an unsubscribe that did not reach it in the last run.
    pub fn new(core: &CoreContext, server: Url) -> Result<Self> {
        let is_loopback = match server.host() {
            Some(Host::Domain(name)) => name == "localhost",
            Some(Host::Ipv4(address)) => address.is_loopback(),
            Some(Host::Ipv6(address)) => address.is_loopback(),
            None => false,
        };
        if !(server.scheme() == "wss" || server.scheme() == "ws" && is_loopback) {
            return Err(Error::InvalidConfiguration(format!(
                "the push server must be a wss URL, not {server}"
            )));
        }
        let outputs = Outputs::default();
        let (commands, received) = mpsc::unbounded_channel();
        let worker = Worker::new(core, server, received, outputs.clone())?;
        Ok(Self(Arc::new(Inner {
            commands,
            outputs,
            _worker: core.runtime.spawn(worker.run()),
        })))
    }

    async fn ask<T>(
        &self,
        command: impl FnOnce(oneshot::Sender<Result<T>>) -> Command,
    ) -> Result<T> {
        let (reply, answer) = oneshot::channel();
        self.0
            .commands
            .send(command(reply))
            .map_err(|_| Error::Shutdown)?;
        answer.await.unwrap_or(Err(Error::Shutdown))
    }
}

#[async_trait]
impl PushTransport for AutopushTransport {
    /// Fails when the server cannot be reached, but keeps trying in the background and publishes
    /// the result through [`subscription`](PushTransport::subscription). Call
    /// [`unsubscribe`](PushTransport::unsubscribe) to give up.
    async fn subscribe(&self, vapid_public_key: &str) -> Result<PushSubscription> {
        self.ask(|reply| Command::Subscribe {
            vapid_public_key: vapid_public_key.to_owned(),
            reply,
        })
        .await
    }

    /// Takes effect at once. The server is told as soon as it can be reached, in a later run if
    /// need be, and the connection is closed after that.
    async fn unsubscribe(&self) -> Result<()> {
        self.ask(|reply| Command::Unsubscribe { reply }).await
    }

    async fn disconnect(&self) {
        let _ = self.ask(|reply| Command::Disconnect { reply }).await;
    }

    fn messages(&self) -> EventStream<RawPush> {
        self.0.outputs.messages.subscribe()
    }

    fn subscription(&self) -> watch::Receiver<Option<PushSubscription>> {
        self.0.outputs.subscription.subscribe()
    }

    fn connection(&self) -> watch::Receiver<ConnectionState> {
        self.0.outputs.connection.subscribe()
    }

    fn acknowledge(&self, id: &str) {
        let _ = self.0.commands.send(Command::Acknowledge(id.to_owned()));
    }
}
