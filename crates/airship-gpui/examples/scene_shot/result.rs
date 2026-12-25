//! `result.json`: what the run did. The first five members are the shared format, the rest is
//! what this runner adds.

use serde::Serialize;
use serde_json::{Map, Value};
use url::Url;

use crate::args::Embedded;

pub const RUNNER: &str = "gpui-window";

/// Members that hold an address. It may lack a scheme, and then only the member tells it from any
/// other text. An action is here under every name that the SDK takes for it.
const ADDRESSES: [&str; 9] = [
    "url",
    "open_external_url_action",
    "wallet_action",
    "^u",
    "^w",
    "deep_link_action",
    "^d",
    "landing_page_action",
    "^p",
];

#[derive(Debug, Clone, Serialize)]
pub struct RunResult {
    pub flow: String,
    pub runner: &'static str,
    pub steps: Vec<StepResult>,
    pub saved: Map<String, Value>,
    pub delegate_calls: Vec<DelegateCall>,

    pub source: Value,
    pub viewport: Value,
    /// The place in the window for embedded scenes, if it has one.
    pub embedded: Option<Embedded>,
    pub background: String,
    pub color_scheme: &'static str,
    pub scale: Scale,
    pub shots: Vec<Shot>,
    /// The addresses that the scene asked its host to open. None was opened.
    pub opened: Vec<Opened>,
    /// What the scene told its host, in order.
    pub scene_events: Vec<SceneEventRecord>,
    /// Requests that did not go to the mock server: images, and pages that a scene loads.
    pub fetched: Vec<Fetched>,
    /// The pictures from disk that stood for an address.
    pub pictures: Vec<Given>,
    /// Why the run ended before its last step.
    pub stopped: Option<String>,
    /// `null` when the run had no SDK.
    pub sent_at_end: Option<SentAtEnd>,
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
pub struct Opened {
    pub t_ms: u64,
    pub url: String,
    /// Always `null`: an app gets an address and no name of a tab or a frame.
    pub target: Option<String>,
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
    /// Answered with a picture of `--picture`.
    pub from_file: bool,
    pub error: Option<String>,
}

/// A picture from disk, and how often its address was asked for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Given {
    pub url: String,
    pub file: String,
    pub asked: usize,
}

/// Whether the SDK sent what it had queued when the run ended.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SentAtEnd {
    pub ok: bool,
    pub ms: u64,
    pub error: Option<String>,
}

/// `text` as it may be printed or written to a file: without the secrets.
pub fn without(text: &str, secrets: &[&str]) -> String {
    secrets
        .iter()
        .filter(|secret| !secret.is_empty())
        .fold(text.to_owned(), |text, secret| {
            text.replace(secret, "<token>")
        })
}

/// `text` up to the scheme of the first address in it. The end of an address cannot be told, as
/// it may hold a blank, so what follows it goes too.
fn without_address(text: &str) -> &str {
    let in_a_scheme = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.');
    text.match_indices(':')
        .map(|(colon, _)| text.split_at(colon))
        .find(|(before, rest)| {
            let scheme = &before[before.trim_end_matches(in_a_scheme).len()..];
            // One letter is a drive of Windows.
            scheme.len() > 1
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && rest[1..].starts_with(|c: char| !c.is_whitespace())
        })
        .map_or(text, |(before, _)| before)
}

/// What stays of a hidden address: its scheme, or `null` when it names none.
fn scheme_of(address: &str) -> Value {
    Url::parse(address).map_or(Value::Null, |url| url.scheme().into())
}

