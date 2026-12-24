//! Answers, before they become HTTP.

use serde_json::{Value, json};

#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(status: u16, body: &Value) -> Self {
        Self {
            status,
            headers: vec![("content-type", "application/json".into())],
            body: body.to_string().into_bytes(),
        }
    }

    pub fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn png(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type", "image/png".into())],
            body,
        }
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

/// A refused request, with every reason found.
#[derive(Debug)]
pub struct Rejection {
    pub status: u16,
    pub reasons: Vec<String>,
    /// False when a correct client can run into this too.
    pub is_violation: bool,
}

impl Rejection {
    pub fn violation(status: u16, reason: impl Into<String>) -> Self {
        Self::violations(status, vec![reason.into()])
    }

    pub fn violations(status: u16, reasons: Vec<String>) -> Self {
        Self {
            status,
            reasons,
            is_violation: true,
        }
    }

    pub fn expected(status: u16, reason: impl Into<String>) -> Self {
        Self {
            is_violation: false,
            ..Self::violation(status, reason)
        }
    }

    /// A body that passed its schema but does not fit the type it is applied as.
    pub fn undecodable(error: serde_json::Error) -> Self {
        Self::violation(400, format!("body: {error}"))
    }

    pub fn reply(&self) -> Reply {
        let body = json!({
            "ok": false,
            "error": self.reasons.join("; "),
            "details": self.reasons,
        });
        Reply::json(self.status, &body)
    }
}
