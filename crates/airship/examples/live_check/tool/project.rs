//! What the project serves: its remote data as it came, and the in-app automations in it.

use std::collections::BTreeSet;

use airship::layout::{
    legacy::DisplayContent,
    model::{AirshipLayout, Presentation, View, ViewKind},
};
use serde::Serialize;
use serde_json::{Value, json};

use super::{out::Output, record::Listing};

const FILE: &str = "automations.json";
/// The payload of remote data that holds the automations, and the list of them in it.
const PAYLOAD: &str = "in_app_messages";
const CONSTRAINTS: &str = "frequency_constraints";
const CONTACT_LISTING: &str = "/api/remote-data-contact/";
const APP: &str = "app";
const CONTACT: &str = "contact";
/// The trigger types that this SDK counts for, as `airship-automation` has them. It takes a
/// schedule with any other type too, and that trigger never fires.
const TRIGGER_TYPES: [&str; 13] = [
    "app_init",
    "foreground",
    "background",
    "screen",
    "custom_event_count",
    "custom_event_value",
    "feature_flag_interaction",
    "url_match",
    "active_session",
    "version",
    "or",
    "and",
    "chain",
];
/// The reports of a message on screen are trigger types as well.
const IN_APP_REPORT: &str = "in_app_";

#[derive(Default)]
pub struct Project {
    pub listings: Vec<Source>,
    pub automations: Vec<Automation>,
    pub frequency_constraints: Vec<Value>,
    pub notes: Vec<String>,
    /// Each listing as it came, by its file.
    received: Vec<(String, Vec<u8>)>,
    /// The message of each schedule that has one, by its file.
    scenes: Vec<(String, Value)>,
}

/// One answer with remote data.
#[derive(Debug, Clone, Serialize)]
pub struct Source {
    /// `app` for what the project serves to everyone, `contact` for what it serves to the
    /// contact of this install.
    pub source: &'static str,
    /// The line of the recording that holds the request.
    pub seq: u64,
    pub file: String,
    pub payload_types: Vec<String>,
    /// A later answer of the same source replaces this one, and only the last is read.
    pub is_latest: bool,
}

/// One schedule of the listing, in the words of the listing wherever it has them.
#[derive(Debug, Clone, Serialize)]
pub struct Automation {
    pub id: String,
    pub source: &'static str,
    /// The `type` of the schedule: `in_app_message`, `actions` or `deferred`.
    pub kind: Option<String>,
    /// The name of the message. Actions have none, and neither has a message that the server
    /// decides on later.
    pub name: Option<String>,
    pub metadata: Value,
    /// The display type of the message: layout, banner, modal, fullscreen, html or custom.
    pub message_type: Option<String>,
    /// Where the message goes: modal, banner or embedded.
    pub presentation: Option<String>,
    pub embedded_id: Option<String>,
    /// What the listing calls `message_type`, such as `transactional`.
    pub schedule_message_type: Option<String>,
    pub triggers: Vec<Trigger>,
    pub delay: Value,
    pub audience: String,
    pub start: Value,
    pub end: Value,
    pub limits: Limits,
    pub priority: Value,
    /// Whether this SDK can draw the message with nothing from the app. Absent where there is
    /// no message to draw.
    pub can_display: Option<bool>,
    pub why_not: Option<String>,
    /// What the app would have to provide for the message to show.
    pub needs_from_app: Vec<String>,
    pub scene_file: Option<String>,
    /// Whether the engine of the SDK listed the schedule during the run. Absent when it
    /// listed none at all, as it does while in-app automation is off.
    pub accepted_by_sdk: Option<bool>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub actions: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub deferred: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct Trigger {
    #[serde(rename = "type")]
    pub kind: Value,
    pub goal: Value,
    /// The condition on the event, in words.
    pub predicate: Option<String>,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub path_groups: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub hash_groups: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Child>,
    /// False for a type that this SDK never counts anything for.
    pub fires_in_sdk: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Child {
    #[serde(flatten)]
    pub trigger: Trigger,
    pub is_sticky: bool,
    pub reset_on_increment: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Limits {
    /// How often the schedule may run: the number of the listing, 1 where it gives none, and
    /// `unlimited` where it gives 0.
    pub limit: Value,
    pub interval_seconds: Value,
    /// The constraints that the schedule names, as the listing defines them.
    pub frequency_constraints: Vec<Value>,
}

/// Reads the answers with remote data that a run received.
pub fn read(listings: &[Listing]) -> Project {
    let mut project = Project::default();
    for (at, listing) in listings.iter().enumerate() {
        let source = source(listing);
        let is_latest = listings[at + 1..]
            .iter()
            .all(|later| self::source(later) != source);
        let file = format!("remote-data/{:04}-{source}.json", listing.seq);
        let body: Value = serde_json::from_slice(&listing.body).unwrap_or_else(|error| {
            project.notes.push(format!("{file} is not JSON: {error}"));
            Value::Null
        });
        let payloads = body.get("payloads").and_then(Value::as_array);
        let payloads = payloads.map(Vec::as_slice).unwrap_or_default();
        let kind = |payload: &Value| Some(payload.get("type")?.as_str()?.to_owned());
        project.listings.push(Source {
            source,
            seq: listing.seq,
            file: file.clone(),
            payload_types: payloads.iter().filter_map(kind).collect(),
            is_latest,
        });
        project.received.push((file, listing.body.clone()));
        if !is_latest {
            continue;
        }
        for payload in payloads {
            if kind(payload).as_deref() != Some(PAYLOAD) {
                continue;
            }
            let constraints = list(payload, CONSTRAINTS);
            for schedule in list(payload, PAYLOAD) {
                project.add(schedule, source, constraints);
            }
            project.frequency_constraints.extend_from_slice(constraints);
        }
    }
    if project.listings.is_empty() {
        let none = "the SDK received no remote data in this run";
        project.notes.push(none.to_owned());
    } else if project.app_answers() == 0 {
        let none = "the SDK received no remote data for the app in this run, so the automations \
                    that the project serves to everyone are not listed here";
        project.notes.push(none.to_owned());
    }
    project.note_silent_triggers();
    project
}

fn source(listing: &Listing) -> &'static str {
    if listing.path.starts_with(CONTACT_LISTING) {
        CONTACT
    } else {
        APP
    }
}

/// A list in the `data` of a payload.
fn list<'a>(payload: &'a Value, name: &str) -> &'a [Value] {
    let list = payload.pointer(&format!("/data/{name}"));
    list.and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn present<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.get(name).filter(|member| !member.is_null())
}

