//! Shapes of the reports, as documented in `docs/protocol/analytics.md`.

use airship_core::{
    ChannelId, Locale, PARITY_VERSION,
    clock::iso8601,
    seams::{AppEvent, MeteredUsage},
};
use serde_json::{Map, Value, json};

use crate::{
    custom_event::{self, predicate_body, reported_value},
    outbox::{Device, Record},
    screen::Visit,
    session::Session,
};

pub(crate) const ASSOCIATE_IDENTIFIERS: &str = "associate_identifiers";
pub(crate) const SCREEN_TRACKING: &str = "screen_tracking";
pub(crate) const FEATURE_FLAG_INTERACTION: &str = "feature_flag_interaction";

const UNSET_APP_VERSION: &str = "0.0.0";

fn user_agent() -> String {
    format!(
        "airship-gpui/{} ({}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// Milliseconds as text seconds with three decimals.
pub(crate) fn seconds(ms: i64) -> String {
    let ms = ms.max(0);
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

pub(crate) fn envelope(event_type: &str, id: &str, now_ms: i64, data: Map<String, Value>) -> Value {
    json!({
        "type": event_type,
        "event_id": id,
        "time": seconds(now_ms),
        "data": data,
    })
}

/// Adds what every report carries. Fields the reporter already set win.
pub(crate) fn add_common_fields(
    data: &mut Map<String, Value>,
    locale: &Locale,
    session: Option<Session>,
) {
    let mut set = |key: &str, value: Value| {
        data.entry(key).or_insert(value);
    };
    set("source", "urban-airship".into());
    if let Some(session) = session {
        set("session_id", session.id.into());
    }
    let mut fields = Map::new();
    fields.insert("language".into(), locale.language().into());
    if let Some(country) = locale.country() {
        fields.insert("country".into(), country.into());
    }
    set("locale", fields.into());
}

/// Adds `data.device` and returns the device the request headers should name.
///
/// In-app and feature flag reports may arrive with the device that saw the content, which is
/// not always the current one.
pub(crate) fn attribute_event(body: &mut Value, current: &Device) -> Device {
    if body["type"] == ASSOCIATE_IDENTIFIERS {
        return current.clone();
    }
    let Some(data) = body["data"].as_object_mut() else {
        return current.clone();
    };
    let recorded: Device = data
        .get("device")
        .and_then(|device| serde_json::from_value(device.clone()).ok())
        .unwrap_or_default();
    if recorded.channel_id.is_some() {
        return recorded;
    }
    let mut device = current.clone();
    // Recorded before there was a channel, perhaps under an earlier contact.
    if device.contact_id.is_some() && recorded.contact_id.is_some() {
        device.contact_id = recorded.contact_id;
    }
    data.insert("device".into(), json!(device));
    device
}

pub(crate) fn screen_visit(visit: &Visit) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("screen".into(), visit.name.clone().into());
    data.insert("entered_time".into(), seconds(visit.entered_ms).into());
    data.insert("exited_time".into(), seconds(visit.exited_ms).into());
    data.insert(
        "duration".into(),
        seconds(visit.exited_ms - visit.entered_ms).into(),
    );
    data
}

/// The channel description in `/api/web-events` reports. The channel id is added when known.
pub(crate) fn channel_block(locale: &Locale, opt_in: bool, app_version: &str) -> Value {
    let mut channel = json!({
        "timezone": iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned()),
        "locale_country": locale.country().unwrap_or_default(),
        "locale_language": locale.language(),
        "device_type": "web",
        "opt_in": opt_in,
        "web": {
            "user_agent_string": user_agent(),
            "browser_name": "unknown",
            "browser_version": concat!("unknown-", env!("CARGO_PKG_VERSION")),
            "browser_type": "desktop",
            "web_sdk_version": PARITY_VERSION,
        },
    });
    if app_version != UNSET_APP_VERSION {
        channel["app_version"] = app_version.into();
    }
    channel
}

pub(crate) fn attribute_web_event(body: &mut Value, channel_id: &ChannelId) -> Device {
    body["channel"]["channel_id"] = channel_id.as_str().into();
    Device {
        channel_id: Some(channel_id.clone()),
        contact_id: None,
    }
}

/// The web SDK has its own name for the one use it reports.
fn usage_type(name: &str) -> &str {
    match name {
        "in_app_experience_impression" => "web_impression",
        other => other,
    }
}

pub(crate) fn usage_entry(usage: &MeteredUsage) -> Value {
    let mut entry = json!({
        "event_id": usage.event_id,
        "usage_type": usage_type(&usage.usage_type),
        "product": usage.product,
        "occurred": iso8601(usage.timestamp_ms),
        "entity_id": usage.entity_id,
    });
    if let Some(context) = &usage.reporting_context {
        entry["reporting_context"] = context.clone();
    }
    if let Some(contact) = &usage.contact_id {
        entry["contact_id"] = contact.as_str().into();
    }
    entry
}

pub(crate) fn attribute_usage(entry: &mut Value, current: &Device) -> Device {
    let recorded = entry["contact_id"].as_str().map(Into::into);
    let device = Device {
        channel_id: current.channel_id.clone(),
        contact_id: recorded.or_else(|| current.contact_id.clone()),
    };
    if let Some(contact) = &device.contact_id {
        entry["contact_id"] = contact.as_str().into();
    }
    device
}

/// Removes everything that could tie usage to a person. Returns whether anything changed.
pub(crate) fn anonymize_usage(record: &mut Record) -> bool {
    let nobody = Some(Device::default());
    let mut changed = record.device != nobody || record.contact.is_some();
    record.device = nobody;
    record.contact = None;
    if let Some(entry) = record.body.as_object_mut() {
        for key in ["contact_id", "entity_id", "reporting_context"] {
            changed |= entry.remove(key).is_some();
        }
    }
    changed
}

/// What automation triggers should hear about a report, if anything.
pub(crate) fn app_event(event_type: &str, data: &Map<String, Value>) -> Option<AppEvent> {
    match event_type {
        custom_event::EVENT_TYPE => Some(AppEvent::CustomEvent {
            name: data.get("event_name")?.as_str()?.to_owned(),
            value: reported_value(data),
            body: predicate_body(data),
        }),
        FEATURE_FLAG_INTERACTION => Some(AppEvent::FeatureFlagInteraction {
            body: data.clone().into(),
        }),
        _ if event_type.starts_with("in_app_") => Some(AppEvent::InApp {
            event_type: event_type.to_owned(),
            body: data.clone().into(),
        }),
        _ => None,
    }
}
