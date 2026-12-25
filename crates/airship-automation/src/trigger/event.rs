use std::collections::BTreeMap;

use airship_core::seams::AppEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

/// Something triggers may count.
#[derive(Debug, Clone, PartialEq)]
pub enum TriggerEvent {
    Happened {
        /// Matches the type of a trigger.
        event_type: String,
        /// How far one match moves the count.
        amount: f64,
        /// What predicates test, and what a deferred request is told.
        body: Value,
    },
    State(SessionState),
}

/// What stays true for a while rather than happening once. A trigger on it fires at most once
/// for each value.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SessionState {
    /// Set while the app is in the foreground. The same again after a break of at most half an
    /// hour, also across a restart.
    pub session_id: Option<String>,
    /// The app version, when it differs from the one that ran last.
    pub new_version: Option<String>,
}

impl TriggerEvent {
    fn once(event_type: &str, body: Value) -> Self {
        Self::Happened {
            event_type: event_type.to_owned(),
            amount: 1.0,
            body,
        }
    }

    pub fn body(&self) -> &Value {
        match self {
            Self::Happened { body, .. } => body,
            Self::State(_) => &Value::Null,
        }
    }

    /// Whether it tells something about who uses the app, not just that the app started.
    pub fn is_personal(&self) -> bool {
        !self.body().is_null()
    }

    /// The schedule whose own message reported this event.
    pub fn reporting_schedule(&self) -> Option<&str> {
        match self {
            Self::Happened {
                event_type, body, ..
            } if event_type.starts_with("in_app_") => body.pointer("/id/message_id")?.as_str(),
            _ => None,
        }
    }
}

pub(crate) fn events_for(event: AppEvent) -> Vec<TriggerEvent> {
    let once = |event_type: &str, body| vec![TriggerEvent::once(event_type, body)];
    match event {
        AppEvent::AppInit => once("app_init", Value::Null),
        AppEvent::Foreground => once("foreground", Value::Null),
        AppEvent::Background => once("background", Value::Null),
        AppEvent::ScreenView { name: Some(name) } => once("screen", name.into()),
        AppEvent::CustomEvent { value, body, .. } => vec![
            TriggerEvent::once("custom_event_count", body.clone()),
            TriggerEvent::Happened {
                event_type: "custom_event_value".into(),
                amount: value.unwrap_or(1.0),
                body,
            },
        ],
        AppEvent::FeatureFlagInteraction { body } => once("feature_flag_interaction", body),
        AppEvent::InApp { event_type, body } => once(&event_type, body),
        _ => Vec::new(),
    }
}

pub(crate) fn url_event(url: &Url) -> TriggerEvent {
    let mut search_params = BTreeMap::<_, Vec<_>>::new();
    for (key, value) in url.query_pairs() {
        search_params
            .entry(key.into_owned())
            .or_default()
            .push(value.into_owned());
    }
    let prefixed = |prefix, part: Option<&str>| match part {
        Some(part) if !part.is_empty() => format!("{prefix}{part}"),
        _ => String::new(),
    };
    let hostname = url.host_str().unwrap_or_default();
    let port = url.port().map(|port| port.to_string()).unwrap_or_default();
    TriggerEvent::once(
        "url_match",
        json!({
            "source": url.as_str(),
            "search_params": search_params,
            "path_groups": {},
            "hash_groups": {},
            "hash": prefixed("#", url.fragment()),
            "host": prefixed("", Some(hostname)) + &prefixed(":", Some(&port)),
            "hostname": hostname,
            "origin": url.origin().ascii_serialization(),
            "pathname": url.path(),
            "port": port,
            "protocol": format!("{}:", url.scheme()),
            "search": prefixed("?", url.query()),
        }),
    )
}