fn member(value: &Value, name: &str) -> Value {
    value.get(name).cloned().unwrap_or_default()
}

fn text(value: &Value, name: &str) -> Option<String> {
    Some(value.get(name)?.as_str()?.to_owned())
}

impl Project {
    /// How many of the answers hold what the project serves to everyone.
    pub fn app_answers(&self) -> usize {
        let from_app = self.listings.iter().filter(|it| it.source == APP);
        from_app.count()
    }

    /// The ids for which the SDK keeps a place where an embedded message shows.
    pub fn embedded_ids(&self) -> BTreeSet<String> {
        let ids = self
            .automations
            .iter()
            .filter_map(|it| it.embedded_id.clone());
        ids.collect()
    }

    /// Says which schedules the SDK took: `listed` holds every id its engine listed.
    pub fn mark_accepted(&mut self, listed: &BTreeSet<String>) {
        if listed.is_empty() {
            return;
        }
        for automation in &mut self.automations {
            automation.accepted_by_sdk = Some(listed.contains(&automation.id));
        }
        let left_out: Vec<&str> = self
            .automations
            .iter()
            .filter(|it| it.accepted_by_sdk == Some(false))
            .map(|it| it.id.as_str())
            .collect();
        if !left_out.is_empty() {
            self.notes.push(format!(
                "the engine of the SDK never listed {} of the schedules in remote data, which \
                 is what it does with one it cannot read: {}",
                left_out.len(),
                left_out.join(", ")
            ));
        }
    }

    /// Writes the listings, the messages and the summary, and returns the names of the files.
    pub fn write(&self, output: &Output) -> Result<Vec<String>, String> {
        let mut files = Vec::new();
        for (file, bytes) in &self.received {
            output.write_raw(file, bytes)?;
            files.push(file.clone());
        }
        for (file, message) in &self.scenes {
            output.write_json(file, message)?;
            files.push(file.clone());
        }
        let summary = json!({
            "listings": self.listings,
            "automations": self.automations,
            "frequency_constraints": self.frequency_constraints,
            "notes": self.notes,
        });
        output.write_json(FILE, &summary)?;
        files.push(FILE.to_owned());
        Ok(files)
    }

