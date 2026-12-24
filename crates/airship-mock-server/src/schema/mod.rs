//! Request-body schemas and the small checker they are written in.
//!
//! A check is any `Fn(&Value, &mut Report)`. It appends a reason for each thing it dislikes and
//! never stops at the first one, so a single run shows a client everything that is wrong.

pub mod audience;
pub mod autopush;
pub mod channel;
pub mod contact;
pub mod deferred;
pub mod events;
pub mod in_app_events;
pub mod usage;
pub mod web_events;

use chrono::NaiveDateTime;
use serde_json::{Map, Value};

/// Runs `check` over a whole body and returns the reasons it was refused.
pub fn validate(body: &Value, check: impl Fn(&Value, &mut Report)) -> Vec<String> {
    let mut report = Report::default();
    check(body, &mut report);
    report.problems
}

#[derive(Default)]
pub struct Report {
    path: String,
    problems: Vec<String>,
}

impl Report {
    pub fn fail(&mut self, reason: impl AsRef<str>) {
        let place = if self.path.is_empty() {
            "body"
        } else {
            self.path.trim_start_matches('.')
        };
        self.problems.push(format!("{place}: {}", reason.as_ref()));
    }

    fn expected(&mut self, what: &str, got: &Value) {
        self.fail(format!("expected {what}, got {}", describe(got)));
    }

    fn within(&mut self, segment: &str, check: impl FnOnce(&mut Self)) {
        let parent = self.path.len();
        self.path.push_str(segment);
        check(self);
        self.path.truncate(parent);
    }
}

fn describe(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Array(items) => format!("an array of {}", items.len()),
        Value::Object(_) => "an object".into(),
        scalar => {
            let text = scalar.to_string();
            match text.char_indices().nth(60) {
                Some((cut, _)) => format!("{}...", &text[..cut]),
                None => text,
            }
        }
    }
}

/// The members of one JSON object. Members no check asked for are reported as unknown.
pub struct Fields<'a> {
    members: &'a Map<String, Value>,
    known: Vec<&'static str>,
    report: &'a mut Report,
}

impl<'a> Fields<'a> {
    pub fn required(&mut self, name: &'static str, check: impl FnOnce(&Value, &mut Report)) {
        if !self.members.contains_key(name) {
            self.report
                .fail(format!("missing required member \"{name}\""));
        }
        self.optional(name, check);
    }

    pub fn optional(&mut self, name: &'static str, check: impl FnOnce(&Value, &mut Report)) {
        self.known.push(name);
        if let Some(value) = self.members.get(name) {
            self.report
                .within(&format!(".{name}"), |report| check(value, report));
        }
    }

    /// Reports `name` as misplaced instead of merely unknown.
    pub fn forbidden(&mut self, name: &'static str, reason: &str) {
        self.known.push(name);
        if self.has(name) {
            self.report.fail(format!("\"{name}\" {reason}"));
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.members.contains_key(name)
    }

    pub fn str(&self, name: &str) -> Option<&'a str> {
        self.members.get(name)?.as_str()
    }

    pub fn is_true(&self, name: &str) -> bool {
        self.members.get(name) == Some(&Value::Bool(true))
    }

    pub fn fail(&mut self, reason: impl AsRef<str>) {
        self.report.fail(reason);
    }

    pub fn at_least_one_of(&mut self, names: &[&str]) {
        if !names.iter().any(|name| self.has(name)) {
            self.fail(format!("needs at least one of {}", names.join(", ")));
        }
    }

    fn finish(self) {
        for name in self.members.keys() {
            if !self.known.contains(&name.as_str()) {
                self.report.fail(format!("unknown member \"{name}\""));
            }
        }
    }
}

pub fn object(value: &Value, report: &mut Report, check: impl FnOnce(&mut Fields)) {
    let Value::Object(members) = value else {
        return report.expected("an object", value);
    };
    let mut fields = Fields {
        members,
        known: Vec::new(),
        report,
    };
    check(&mut fields);
    fields.finish();
}

/// An object whose members the client passes through from server data unchanged.
pub fn any_object(value: &Value, report: &mut Report) {
    if !value.is_object() {
        report.expected("an object", value);
    }
}

pub fn anything(_: &Value, _: &mut Report) {}

/// An object used as a dictionary: every key and every value is checked.
pub fn dictionary<K, V>(key: K, item: V) -> impl Fn(&Value, &mut Report)
where
    K: Fn(&str, &mut Report),
    V: Fn(&Value, &mut Report),
{
    move |value, report| {
        let Value::Object(members) = value else {
            return report.expected("an object", value);
        };
        for (name, value) in members {
            report.within(&format!("[{name:?}]"), |report| {
                key(name, report);
                item(value, report);
            });
        }
    }
}

pub fn array(item: impl Fn(&Value, &mut Report)) -> impl Fn(&Value, &mut Report) {
    move |value, report| {
        let Value::Array(items) = value else {
            return report.expected("an array", value);
        };
        for (index, value) in items.iter().enumerate() {
            report.within(&format!("[{index}]"), |report| item(value, report));
        }
    }
}

pub fn filled_array(item: impl Fn(&Value, &mut Report)) -> impl Fn(&Value, &mut Report) {
    let check = array(item);
    move |value, report| {
        if value.as_array().is_some_and(Vec::is_empty) {
            report.fail("must not be empty");
        }
        check(value, report);
    }
}