impl RunResult {
    /// A line for each thing that failed, with the same left out as in `result.json`.
    pub fn failures(&self, secrets: &[&str], hide_urls: bool) -> Vec<String> {
        let mut shots = self.shots.iter();
        let mut lines = Vec::new();
        for step in &self.steps {
            let shot = (step.op == "shot").then(|| shots.next()).flatten();
            if step.ok {
                continue;
            }
            let op = shot.map_or(step.op.clone(), |shot| format!("shot {}", shot.name));
            let error = step.error.as_deref().unwrap_or("no reason given");
            lines.push(format!("step {} ({op}): {error}", step.index));
        }
        if let Some(end) = self.sent_at_end.as_ref().filter(|end| !end.ok) {
            let error = end.error.as_deref().unwrap_or("no reason given");
            lines.push(format!(
                "the SDK did not send everything at the end: {error}"
            ));
        }
        for line in &mut lines {
            *line = without(line, secrets);
            if hide_urls {
                *line = without_address(line).to_owned();
            }
        }
        lines
    }

    /// The text of `result.json`. `secrets` never reach it: each one is replaced where it occurs,
    /// also inside an error text or a URL. With `hide_urls`, only the scheme of an address stays,
    /// and a text that mentions one ends there.
    pub fn to_json(&self, secrets: &[&str], hide_urls: bool) -> String {
        let mut result = serde_json::to_value(self).unwrap_or_else(
            |error| serde_json::json!({"runner": RUNNER, "stopped": format!("no result: {error}")}),
        );
        change_texts(&mut result, "", &|_, text| without(text, secrets).into());
        if hide_urls {
            change_texts(&mut result, "", &|member, text| {
                if ADDRESSES.contains(&member) {
                    scheme_of(text)
                } else {
                    without_address(text).into()
                }
            });
        }
        format!("{result:#}\n")
    }
}

