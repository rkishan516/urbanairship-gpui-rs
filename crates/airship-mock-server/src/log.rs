//! What the server saw and what was wrong with it.

use serde::Serialize;
use serde_json::Value;
use std::fmt;

/// One request, or one autopush message with the method `WS`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LoggedRequest {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    /// Names are lowercase.
    pub headers: Vec<(String, String)>,
    /// The JSON body, or the raw text when it did not parse. Null when there was none.
    pub body: Value,
    /// The answer. Zero for an autopush message, which has no status of its own.
    pub status: u16,
    /// Why the request broke the protocol. Empty for a scripted failure or an expired token.
    pub violations: Vec<String>,
}

impl LoggedRequest {
    /// `name` is matched without regard to case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn query_value(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// A way in which a client broke the protocol.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Violation {
    pub method: String,
    pub path: String,
    pub status: u16,
    pub reason: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            method,
            path,
            status,
            reason,
        } = self;
        write!(f, "{method} {path} ({status}): {reason}")
    }
}
