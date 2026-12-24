//! Remote-data documents and their modification times.

use crate::time;
use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};

/// The payload list served to an app or to one contact.
#[derive(Clone)]
pub struct Document {
    payloads: Vec<Value>,
    modified: DateTime<Utc>,
}

impl Document {
    pub fn new(payloads: Vec<Value>) -> Self {
        Self {
            payloads,
            modified: time::now(),
        }
    }

    /// Replaces the whole list. Payloads are served exactly as given, valid or not.
    pub fn replace(&mut self, payloads: Vec<Value>) {
        self.payloads = payloads;
        self.touch();
    }

    /// Replaces the data of one payload type, or adds it.
    pub fn replace_payload(&mut self, kind: &str, data: Value) {
        self.touch();
        let timestamp = time::format_utc_seconds(self.modified);
        let payload = payload(kind, &timestamp, data);
        match self.payloads.iter_mut().find(|old| old["type"] == kind) {
            Some(old) => *old = payload,
            None => self.payloads.push(payload),
        }
    }

    /// HTTP dates have whole seconds, so two edits within one second must still look different.
    fn touch(&mut self) {
        self.modified = time::now().max(self.modified + TimeDelta::seconds(1));
    }

    pub fn last_modified(&self) -> String {
        time::http_date(self.modified)
    }

    pub fn is_newer_than(&self, date: DateTime<Utc>) -> bool {
        self.modified > date
    }

    pub fn body(&self) -> Value {
        json!({ "ok": true, "payloads": self.payloads })
    }
}

pub fn payload(kind: &str, timestamp: &str, data: Value) -> Value {
    json!({ "type": kind, "timestamp": timestamp, "data": data })
}