/// Puts something else in the place of every text. `change` gets the name of the member that
/// holds it, and the text.
fn change_texts(value: &mut Value, member: &str, change: &dyn Fn(&str, &str) -> Value) {
    match value {
        Value::String(text) => *value = change(member, text),
        Value::Array(items) => {
            for item in items {
                change_texts(item, member, change);
            }
        }
        Value::Object(members) => {
            for (name, value) in members {
                change_texts(value, name, change);
            }
        }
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
            embedded: None,
            background: "#1f2329".into(),
            color_scheme: "light",
            scale: Scale {
                display: 2.0,
                picture: 1.0,
                method: "drawn again at scale 1",
            },
            shots: Vec::new(),
            opened: Vec::new(),
            scene_events: Vec::new(),
            fetched: Vec::new(),
            pictures: Vec::new(),
            stopped: None,
            sent_at_end: Some(SentAtEnd {
                ok: false,
                ms: 10_000,
                error: Some("no answer for Bearer s3cret-token-1".into()),
            }),
        }
    }

    fn written(result: &RunResult, secrets: &[&str], hide_urls: bool) -> Value {
        serde_json::from_str(&result.to_json(secrets, hide_urls)).unwrap()
    }

    #[test]
    fn the_shared_members_have_the_shared_names() {
        let written = written(&result(), &[], false);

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
    fn a_line_for_the_terminal_loses_the_token_too() {
        let line = without(
            "the SDK did not start: Bearer s3cret-token-1 was refused (s3cret-token-1)",
            &["", "s3cret-token-1"],
        );

        assert_eq!(
            line,
            "the SDK did not start: Bearer <token> was refused (<token>)"
        );
        assert_eq!(
            without("nothing to hide", &["s3cret-token-1"]),
            "nothing to hide"
        );
    }

    #[test]
    fn the_result_says_whether_the_sdk_sent_what_it_had_at_the_end() {
        assert_eq!(
            written(&result(), &["s3cret-token-1"], false)["sent_at_end"],
            json!({"ok": false, "ms": 10_000, "error": "no answer for Bearer <token>"})
        );

        let no_sdk = RunResult {
            sent_at_end: None,
            ..result()
        };
        let written = written(&no_sdk, &[], false);
        assert!(
            written
                .as_object()
                .is_some_and(|members| members.get("sent_at_end") == Some(&Value::Null)),
            "{written}"
        );
    }

    #[test]
    fn the_token_is_not_written_wherever_it_turns_up() {
        let written = result().to_json(&["s3cret-token-1", ""], false);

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

    #[test]
    fn each_failure_is_a_line_that_names_its_step_and_its_shot() {
        let shot = |name: &str, error: Option<&str>| Shot {
            name: name.into(),
            png: None,
            tree: None,
            tree_nodes: 0,
            error: error.map(str::to_owned),
        };
        let step = |index, op: &str, error: Option<&str>| StepResult {
            index,
            op: op.into(),
            ok: error.is_none(),
            error: error.map(str::to_owned),
            ..StepResult::default()
        };
        let mut result = result();
        result.shots = vec![shot("open", None), shot("gone", Some("no tree"))];
        result.steps.extend([
            step(2, "shot", None),
            step(3, "shot", Some("no tree")),
            step(4, "wait_for", Some("no page at https://example.com/a")),
        ]);

        assert_eq!(
            result.failures(&["s3cret-token-1"], true),
            [
                "step 1 (event): the server refused Bearer <token>",
                "step 3 (shot gone): no tree",
                "step 4 (wait_for): no page at https",
                "the SDK did not send everything at the end: no answer for Bearer <token>",
            ]
        );
    }

    #[test]
    fn a_hidden_address_leaves_its_scheme_wherever_it_turns_up() {
        let opened = |url: &str| Opened {
            t_ms: 7,
            url: url.into(),
            target: None,
        };
        let event = |detail| SceneEventRecord {
            t_ms: 7,
            event: "run_actions",
            detail,
        };
        let mut result = RunResult {
            opened: vec![
                opened("https://example.com/a?user=user-1"),
                opened("mailto:user-1@example.com?subject=Need help"),
                opened("exampleapp://orders/7"),
            ],
            scene_events: vec![
                event(json!({"open_external_url_action": "https://example.com/an offer"})),
                event(json!({"share_action": "At 10:30: \"https://example.com/b\", or call"})),
            ],
            ..result()
        };
        result.steps[1].error = Some(
            "the scene cannot be drawn: there is no web view to show https://example.com/c d"
                .into(),
        );
        result.source = json!({"scene": "C:\\scenes\\modal.json", "shape": null});

        let hidden = written(&result, &[], true);

        assert_eq!(
            hidden["opened"],
            json!([
                {"t_ms": 7, "url": "https", "target": null},
                {"t_ms": 7, "url": "mailto", "target": null},
                {"t_ms": 7, "url": "exampleapp", "target": null},
            ])
        );
        assert!(!hidden.to_string().contains("example.com"), "{hidden:#}");
        assert_eq!(
            hidden["scene_events"][1]["detail"]["share_action"],
            "At 10:30: \"https"
        );
        assert_eq!(
            hidden["steps"][1]["error"],
            "the scene cannot be drawn: there is no web view to show https"
        );
        assert_eq!(hidden["source"]["scene"], "C:\\scenes\\modal.json");

        let in_full = written(&result, &[], false);
        assert_eq!(
            in_full["opened"][0]["url"],
            "https://example.com/a?user=user-1"
        );
    }

    #[test]
    fn nothing_stays_of_a_hidden_address_that_names_no_scheme() {
        let address = "/orders?user=user-1&back=https://example.com/";
        let event = |event, detail| SceneEventRecord {
            t_ms: 7,
            event,
            detail,
        };
        let result = RunResult {
            opened: vec![Opened {
                t_ms: 7,
                url: address.into(),
                target: None,
            }],
            scene_events: vec![
                event("open_url", json!({"url": address})),
                event(
                    "run_actions",
                    json!({"actions": {
                        "open_external_url_action": address,
                        "^d": address,
                        "landing_page_action": {"url": address},
                    }}),
                ),
            ],
            ..result()
        };

        let hidden = written(&result, &[], true);

        assert_eq!(
            hidden["opened"],
            json!([{"t_ms": 7, "url": null, "target": null}])
        );
        assert!(!hidden.to_string().contains("orders"), "{hidden:#}");
    }
}