pub fn batch(max: usize, item: impl Fn(&Value, &mut Report)) -> impl Fn(&Value, &mut Report) {
    let check = filled_array(item);
    move |value, report| {
        if let Some(items) = value.as_array().filter(|items| items.len() > max) {
            report.fail(format!("holds {} items, the limit is {max}", items.len()));
        }
        check(value, report);
    }
}

/// Two entries for one key would leave the outcome to ordering, so clients collapse them first.
pub fn reject_duplicates(value: &Value, report: &mut Report, key: &str) {
    let keys: Vec<_> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.get(key)?.as_str())
        .collect();
    for (index, name) in keys.iter().enumerate() {
        if keys[..index].contains(name) {
            report.fail(format!("more than one entry with {key} \"{name}\""));
        }
    }
}

pub fn any_text(value: &Value, report: &mut Report) {
    if !value.is_string() {
        report.expected("a string", value);
    }
}

pub fn text(value: &Value, report: &mut Report) {
    match value.as_str() {
        None => report.expected("a string", value),
        Some("") => report.fail("must not be empty"),
        Some(_) => {}
    }
}

pub fn text_up_to(max: usize) -> impl Fn(&Value, &mut Report) {
    move |value, report| {
        text(value, report);
        if let Some(length) = value.as_str().map(|text| text.chars().count())
            && length > max
        {
            report.fail(format!("is {length} characters long, the limit is {max}"));
        }
    }
}

pub fn one_of(allowed: &'static [&'static str]) -> impl Fn(&Value, &mut Report) {
    move |value, report| match value.as_str() {
        Some(name) if allowed.contains(&name) => {}
        _ => match allowed {
            [only] => report.expected(&format!("\"{only}\""), value),
            _ => report.expected(&format!("one of {}", allowed.join(", ")), value),
        },
    }
}

pub fn boolean(value: &Value, report: &mut Report) {
    if !value.is_boolean() {
        report.expected("a boolean", value);
    }
}

pub fn literal_true(value: &Value, report: &mut Report) {
    if value != &Value::Bool(true) {
        report.expected("true", value);
    }
}

pub fn number(value: &Value, report: &mut Report) {
    if !value.is_number() {
        report.expected("a number", value);
    }
}

pub fn count(value: &Value, report: &mut Report) {
    if !value.is_u64() {
        report.expected("a non-negative integer", value);
    }
}

pub fn uuid(value: &Value, report: &mut Report) {
    if !value
        .as_str()
        .is_some_and(|text| uuid::Uuid::try_parse(text).is_ok())
    {
        report.expected("a UUID", value);
    }
}

pub fn absolute_url(value: &Value, report: &mut Report) {
    let parsed = value.as_str().and_then(|text| url::Url::parse(text).ok());
    if !parsed.is_some_and(|url| matches!(url.scheme(), "http" | "https")) {
        report.expected("an absolute http or https URL", value);
    }
}

/// `2026-01-02T03:04:05`: UTC, whole seconds, no zone suffix.
pub fn utc_seconds(value: &Value, report: &mut Report) {
    let parsed = value
        .as_str()
        .filter(|text| text.len() == 19)
        .and_then(|text| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S").ok());
    if parsed.is_none() {
        report.expected("a UTC timestamp like 2026-01-02T03:04:05", value);
    }
}

/// `"1767323045.123"`: seconds with exactly three decimals, sent as a string.
pub fn epoch_seconds(value: &Value, report: &mut Report) {
    if !value.as_str().is_some_and(is_epoch_seconds) {
        report.expected("a seconds string like \"1767323045.123\"", value);
    }
}

pub fn is_epoch_seconds(text: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    text.split_once('.')
        .is_some_and(|(seconds, millis)| digits(seconds) && millis.len() == 3 && digits(millis))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn person(value: &Value, report: &mut Report) {
        object(value, report, |f| {
            f.required("name", text_up_to(5));
            f.optional("tags", filled_array(text));
        });
    }

    #[test]
    fn every_problem_is_reported_with_its_place() {
        let body = json!([{ "name": "Ada" }, { "tags": ["a", 7], "age": 3 }]);
        assert_eq!(
            validate(&body, array(person)),
            [
                "[1]: missing required member \"name\"",
                "[1].tags[1]: expected a string, got 7",
                "[1]: unknown member \"age\"",
            ]
        );
    }

    #[test]
    fn a_batch_has_a_lower_and_an_upper_limit() {
        assert_eq!(
            validate(&json!([]), batch(2, text)),
            ["body: must not be empty"]
        );
        assert_eq!(
            validate(&json!(["a", "b", "c"]), batch(2, text)),
            ["body: holds 3 items, the limit is 2"]
        );
    }

    #[test]
    fn length_limits_count_characters_not_bytes() {
        assert!(validate(&json!({ "name": "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}" }), person).is_empty());
        assert_eq!(
            validate(&json!({ "name": "abcdef" }), person),
            ["name: is 6 characters long, the limit is 5"]
        );
    }

    #[test]
    fn timestamps_are_exact_about_their_format() {
        assert!(validate(&json!("2026-01-02T03:04:05"), utc_seconds).is_empty());
        for wrong in [
            "2026-01-02T03:04:05Z",
            "2026-01-02 03:04:05",
            "2026-13-02T03:04:05",
        ] {
            assert_eq!(validate(&json!(wrong), utc_seconds).len(), 1, "{wrong}");
        }
        assert!(validate(&json!("1767323045.120"), epoch_seconds).is_empty());
        for wrong in [
            json!("1767323045"),
            json!("1767323045.12"),
            json!(1767323045.123),
        ] {
            assert_eq!(validate(&wrong, epoch_seconds).len(), 1, "{wrong}");
        }
    }
}
