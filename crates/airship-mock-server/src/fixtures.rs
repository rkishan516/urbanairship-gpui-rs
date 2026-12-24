//! The default remote data. The JSON lives in `src/fixtures`, with `{{base_url}}` standing for the
//! address of the running server.

use crate::remote_data::payload;
use crate::time;
use serde_json::Value;
use std::collections::HashMap;

const REMOTE_DATA: &[(&str, &str)] = &[
    ("app_config", include_str!("fixtures/app_config.json")),
    ("feature_flags", include_str!("fixtures/feature_flags.json")),
    (
        "preference_forms",
        include_str!("fixtures/preference_forms.json"),
    ),
    (
        "in_app_messages",
        include_str!("fixtures/in_app_messages.json"),
    ),
];
const DEFERRED: &str = include_str!("fixtures/deferred.json");

pub fn remote_data(base_url: &str) -> Vec<Value> {
    let timestamp = time::utc_seconds();
    REMOTE_DATA
        .iter()
        .map(|(kind, text)| payload(kind, &timestamp, parse(text, base_url)))
        .collect()
}

/// Answers of the deferred endpoints the default remote data points at, by path.
pub fn deferred_responses(base_url: &str) -> HashMap<String, Value> {
    let Value::Object(responses) = parse(DEFERRED, base_url) else {
        return HashMap::new();
    };
    responses.into_iter().collect()
}

fn parse(text: &str, base_url: &str) -> Value {
    serde_json::from_str(&text.replace("{{base_url}}", base_url))
        .expect("the fixtures are compiled in and covered by a test")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images;
    use std::collections::BTreeSet;

    const BASE_URL: &str = "http://127.0.0.1:1";

    fn walk<'a>(value: &'a Value, visit: &mut impl FnMut(&'a Value)) {
        visit(value);
        match value {
            Value::Array(items) => items.iter().for_each(|item| walk(item, visit)),
            Value::Object(members) => members.values().for_each(|member| walk(member, visit)),
            _ => {}
        }
    }

    /// Every path on this server that the fixtures link to.
    fn linked_paths() -> BTreeSet<String> {
        let mut everything = remote_data(BASE_URL);
        everything.extend(deferred_responses(BASE_URL).into_values());
        let mut paths = BTreeSet::new();
        for value in &everything {
            walk(value, &mut |value| {
                let path = value.as_str().and_then(|text| text.strip_prefix(BASE_URL));
                paths.extend(path.map(String::from));
            });
        }
        paths
    }

    #[test]
    fn every_linked_image_exists() {
        let paths = linked_paths();
        let images: Vec<&str> = paths
            .iter()
            .filter_map(|path| path.strip_prefix("/images/"))
            .collect();
        assert!(!images.is_empty());
        for name in images {
            assert!(images::png(name).is_some(), "{name}");
        }
    }

    #[test]
    fn every_deferred_link_has_an_answer_and_the_other_way_round() {
        let linked: BTreeSet<String> = linked_paths()
            .into_iter()
            .filter(|path| path.starts_with("/deferred/"))
            .collect();
        let answered: BTreeSet<String> = deferred_responses(BASE_URL).into_keys().collect();
        assert_eq!(linked, answered);
    }

    #[test]
    fn schedules_flags_and_triggers_have_unique_ids() {
        let mut ids = BTreeSet::new();
        let mut claim = |id: &Value| {
            let id = id.as_str().unwrap().to_owned();
            assert!(ids.insert(id.clone()), "{id} is used twice");
        };
        for payload in remote_data(BASE_URL) {
            let data = &payload["data"];
            for schedule in data["in_app_messages"].as_array().into_iter().flatten() {
                claim(&schedule["id"]);
                walk(&schedule["triggers"], &mut |value| {
                    if value.get("goal").is_some() {
                        claim(&value["id"]);
                    }
                });
            }
            for flag in data["feature_flags"].as_array().into_iter().flatten() {
                claim(&flag["flag_id"]);
            }
        }
        assert!(ids.len() > 10);
    }

    #[test]
    fn a_frequency_limited_schedule_names_a_constraint_that_exists() {
        let payloads = remote_data(BASE_URL);
        let messages = payloads.iter().find(|p| p["type"] == "in_app_messages");
        let data = &messages.unwrap()["data"];
        let known: Vec<&Value> = data["frequency_constraints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|constraint| &constraint["id"])
            .collect();
        let schedules = data["in_app_messages"].as_array().unwrap().iter();
        let used: Vec<&Value> = schedules
            .filter_map(|schedule| schedule["frequency_constraint_ids"].as_array())
            .flatten()
            .collect();
        assert_eq!(used, known);
    }
}
