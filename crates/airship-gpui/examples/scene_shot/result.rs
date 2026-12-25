//! `result.json`: what the run did. The first five members are the shared format, the rest is
//! what this runner adds.

use serde::Serialize;
use serde_json::{Map, Value};

pub const RUNNER: &str = "gpui-window";

#[derive(Debug, Clone, Serialize)]
pub struct RunResult {
    pub flow: String,
    pub runner: &'static str,
    pub steps: Vec<StepResult>,
    pub saved: Map<String, Value>,
    pub delegate_calls: Vec<DelegateCall>,

    pub source: Value,
    pub viewport: Value,
    pub background: String,
    pub scheme: &'static str,
    pub scale: Scale,
    pub shots: Vec<Shot>,
    /// What the scene told its host, in order.
    pub scene_events: Vec<SceneEventRecord>,
    /// Requests that did not go to the mock server: images, and pages that a scene loads.
    pub fetched: Vec<Fetched>,
    /// Why the run ended before its last step.
    pub stopped: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StepResult {
    pub index: usize,
    pub op: String,
    pub ok: bool,
    pub ms: u64,
    pub skipped: bool,
    pub error: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DelegateCall {
    pub t_ms: u64,
    /// As the Web SDK names the callback.
    pub callback: &'static str,
    pub message_id: String,
    /// What `isMessageReadyToDisplay` answered. `null` for the other callbacks.
    pub answer: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scale {
    /// The scale of the display the window is on.
    pub display: f32,
    /// The scale the pictures are drawn at.
    pub picture: f32,
    pub method: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shot {
    pub name: String,
    pub png: Option<String>,
    pub tree: Option<String>,
    pub tree_nodes: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SceneEventRecord {
    pub t_ms: u64,
    pub event: &'static str,
    pub detail: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fetched {
    pub url: String,
    pub ok: bool,
    pub status: Option<u16>,
    pub bytes: usize,
    pub from_cache: bool,
    pub error: Option<String>,
}

impl RunResult {
    /// The text of `result.json`. `secrets` never reach it: each one is replaced where it occurs,
    /// also inside an error text or a URL.
    pub fn to_json(&self, secrets: &[&str]) -> String {
        let mut result = serde_json::to_value(self).unwrap_or_else(
            |error| serde_json::json!({"runner": RUNNER, "stopped": format!("no result: {error}")}),
        );
        hide(&mut result, secrets);
        format!("{result:#}\n")
    }
}

fn hide(value: &mut Value, secrets: &[&str]) {
    match value {
        Value::String(text) => {
            for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
                if text.contains(secret) {
                    *text = text.replace(secret, "<token>");
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| hide(item, secrets)),
        Value::Object(members) => members
            .values_mut()
            .for_each(|member| hide(member, secrets)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn result() -> RunResult {
        RunResult {
            flow: "scene".into(),
            runner: RUNNER,
            steps: vec![
                StepResult {
                    index: 0,
                    op: "create".into(),
                    ok: true,
                    ms: 12,
                    ..StepResult::default()
                },
                StepResult {
                    index: 1,
                    op: "event".into(),
                    ok: false,
                    ms: 3,
                    error: Some("the server refused Bearer s3cret-token-1".into()),
                    ..StepResult::default()
                },
            ],
            saved: Map::from_iter([("channel".to_owned(), json!("c-1"))]),
            delegate_calls: vec![DelegateCall {
                t_ms: 40,
                callback: "isMessageReadyToDisplay",
                message_id: "m-1".into(),
                answer: Some(true),
            }],
            source: json!({"mock": "http://127.0.0.1:4010/?t=s3cret-token-1"}),
            viewport: json!({"w": 480, "h": 640}),
            background: "#1f2329".into(),
            scheme: "light",
            scale: Scale {
                display: 2.0,
                picture: 1.0,
                method: "drawn again at scale 1",
            },
            shots: Vec::new(),
            scene_events: Vec::new(),
            fetched: Vec::new(),
            stopped: None,
        }
    }

    #[test]
    fn the_shared_members_have_the_shared_names() {
        let written: Value = serde_json::from_str(&result().to_json(&[])).unwrap();

        assert_eq!(written["flow"], "scene");
        assert_eq!(written["runner"], "gpui-window");
        assert_eq!(
            written["steps"][0],
            json!({"index": 0, "op": "create", "ok": true, "ms": 12, "skipped": false, "error": null, "note": null})
        );
        assert_eq!(written["saved"], json!({"channel": "c-1"}));
        assert_eq!(
            written["delegate_calls"][0],
            json!({"t_ms": 40, "callback": "isMessageReadyToDisplay", "message_id": "m-1", "answer": true})
        );
    }

    #[test]
    fn the_token_is_not_written_wherever_it_turns_up() {
        let written = result().to_json(&["s3cret-token-1", ""]);

        assert!(!written.contains("s3cret-token-1"), "{written}");
        let written: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(
            written["steps"][1]["error"],
            "the server refused Bearer <token>"
        );
        assert_eq!(
            written["source"]["mock"],
            "http://127.0.0.1:4010/?t=<token>"
        );
        assert_eq!(written["flow"], "scene");
    }
}