    fn add(&mut self, schedule: &Value, source: &'static str, constraints: &[Value]) {
        let id = text(schedule, "id").unwrap_or_default();
        let message = schedule
            .get("message")
            .filter(|message| message.is_object());
        let verdict = message.map(Verdict::of).unwrap_or_default();
        let scene_file = message.map(|message| {
            let file = self.scene_file(&id);
            self.scenes.push((file.clone(), message.clone()));
            file
        });
        let triggers = schedule.get("triggers").and_then(Value::as_array);
        self.automations.push(Automation {
            id,
            source,
            kind: text(schedule, "type"),
            name: message.and_then(|message| text(message, "name")),
            metadata: member(schedule, "metadata"),
            message_type: verdict.message_type,
            presentation: verdict.presentation,
            embedded_id: verdict.embedded_id,
            schedule_message_type: text(schedule, "message_type"),
            triggers: triggers.into_iter().flatten().map(Trigger::of).collect(),
            delay: member(schedule, "delay"),
            audience: audience(schedule),
            start: member(schedule, "start"),
            end: member(schedule, "end"),
            limits: Limits::of(schedule, constraints),
            priority: member(schedule, "priority"),
            can_display: verdict.can_display,
            why_not: verdict.why_not,
            needs_from_app: verdict.needs_from_app,
            scene_file,
            accepted_by_sdk: None,
            actions: member(schedule, "actions"),
            deferred: member(schedule, "deferred"),
        });
    }

    /// A file name that is safe on every system and not taken yet.
    fn scene_file(&self, id: &str) -> String {
        let is_safe = |letter: &char| letter.is_ascii_alphanumeric() || "._-".contains(*letter);
        let stem: String = id
            .chars()
            .map(|it| if is_safe(&it) { it } else { '_' })
            .collect();
        let stem = match stem.trim_matches('.') {
            "" => "message",
            _ => stem.as_str(),
        };
        let is_taken = |file: &str| {
            let taken = self.scenes.iter();
            taken
                .into_iter()
                .any(|(taken, _)| taken.eq_ignore_ascii_case(file))
        };
        let mut file = format!("scenes/{stem}.json");
        let mut copy = 1;
        while is_taken(&file) {
            copy += 1;
            file = format!("scenes/{stem}-{copy}.json");
        }
        file
    }

    fn note_silent_triggers(&mut self) {
        let mut silent = BTreeSet::new();
        for automation in &self.automations {
            for trigger in &automation.triggers {
                trigger.silent_types(&mut silent);
            }
        }
        if !silent.is_empty() {
            let types: Vec<String> = silent.into_iter().collect();
            self.notes.push(format!(
                "this SDK never fires a trigger of these types: {}",
                types.join(", ")
            ));
        }
    }
}

/// What the tool can tell about a message without drawing it.
#[derive(Default)]
struct Verdict {
    message_type: Option<String>,
    presentation: Option<String>,
    embedded_id: Option<String>,
    can_display: Option<bool>,
    why_not: Option<String>,
    needs_from_app: Vec<String>,
}

impl Verdict {
    fn of(message: &Value) -> Self {
        let display_type = text(message, "display_type");
        let display = member(message, "display");
        let presentation = display.pointer("/layout/presentation");
        let mut verdict = Self {
            presentation: presentation.and_then(|it| text(it, "type")),
            embedded_id: presentation.and_then(|it| text(it, "embedded_id")),
            can_display: Some(false),
            ..Self::default()
        };
        match DisplayContent::parse(display_type.as_deref().unwrap_or_default(), display) {
            Err(error) => verdict.why_not = Some(error.to_string()),
            Ok(DisplayContent::Custom(_)) => {
                verdict.why_not = Some("the app draws a custom message".to_owned());
                verdict
                    .needs_from_app
                    .push("custom message delegate".to_owned());
            }
            Ok(content) => match content.into_layout() {
                Some(layout) => verdict.check(&layout),
                None => verdict.why_not = Some("the message has no layout".to_owned()),
            },
        }
        verdict.message_type = display_type;
        verdict
    }

