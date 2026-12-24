use std::{
    pin::Pin,
    task::{Context, Poll},
};

use futures::{Stream, StreamExt, stream::BoxStream};
use tokio::sync::{
    broadcast::{self, error::RecvError},
    watch,
};

const CAPACITY: usize = 256;

/// Multi-subscriber event source. Events sent while nobody listens are dropped.
pub struct Emitter<T> {
    sender: broadcast::Sender<T>,
}

impl<T> Clone for Emitter<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
        }
    }
}

impl<T: Clone + Send + 'static> Default for Emitter<T> {
    fn default() -> Self {
        Self {
            sender: broadcast::channel(CAPACITY).0,
        }
    }
}

impl<T: Clone + Send + 'static> Emitter<T> {
    pub fn emit(&self, event: T) {
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> EventStream<T> {
        let receiver = self.sender.subscribe();
        let stream = futures::stream::unfold(receiver, |mut receiver| async move {
            loop {
                match receiver.recv().await {
                    Ok(event) => return Some((event, receiver)),
                    Err(RecvError::Lagged(missed)) => {
                        tracing::warn!(missed, "event subscriber fell behind");
                    }
                    Err(RecvError::Closed) => return None,
                }
            }
        });
        EventStream {
            inner: stream.fuse().boxed(),
        }
    }
}

/// Can be polled from any executor, GPUI's included. Dropping it unsubscribes.
pub struct EventStream<T> {
    inner: BoxStream<'static, T>,
}

impl<T> EventStream<T> {
    pub async fn recv(&mut self) -> Option<T> {
        self.inner.next().await
    }
}

/// Starts with the current value. Leaves out one that was replaced before anybody took it.
impl<T: Clone + Send + Sync + 'static> From<watch::Receiver<T>> for EventStream<T> {
    fn from(mut values: watch::Receiver<T>) -> Self {
        values.mark_changed();
        let stream = futures::stream::unfold(values, |mut values| async move {
            values.changed().await.ok()?;
            let value = values.borrow_and_update().clone();
            Some((value, values))
        });
        Self {
            inner: stream.fuse().boxed(),
        }
    }
}

impl<T> Stream for EventStream<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.inner.poll_next_unpin(cx)
    }
}
