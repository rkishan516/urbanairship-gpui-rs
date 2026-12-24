//! Misbehaviour a test asked for.

use crate::reply::Reply;
use serde_json::{Value, json};
use std::time::Duration;

/// What to do with the next few valid requests to a path instead of answering normally.
#[derive(Clone, Debug)]
pub enum Action {
    /// Answer without touching any state.
    Respond { status: u16, body: Value },
    /// Do the work, then hold the answer back.
    Delay(Duration),
}

impl Action {
    pub fn fail(status: u16) -> Self {
        let body = json!({ "ok": false, "error": "scripted failure" });
        Self::Respond { status, body }
    }
}

#[derive(Default)]
pub struct Scripts(Vec<Script>);

struct Script {
    pattern: String,
    remaining: usize,
    action: Action,
}

/// The scripted part of one answer.
#[derive(Default)]
pub struct Scripted {
    pub reply: Option<Reply>,
    pub delay: Duration,
}

impl Scripts {
    pub fn add(&mut self, pattern: &str, times: usize, action: Action) {
        self.0.push(Script {
            pattern: pattern.into(),
            remaining: times,
            action,
        });
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Uses up the oldest matching response and the oldest matching delay.
    pub fn take(&mut self, path: &str) -> Scripted {
        let mut scripted = Scripted::default();
        for script in &mut self.0 {
            if script.remaining == 0 || !matches(&script.pattern, path) {
                continue;
            }
            match &script.action {
                Action::Respond { status, body } if scripted.reply.is_none() => {
                    scripted.reply = Some(Reply::json(*status, body));
                }
                Action::Delay(delay) if scripted.delay.is_zero() => scripted.delay = *delay,
                _ => continue,
            }
            script.remaining -= 1;
        }
        self.0.retain(|script| script.remaining > 0);
        scripted
    }
}

/// `*` stands for exactly one path segment.
pub fn matches(pattern: &str, path: &str) -> bool {
    let mut path = path.split('/');
    let all = pattern.split('/').all(|wanted| {
        path.next()
            .is_some_and(|got| wanted == "*" || wanted == got)
    });
    all && path.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_is_one_segment() {
        assert!(matches("/api/contacts/*", "/api/contacts/abc"));
        assert!(!matches("/api/contacts/*", "/api/contacts/identify/v2_web"));
        assert!(!matches("/api/contacts/*", "/api/contacts"));
    }

    #[test]
    fn responses_are_used_in_order_and_run_out() {
        let mut scripts = Scripts::default();
        scripts.add("/a", 1, Action::fail(500));
        scripts.add("/a", 1, Action::fail(429));
        let mut next = || scripts.take("/a").reply.map(|reply| reply.status);
        assert_eq!([next(), next(), next()], [Some(500), Some(429), None]);
    }
}
