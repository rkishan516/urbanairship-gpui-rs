//! Messages shown inside the app's own views rather than on top of them.

use std::{collections::HashMap, sync::Arc};

use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use tokio::sync::{mpsc, watch};

use crate::display::{DisplayOutcome, PreparedMessage};

/// A message waiting for, or shown in, the embedded view with the same id.
#[derive(Clone)]
pub struct EmbeddedMessage {
    pub message: PreparedMessage,
    was_in_view: bool,
    ticket: Ticket,
    calls: mpsc::UnboundedSender<EmbeddedCall>,
}

/// One execution of one schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ticket {
    pub schedule_id: String,
    pub run: u64,
}

#[derive(Debug)]
pub(crate) struct EmbeddedCall {
    pub ticket: Ticket,
    pub kind: EmbeddedCallKind,
}

#[derive(Debug)]
pub(crate) enum EmbeddedCallKind {
    Displayed,
    Dismissed(DisplayOutcome),
}

impl EmbeddedMessage {
    /// The message is in view. Reports the display and keeps the message first in line until
    /// it is dismissed.
    ///
    /// Each view that shows the message calls it once. Only the first display counts as an
    /// impression.
    pub fn displayed(&self) {
        self.message.reporter.displayed();
        self.call(EmbeddedCallKind::Displayed);
    }

    /// Like [`displayed`](Self::displayed), for a scene that keeps its own state. `layout` is
    /// the same as in [`InAppReporter::scene_reported`](crate::InAppReporter::scene_reported).
    pub fn scene_displayed(&self, layout: Map<String, Value>) {
        let reporter = &self.message.reporter;
        reporter.scene_reported("in_app_display", json!({}), layout);
        self.call(EmbeddedCallKind::Displayed);
    }

    /// The message is done. Not needed when only the view around it went away.
    pub fn dismiss(&self, outcome: DisplayOutcome) {
        self.call(EmbeddedCallKind::Dismissed(outcome));
    }

    fn call(&self, kind: EmbeddedCallKind) {
        let ticket = self.ticket.clone();
        let _ = self.calls.send(EmbeddedCall { ticket, kind });
    }
}

type Shelf = Arc<[EmbeddedMessage]>;

/// The embedded messages that may be shown now, by embedded id.
#[derive(Clone)]
pub(crate) struct EmbeddedBoard {
    shelves: Arc<Mutex<HashMap<String, watch::Sender<Shelf>>>>,
    calls: mpsc::UnboundedSender<EmbeddedCall>,
}

impl EmbeddedBoard {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<EmbeddedCall>) {
        let (calls, received) = mpsc::unbounded_channel();
        let board = Self {
            shelves: Arc::default(),
            calls,
        };
        (board, received)
    }

    /// The messages for one embedded view, the one to show first.
    pub fn watch(&self, embedded_id: &str) -> watch::Receiver<Shelf> {
        self.shelves
            .lock()
            .entry(embedded_id.to_owned())
            .or_insert_with(|| watch::channel(Shelf::from([])).0)
            .subscribe()
    }

    pub fn add(&self, embedded_id: &str, ticket: Ticket, message: PreparedMessage) {
        let message = EmbeddedMessage {
            message,
            was_in_view: false,
            ticket,
            calls: self.calls.clone(),
        };
        self.edit(embedded_id, |shelf| shelf.push(message));
    }

    /// Keeps a message that came into view ahead of better ones that arrive later.
    pub fn hold_in_view(&self, embedded_id: &str, ticket: &Ticket) {
        self.edit(embedded_id, |shelf| {
            for message in shelf {
                message.was_in_view |= message.ticket == *ticket;
            }
        });
    }

    pub fn remove(&self, embedded_id: &str, ticket: &Ticket) {
        self.edit(embedded_id, |shelf| {
            shelf.retain(|message| message.ticket != *ticket);
        });
    }

    fn edit(&self, embedded_id: &str, change: impl FnOnce(&mut Vec<EmbeddedMessage>)) {
        let mut shelves = self.shelves.lock();
        let shelf = shelves
            .entry(embedded_id.to_owned())
            .or_insert_with(|| watch::channel(Shelf::from([])).0);
        let mut messages = shelf.borrow().to_vec();
        change(&mut messages);
        messages.sort_by_key(|message| (!message.was_in_view, message.message.priority));
        shelf.send_replace(messages.into());
    }
}
