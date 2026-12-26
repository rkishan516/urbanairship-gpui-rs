use std::time::Duration;

use indexmap::IndexMap;
use serde_json::{Map, Value};

/// The state of the message, which all its state controllers share.
#[derive(Debug, Clone, Default)]
pub(super) struct Variables {
    lasting: Map<String, Value>,
    /// With the time at which each one goes away. A key is in one map only.
    temporary: IndexMap<String, (Value, Duration)>,
    /// It has the values of a controller, or something was set. No controller adds its own then.
    has_begun: bool,
}

/// The environment is read only and lives outside the variables.
const READ_ONLY: &str = "$environment";

impl Variables {
    pub fn has_begun(&self) -> bool {
        self.has_begun
    }

    pub fn begin(&mut self, initial: &Map<String, Value>) {
        self.lasting = initial.clone();
        self.lasting.shift_remove(READ_ONLY);
        self.has_begun = true;
    }

    pub fn set(&mut self, key: &str, value: Value, expires_at: Option<Duration>) {
        if key == READ_ONLY {
            return;
        }
        self.has_begun = true;
        self.temporary.shift_remove(key);
        self.lasting.shift_remove(key);
        if value.is_null() {
            return;
        }
        match expires_at {
            Some(at) => {
                self.temporary.insert(key.to_owned(), (value, at));
            }
            None => {
                self.lasting.insert(key.to_owned(), value);
            }
        }
    }

    pub fn clear(&mut self) {
        self.lasting.clear();
        self.temporary.clear();
    }

    pub fn expire(&mut self, now: Duration) {
        self.temporary.retain(|_, (_, at)| *at > now);
    }

    pub fn next_expiry(&self) -> Option<Duration> {
        self.temporary.values().map(|(_, at)| *at).min()
    }

    pub fn current(&self) -> Map<String, Value> {
        let mut all = self.lasting.clone();
        for (key, (value, _)) in &self.temporary {
            all.insert(key.clone(), value.clone());
        }
        all
    }
}