    /// The rules of the scene view, for an app that provides no custom view and no web view.
    /// A web page is in the way only where the message is nothing but the page.
    fn check(&mut self, layout: &AirshipLayout) {
        let presentation = match layout.presentation {
            Presentation::Banner(_) => "banner",
            Presentation::Modal(_) => "modal",
            Presentation::Embedded(_) => "embedded",
        };
        self.presentation = Some(presentation.to_owned());
        let is_blank = layout.view.is_blank();
        let mut obstacles = Vec::new();
        layout.view.walk(&mut |view: &View| {
            let (obstacle, need) = match &view.kind {
                ViewKind::Unsupported(it) if !it.is_known && !is_blank => return,
                ViewKind::Unsupported(it) => {
                    let (kind, reason) = (&it.view_type, &it.reason);
                    let obstacle = format!("the view type {kind} is not supported ({reason})");
                    (obstacle, None)
                }
                ViewKind::CustomView(it) => (
                    format!("the custom view {} is not provided", it.name),
                    Some(format!("custom view {}", it.name)),
                ),
                ViewKind::WebView(it) if layout.legacy.is_some() => (
                    format!("there is no web view to show {}", it.url),
                    Some("web view".to_owned()),
                ),
                _ => return,
            };
            if !obstacles.contains(&obstacle) {
                obstacles.push(obstacle);
            }
            if let Some(need) = need
                && !self.needs_from_app.contains(&need)
            {
                self.needs_from_app.push(need);
            }
        });
        self.can_display = Some(obstacles.is_empty());
        self.why_not = (!obstacles.is_empty()).then(|| obstacles.join(", "));
    }
}

impl Trigger {
    fn of(trigger: &Value) -> Self {
        let kind = member(trigger, "type");
        let children = trigger.get("children").and_then(Value::as_array);
        let is_counted =
            |kind: &str| TRIGGER_TYPES.contains(&kind) || kind.starts_with(IN_APP_REPORT);
        Self {
            fires_in_sdk: kind.as_str().is_some_and(is_counted),
            kind,
            goal: member(trigger, "goal"),
            predicate: present(trigger, "predicate").map(predicate),
            path_groups: member(trigger, "path_groups"),
            hash_groups: member(trigger, "hash_groups"),
            children: children.into_iter().flatten().map(Child::of).collect(),
        }
    }

    fn silent_types(&self, into: &mut BTreeSet<String>) {
        if !self.fires_in_sdk {
            into.insert(
                self.kind
                    .as_str()
                    .map_or_else(|| self.kind.to_string(), str::to_owned),
            );
        }
        for child in &self.children {
            child.trigger.silent_types(into);
        }
    }
}

impl Child {
    fn of(child: &Value) -> Self {
        let is_set = |name: &str| child.get(name) == Some(&Value::Bool(true));
        Self {
            trigger: Trigger::of(child.get("trigger").unwrap_or(&Value::Null)),
            is_sticky: is_set("is_sticky"),
            reset_on_increment: is_set("reset_on_increment"),
        }
    }
}

impl Limits {
    fn of(schedule: &Value, constraints: &[Value]) -> Self {
        let limit = match present(schedule, "limit") {
            None => json!(1),
            Some(limit) if limit.as_f64() == Some(0.0) => json!("unlimited"),
            Some(limit) => limit.clone(),
        };
        let named = schedule
            .get("frequency_constraint_ids")
            .and_then(Value::as_array);
        let defined = |id: &Value| {
            let constraint = constraints.iter().find(|it| it.get("id") == Some(id));
            constraint
                .cloned()
                .unwrap_or_else(|| json!({"id": id, "is_missing": true}))
        };
        Self {
            limit,
            interval_seconds: member(schedule, "interval"),
            frequency_constraints: named.into_iter().flatten().map(defined).collect(),
        }
    }
}

/// A predicate in words, such as `event_name equals "trip_completed"`.
fn predicate(predicate: &Value) -> String {
    for (name, word) in [("and", " and "), ("or", " or ")] {
        if let Some(parts) = predicate.get(name).and_then(Value::as_array) {
            return joined(parts, word);
        }
    }
    match predicate.get("not") {
        Some(Value::Array(parts)) => format!("not ({})", joined(parts, " and ")),
        Some(one) => format!("not ({})", self::predicate(one)),
        None => matcher(predicate),
    }
}

fn joined(parts: &[Value], word: &str) -> String {
    let has_parts = |part: &Value, name: &str| {
        let parts = part.get(name).and_then(Value::as_array);
        parts.is_some_and(|parts| parts.len() > 1)
    };
    let part = |part: &Value| {
        let text = predicate(part);
        let is_alone = parts.len() == 1 || !(has_parts(part, "and") || has_parts(part, "or"));
        if is_alone { text } else { format!("({text})") }
    };
    parts.iter().map(part).collect::<Vec<_>>().join(word)
}

/// What a matcher looks at, and what it wants there.
fn matcher(matcher: &Value) -> String {
    let mut path: Vec<&str> = match matcher.get("scope") {
        Some(Value::String(scope)) => vec![scope],
        Some(Value::Array(scope)) => scope.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    path.extend(matcher.get("key").and_then(Value::as_str));
    let Some(wanted) = matcher.get("value") else {
        return matcher.to_string();
    };
    let mut text = path.join(".");
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(&value_matcher(wanted));
    if matcher.get("ignore_case") == Some(&Value::Bool(true)) {
        text.push_str(" (ignoring case)");
    }
    text
}

fn value_matcher(wanted: &Value) -> String {
    let get = |name: &str| wanted.get(name);
    let quoted = |name: &str| get(name).filter(|it| it.is_string()).map(Value::to_string);
    if let Some(expected) = get("equals") {
        return format!("equals {expected}");
    }
    match (get("at_least"), get("at_most")) {
        (Some(least), Some(most)) => return format!("between {least} and {most}"),
        (Some(least), None) => return format!("at least {least}"),
        (None, Some(most)) => return format!("at most {most}"),
        (None, None) => {}
    }
    if let Some(version) = quoted("version_matches").or_else(|| quoted("version")) {
        return format!("version matches {version}");
    }
    if let Some(Value::Bool(is_present)) = get("is_present") {
        return if *is_present {
            "is present"
        } else {
            "is absent"
        }
        .to_owned();
    }
    if let Some(item) = get("array_contains") {
        let item = predicate(item);
        return match get("index") {
            Some(index) => format!("has at {index} an item where ({item})"),
            None => format!("has an item where ({item})"),
        };
    }
    if let Some(length) = get("array_length") {
        return format!("has a length where ({})", predicate(length));
    }
    for (name, words) in [
        ("string_begins", "begins with"),
        ("string_ends", "ends with"),
        ("string_contains", "contains"),
    ] {
        if let Some(part) = quoted(name) {
            return format!("{words} {part}");
        }
    }
    wanted.to_string()
}

/// Who a schedule is for, in words. The device audience and the compound one both have to
/// match.
fn audience(schedule: &Value) -> String {
    let device = present(schedule, "audience");
    let compound = present(schedule, "compound_audience");
    let selector = compound.and_then(|compound| present(compound, "selector"));
    let who = match (device.map(device_audience), selector.map(self::selector)) {
        (Some(device), Some(selector)) => format!("({device}) and ({selector})"),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => "everyone".to_owned(),
    };
    let miss = |audience: Option<&Value>| audience.and_then(|it| text(it, "miss_behavior"));
    match miss(compound).or_else(|| miss(device)) {
        Some(miss) => format!("{who}; on a miss: {miss}"),
        None => who,
    }
}

fn device_audience(audience: &Value) -> String {
    let Some(members) = audience.as_object() else {
        return audience.to_string();
    };
    let conditions = members.iter().filter(|(name, _)| *name != "miss_behavior");
    let condition = |(name, value): (&String, &Value)| match (name.as_str(), value) {
        ("locale" | "device_types", Value::Array(_)) => format!("{name} in {value}"),
        ("test_devices", Value::Array(devices)) => format!("one of {} test devices", devices.len()),
        ("app_version" | "permissions", _) => format!("{name} ({})", predicate(value)),
        ("tags", _) => format!("tags {}", tags(value)),
        (_, Value::Bool(_) | Value::Number(_) | Value::String(_)) => format!("{name} = {value}"),
        _ => format!("{name} {value}"),
    };
    let conditions: Vec<String> = conditions.map(condition).collect();
    if conditions.is_empty() {
        "everyone".to_owned()
    } else {
        conditions.join(" and ")
    }
}

fn tags(selector: &Value) -> String {
    if let Some(tag) = selector.get("tag").filter(|tag| tag.is_string()) {
        return tag.to_string();
    }
    for (name, word) in [("and", " and "), ("or", " or ")] {
        if let Some(parts) = selector.get(name).and_then(Value::as_array) {
            let parts: Vec<String> = parts.iter().map(tags).collect();
            return format!("({})", parts.join(word));
        }
    }
    match selector.get("not") {
        Some(inner) => format!("not {}", tags(inner)),
        None => selector.to_string(),
    }
}

fn selector(selector: &Value) -> String {
    let kind = selector.get("type").and_then(Value::as_str);
    match (kind, selector.get("selectors"), selector.get("selector")) {
        (Some("atomic"), _, _) => match selector.get("audience") {
            Some(audience) => device_audience(audience),
            None => selector.to_string(),
        },
        (Some(word @ ("and" | "or")), Some(Value::Array(parts)), _) if !parts.is_empty() => {
            let parts: Vec<String> = parts.iter().map(self::selector).collect();
            let parts: Vec<String> = parts.iter().map(|part| format!("({part})")).collect();
            parts.join(&format!(" {word} "))
        }
        (Some("not"), _, Some(inner)) => format!("not ({})", self::selector(inner)),
        _ => selector.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule(message: Value) -> Value {
        json!({
            "id": "one",
            "type": "in_app_message",
            "triggers": [{"type": "screen", "goal": 1}],
            "message": message,
        })
    }

    fn layout(view: Value) -> Value {
        json!({
            "name": "A scene",
            "display_type": "layout",
            "display": {"layout": {
                "version": 1,
                "presentation": {
                    "type": "modal",
                    "default_placement": {"size": {"width": "100%", "height": "100%"}},
                },
                "view": view,
            }},
        })
    }

    fn listing(seq: u64, path: &str, schedules: Value) -> Listing {
        let body = json!({"ok": true, "payloads": [
            {"type": "app_config", "data": {}},
            {"type": "in_app_messages", "data": {"in_app_messages": schedules}},
        ]});
        Listing {
            seq,
            path: path.to_owned(),
            body: body.to_string().into_bytes(),
        }
    }

    fn one(schedule: Value) -> Automation {
        let project = read(&[listing(
            1,
            "/api/remote-data/app/key/web/",
            json!([schedule]),
        )]);
        project.automations[0].clone()
    }

    #[test]
    fn a_predicate_reads_as_a_sentence() {
        let cases = [
            (
                json!({"and": [{"key": "event_name", "value": {"equals": "trip_completed"}}]}),
                "event_name equals \"trip_completed\"",
            ),
            (json!({"value": {"equals": "survey"}}), "equals \"survey\""),
            (
                json!({"or": [
                    {"scope": ["properties"], "key": "price", "value": {"at_least": 5}},
                    {"and": [
                        {"scope": "a", "key": "b", "value": {"at_least": 1, "at_most": 2.5}},
                        {"key": "name", "value": {"string_begins": "x"}, "ignore_case": true},
                    ]},
                ]}),
                "properties.price at least 5 or (a.b between 1 and 2.5 and name begins with \"x\" \
                 (ignoring case))",
            ),
            (
                json!({"not": {"key": "plan", "value": {"is_present": false}}}),
                "not (plan is absent)",
            ),
            (
                json!({"key": "tags", "value": {"array_contains": {"value": {"equals": "vip"}}}}),
                "tags has an item where (equals \"vip\")",
            ),
            (
                json!({"value": {"version_matches": "[1.0,2.0)"}}),
                "version matches \"[1.0,2.0)\"",
            ),
            // What the tool does not know is shown as it is, not left out.
            (
                json!({"value": {"sounds_like": "x"}}),
                "{\"sounds_like\":\"x\"}",
            ),
            (json!({"key": "name"}), "{\"key\":\"name\"}"),
        ];

        for (served, expected) in cases {
            assert_eq!(predicate(&served), expected, "{served}");
        }
    }

    #[test]
    fn an_audience_reads_as_a_sentence() {
        let cases = [
            (json!({}), "everyone"),
            (json!({"audience": {}}), "everyone"),
            (
                json!({"audience": {"new_user": true, "miss_behavior": "skip"}}),
                "new_user = true; on a miss: skip",
            ),
            (
                json!({"audience": {
                    "locale": ["en", "de"],
                    "tags": {"and": [{"tag": "vip"}, {"not": {"tag": "staff"}}]},
                    "app_version": {"value": {"version_matches": "1.+"}},
                    "test_devices": ["a", "b"],
                }}),
                "locale in [\"en\",\"de\"] and tags (\"vip\" and not \"staff\") and app_version \
                 (version matches \"1.+\") and one of 2 test devices",
            ),
            (
                json!({
                    "audience": {"notification_opt_in": false},
                    "compound_audience": {
                        "miss_behavior": "cancel",
                        "selector": {"type": "or", "selectors": [
                            {"type": "atomic", "audience": {"new_user": true}},
                            {"type": "not", "selector": {
                                "type": "atomic", "audience": {"requires_analytics": true},
                            }},
                        ]},
                    },
                }),
                "(notification_opt_in = false) and ((new_user = true) or (not \
                 (requires_analytics = true))); on a miss: cancel",
            ),
        ];

        for (served, expected) in cases {
            assert_eq!(audience(&served), expected, "{served}");
        }
    }

    #[test]
    fn a_scene_with_views_this_sdk_draws_can_be_displayed() {
        let label = json!({"type": "label", "text": "Hello", "text_appearance": {"font_size": 14}});

        let scene = one(schedule(layout(label)));

        assert_eq!(scene.name.as_deref(), Some("A scene"));
        assert_eq!(scene.message_type.as_deref(), Some("layout"));
        assert_eq!(scene.presentation.as_deref(), Some("modal"));
        assert_eq!(scene.can_display, Some(true));
        assert_eq!(scene.why_not, None);
        assert_eq!(scene.needs_from_app, Vec::<String>::new());
        assert_eq!(scene.scene_file.as_deref(), Some("scenes/one.json"));
    }

    #[test]
    fn what_is_in_the_way_of_a_message_is_named_once() {
        let views = json!({"type": "linear_layout", "direction": "vertical", "items": [
            {"size": {"width": "auto", "height": "auto"}, "view": {"type": "label_button"}},
            {"size": {"width": "auto", "height": "auto"}, "view": {"type": "label_button"}},
            {"size": {"width": "auto", "height": "auto"},
             "view": {"type": "custom_view", "name": "seat_map"}},
        ]});

        let scene = one(schedule(layout(views)));

        assert_eq!(scene.can_display, Some(false));
        let why = scene.why_not.unwrap();
        assert_eq!(
            why.matches("the view type label_button").count(),
            1,
            "{why}"
        );
        assert!(
            why.contains("the custom view seat_map is not provided"),
            "{why}"
        );
        assert_eq!(scene.needs_from_app, ["custom view seat_map"]);
    }

    #[test]
    fn an_unknown_view_is_in_the_way_only_where_the_scene_has_nothing_else() {
        let unknown = json!({"type": "hologram"});
        let size = json!({"width": "auto", "height": "auto"});
        let label = json!({"type": "label", "text": "Hello", "text_appearance": {"font_size": 14}});
        let views = json!({"type": "linear_layout", "direction": "vertical", "items": [
            {"size": size, "view": unknown},
            {"size": size, "view": label},
        ]});

        let alone = one(schedule(layout(unknown)));
        let beside_a_label = one(schedule(layout(views)));

        assert_eq!(alone.can_display, Some(false));
        assert_eq!(beside_a_label.can_display, Some(true));
        assert_eq!(beside_a_label.why_not, None);
    }

    #[test]
    fn a_page_is_in_the_way_only_where_the_message_is_the_page() {
        let html = json!({
            "name": "A page",
            "display_type": "html",
            "display": {"url": "https://example.com/page"},
        });
        let page = json!({"type": "web_view", "url": "https://example.com/inside"});

        let message = one(schedule(html));
        let scene = one(schedule(layout(page)));

        assert_eq!(message.message_type.as_deref(), Some("html"));
        assert_eq!(message.presentation.as_deref(), Some("modal"));
        assert_eq!(message.can_display, Some(false));
        assert_eq!(message.needs_from_app, ["web view"]);
        assert!(
            message
                .why_not
                .unwrap()
                .contains("https://example.com/page")
        );
        assert_eq!(scene.can_display, Some(true));
    }

    #[test]
    fn a_schedule_without_a_message_has_nothing_to_display() {
        let actions = json!({
            "id": "tagger",
            "type": "actions",
            "limit": 0,
            "interval": 30,
            "frequency_constraint_ids": ["daily", "gone"],
            "triggers": [{"type": "chain", "goal": 1, "children": [
                {"trigger": {"type": "screen", "goal": 2}, "is_sticky": true},
                {"trigger": {"type": "region_enter", "goal": 1}},
            ]}],
            "actions": {"add_tags_action": "x"},
        });
        let body = json!({"payloads": [{"type": "in_app_messages", "data": {
            "in_app_messages": [actions],
            "frequency_constraints": [{"id": "daily", "range": 1, "period": "days", "boundary": 2}],
        }}]});
        let listing = Listing {
            seq: 7,
            path: "/api/remote-data/app/key/web/".to_owned(),
            body: body.to_string().into_bytes(),
        };

        let project = read(&[listing]);

        let actions = serde_json::to_value(&project.automations[0]).unwrap();
        assert_eq!(actions["kind"], "actions");
        assert_eq!(actions["name"], Value::Null);
        assert_eq!(actions["can_display"], Value::Null);
        assert_eq!(actions["scene_file"], Value::Null);
        assert_eq!(actions["actions"], json!({"add_tags_action": "x"}));
        assert_eq!(actions["limits"]["limit"], "unlimited");
        assert_eq!(actions["limits"]["interval_seconds"], 30);
        assert_eq!(
            actions["limits"]["frequency_constraints"],
            json!([
                {"id": "daily", "range": 1, "period": "days", "boundary": 2},
                {"id": "gone", "is_missing": true},
            ])
        );
        let chain = &actions["triggers"][0];
        assert_eq!(chain["type"], "chain");
        assert_eq!(chain["fires_in_sdk"], true);
        assert_eq!(chain["children"][0]["type"], "screen");
        assert_eq!(chain["children"][0]["goal"], 2);
        assert_eq!(chain["children"][0]["is_sticky"], true);
        assert_eq!(chain["children"][1]["is_sticky"], false);
        assert_eq!(chain["children"][1]["fires_in_sdk"], false);
        assert_eq!(project.notes.len(), 1, "{:?}", project.notes);
        assert!(
            project.notes[0].contains("region_enter"),
            "{:?}",
            project.notes
        );
        assert_eq!(project.frequency_constraints.len(), 1);
    }

    #[test]
    fn a_limit_is_once_unless_the_listing_says_otherwise() {
        let limit = |schedule: Value| Limits::of(&schedule, &[]).limit;

        assert_eq!(limit(json!({})), 1);
        assert_eq!(limit(json!({"limit": 0})), "unlimited");
        assert_eq!(limit(json!({"limit": 3})), 3);
    }

    #[test]
    fn only_the_last_listing_of_a_source_is_read() {
        let app = "/api/remote-data/app/key/web/";
        let contact = "/api/remote-data-contact/web/contact-1";
        let label = json!({"type": "label", "text": "Hello", "text_appearance": {"font_size": 14}});
        let named = |id: &str| {
            let mut schedule = schedule(layout(label.clone()));
            schedule["id"] = json!(id);
            schedule
        };

        let project = read(&[
            listing(2, app, json!([named("old")])),
            listing(5, contact, json!([named("mine")])),
            listing(9, app, json!([named("new"), named("a/b"), named("a?b")])),
        ]);

        let seen: Vec<_> = project
            .automations
            .iter()
            .map(|it| (it.id.as_str(), it.source, it.scene_file.as_deref().unwrap()))
            .collect();
        assert_eq!(
            seen,
            [
                ("mine", "contact", "scenes/mine.json"),
                ("new", "app", "scenes/new.json"),
                ("a/b", "app", "scenes/a_b.json"),
                ("a?b", "app", "scenes/a_b-2.json"),
            ]
        );
        let files: Vec<_> = project
            .listings
            .iter()
            .map(|it| (it.file.as_str(), it.is_latest))
            .collect();
        assert_eq!(
            files,
            [
                ("remote-data/0002-app.json", false),
                ("remote-data/0005-contact.json", true),
                ("remote-data/0009-app.json", true),
            ]
        );
        assert_eq!(
            project.listings[0].payload_types,
            ["app_config", "in_app_messages"]
        );
        assert_eq!(
            project.embedded_ids(),
            BTreeSet::new(),
            "a modal has no place of its own"
        );
    }

    #[test]
    fn answers_for_the_contact_alone_leave_a_note_that_the_listing_of_the_app_is_missing() {
        let app = "/api/remote-data/app/key/web/";
        let contact = "/api/remote-data-contact/web/contact-1";

        let alone = read(&[listing(3, contact, json!([]))]);
        let both = read(&[listing(1, app, json!([])), listing(3, contact, json!([]))]);

        assert_eq!(alone.app_answers(), 0);
        assert_eq!(alone.notes.len(), 1, "{:?}", alone.notes);
        let note = &alone.notes[0];
        assert!(note.contains("no remote data for the app"), "{note}");
        assert_eq!(both.app_answers(), 1);
        assert_eq!(both.notes, Vec::<String>::new());
    }

    #[test]
    fn a_schedule_the_engine_never_listed_is_marked() {
        let label = json!({"type": "label", "text": "Hello", "text_appearance": {"font_size": 14}});
        let mut other = schedule(layout(label.clone()));
        other["id"] = json!("two");
        let listings = [listing(
            1,
            "/api/remote-data/app/key/web/",
            json!([schedule(layout(label)), other]),
        )];

        let mut unknown = read(&listings);
        unknown.mark_accepted(&BTreeSet::new());
        let mut known = read(&listings);
        known.mark_accepted(&BTreeSet::from(["one".to_owned()]));

        assert_eq!(unknown.automations[0].accepted_by_sdk, None);
        assert_eq!(unknown.notes, Vec::<String>::new());
        assert_eq!(known.automations[0].accepted_by_sdk, Some(true));
        assert_eq!(known.automations[1].accepted_by_sdk, Some(false));
        assert!(known.notes[0].contains("two"), "{:?}", known.notes);
    }
}
