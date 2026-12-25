//! The flow file: what the run does, step by step. The format is shared with the Web SDK
//! harness and the headless runner, see `tools/scene-parity/README.md`.

use std::{fmt, time::Duration};

use serde::Deserialize;
use serde_json::{Map, Value};

/// The ops that ask something of the SDK. A run without the SDK leaves them out.
const SDK_OPS: [&str; 14] = [
    "privacy.enable",
    "privacy.disable",
    "data_collection",
    "create",
    "contact.reset",
    "contact.identify",
    "contact.attributes",
    "locale.set",
    "channel.tags",
    "channel.id",
    "iaa.paused",
    "iaa.display_delegate",
    "screen",
    "event",
];

/// The ops that are done in the window. A name that is in neither list stops the run.
const WINDOW_OPS: [&str; 8] = [
    "wait", "wait_for", "shot", "click", "drag", "wheel", "type", "key",
];

/// Used when `--scene` comes without `--flow`. A scene asks for its images when it is first
/// drawn, which is why a short wait comes before the wait for them. A scene that does not come
/// ends the run, because a picture of the empty window would pass for a picture of the scene.
const SCENE_FLOW: &str = r#"{
  "name": "scene",
  "steps": [
    {"op": "wait_for", "what": "scene", "timeout_ms": 30000, "required": true},
    {"op": "wait", "ms": 500},
    {"op": "wait_for", "what": "idle", "timeout_ms": 20000},
    {"op": "wait", "ms": 1500},
    {"op": "shot", "name": "open"}
  ]
}"#;

#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    pub name: String,
    /// `None` when the run draws a scene file without the SDK.
    pub config: Option<FlowConfig>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowConfig {
    pub app_key: String,
    pub token: String,
    /// `eu`, `us`, or the base URL of a mock server.
    pub site: String,
    pub app_version: Option<String>,
    /// As the Web SDK spells them. Absent means all.
    pub enabled_features: Option<Vec<String>>,
    #[serde(default)]
    pub in_app_automation: InAppAutomationConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InAppAutomationConfig {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub start_paused: bool,
}

impl Default for InAppAutomationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            start_paused: false,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The op as the file spells it.
    pub name: String,
    pub op: Op,
    /// Whether a failure stops the run.
    pub required: bool,
}

/// A step asks something of the SDK, or it is done in the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Sdk(SdkOp),
    Window(WindowOp),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum SdkOp {
    #[serde(rename = "privacy.enable")]
    PrivacyEnable { features: Vec<String> },
    #[serde(rename = "privacy.disable")]
    PrivacyDisable { features: Vec<String> },
    #[serde(rename = "data_collection")]
    DataCollection { enabled: bool },
    #[serde(rename = "create")]
    Create {},
    #[serde(rename = "contact.reset")]
    ContactReset {},
    #[serde(rename = "contact.identify")]
    ContactIdentify { id: String },
    #[serde(rename = "contact.attributes")]
    ContactAttributes {
        #[serde(default)]
        set: Map<String, Value>,
        #[serde(default)]
        remove: Vec<String>,
    },
    #[serde(rename = "locale.set")]
    LocaleSet {
        language: String,
        country: Option<String>,
    },
    #[serde(rename = "channel.tags")]
    ChannelTags {
        group: String,
        set: Option<Vec<String>>,
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
    #[serde(rename = "channel.id")]
    ChannelId { save_as: String },
    #[serde(rename = "iaa.paused")]
    IaaPaused { value: bool },
    #[serde(rename = "iaa.display_delegate")]
    IaaDisplayDelegate { ready: bool },
    #[serde(rename = "screen")]
    Screen { name: String },
    #[serde(rename = "event")]
    Event {
        name: String,
        value: Option<f64>,
        #[serde(default)]
        properties: Map<String, Value>,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", deny_unknown_fields)]
pub enum WindowOp {
    #[serde(rename = "wait")]
    Wait { ms: u64 },
    #[serde(rename = "wait_for")]
    WaitFor {
        what: Awaited,
        #[serde(default = "ten_seconds")]
        timeout_ms: u64,
    },
    #[serde(rename = "shot")]
    Shot { name: String },
    #[serde(rename = "click")]
    Click(Target),
    #[serde(rename = "drag")]
    Drag(Drag),
    /// One turn of the wheel. The amounts are pixels as a browser counts them: a positive `dy`
    /// shows what is further down.
    #[serde(rename = "wheel")]
    Wheel {
        at: Spot,
        #[serde(default)]
        dx: f64,
        #[serde(default = "one_notch")]
        dy: f64,
    },
    #[serde(rename = "type")]
    Type { label: String, text: String },
    #[serde(rename = "key")]
    Key { key: Key },
}

impl WindowOp {
    /// Whether the step looks into the tree of the window.
    pub fn reads_the_tree(&self) -> bool {
        matches!(
            self,
            Self::Shot { .. } | Self::Click(Target::Text { .. }) | Self::Type { .. }
        )
    }
}

fn ten_seconds() -> u64 {
    10_000
}

fn one_notch() -> f64 {
    120.
}

/// Logical pixels from the top left corner of the viewport, across and down.
pub type Spot = (f64, f64);

/// What a click goes to.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "ClickMembers")]
pub enum Target {
    /// The element with this text. `index` counts when there are several.
    Text {
        text: String,
        index: usize,
    },
    At(Spot),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClickMembers {
    text: Option<String>,
    index: Option<usize>,
    at: Option<Spot>,
}

impl TryFrom<ClickMembers> for Target {
    type Error = &'static str;

    fn try_from(members: ClickMembers) -> Result<Self, Self::Error> {
        match (members.text, members.at, members.index) {
            (Some(text), None, index) => Ok(Self::Text {
                text,
                index: index.unwrap_or_default(),
            }),
            (None, Some(at), None) => Ok(Self::At(at)),
            (None, Some(_), Some(_)) => Err("\"index\" goes with \"text\""),
            _ => Err("it needs either \"text\" or \"at\""),
        }
    }
}

/// A movement with the left button held down. The times count from the press.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "DragMembers")]
pub struct Drag {
    pub from: Spot,
    /// Where the pointer goes, and when it is there.
    pub moves: Vec<(Spot, Duration)>,
    pub release: Duration,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DragMembers {
    from: Option<Spot>,
    to: Option<Spot>,
    steps: Option<u32>,
    step_ms: Option<f64>,
    points: Option<Vec<(f64, f64, f64)>>,
    hold_ms: Option<f64>,
}

impl TryFrom<DragMembers> for Drag {
    type Error = String;

    fn try_from(members: DragMembers) -> Result<Self, Self::Error> {
        let is_stepped = members.steps.is_some() || members.step_ms.is_some();
        let (from, moves, rest) = match (members.from, members.to, members.points) {
            (Some(from), Some(to), None) => {
                let steps = members.steps.unwrap_or(20);
                if steps == 0 {
                    return Err("\"steps\" is not a whole number from 1".into());
                }
                let step_time = milliseconds("step_ms", members.step_ms.unwrap_or(20.))?;
                let part = |step: u32, from: f64, to: f64| {
                    from + (to - from) * f64::from(step) / f64::from(steps)
                };
                let moves = (1..=steps)
                    .map(|step| {
                        let at = (part(step, from.0, to.0), part(step, from.1, to.1));
                        (at, step_time.saturating_mul(step))
                    })
                    .collect();
                (from, moves, 400.)
            }
            (None, None, Some(points)) if !is_stepped => {
                if points.len() < 2 {
                    return Err("\"points\" is not a list of two or more [x, y, ms]".into());
                }
                let (x, y, first) = points[0];
                let mut due = milliseconds("points", first)?;
                let moves = points[1..]
                    .iter()
                    .map(|&(x, y, ms)| {
                        due = due.saturating_add(milliseconds("points", ms)?);
                        Ok(((x, y), due))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                ((x, y), moves, 0.)
            }
            _ => {
                return Err(
                    "it needs either \"from\" and \"to\", which \"steps\" and \"step_ms\" \
                            go with, or \"points\""
                        .into(),
                );
            }
        };
        let rest = milliseconds("hold_ms", members.hold_ms.unwrap_or(rest))?;
        let arrival = moves.last().map(|&(_, due)| due).unwrap_or_default();
        Ok(Self {
            from,
            moves,
            release: arrival.saturating_add(rest),
        })
    }
}

fn milliseconds(member: &str, ms: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(ms / 1000.)
        .map_err(|_| format!("\"{member}\" has {ms}, which is no time in milliseconds"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Awaited {
    /// No request in flight and none started for 500 ms.
    Idle,
    /// An in-app message is on screen.
    Scene,
    NoScene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Key {
    Escape,
    Enter,
    Tab,
    ArrowLeft,
    ArrowRight,
    Space,
}

/// Whether the run starts the SDK, which is what the `config` of a flow is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigUse {
    Required,
    /// The member is neither read nor filled in.
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowError {
    NotJson(String),
    /// `${NAME}` values that the environment does not have.
    Missing(Vec<String>),
    UnknownOp {
        index: usize,
        op: String,
    },
    BadStep {
        index: usize,
        op: String,
        reason: String,
    },
    Shape(String),
}

impl fmt::Display for FlowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(reason) => write!(f, "the flow is not JSON: {reason}"),
            Self::Missing(names) => write!(
                f,
                "the flow needs these values from the environment: {}",
                names.join(", ")
            ),
            Self::UnknownOp { index, op } => write!(f, "step {index}: unknown op \"{op}\""),
            Self::BadStep { index, op, reason } => write!(f, "step {index} ({op}): {reason}"),
            Self::Shape(reason) => write!(f, "the flow is not usable: {reason}"),
        }
    }
}

impl Flow {
    /// Reads a flow. `lookup` answers for the `${NAME}` in its values.
    pub fn parse(
        text: &str,
        config: ConfigUse,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, FlowError> {
        let mut file: Value =
            serde_json::from_str(text).map_err(|error| FlowError::NotJson(error.to_string()))?;
        let Some(members) = file.as_object_mut() else {
            return Err(FlowError::Shape("it is not an object".into()));
        };
        if config == ConfigUse::Ignored {
            members.remove("config");
        }
        let mut missing = Vec::new();
        fill_in(&mut file, lookup, &mut missing);
        if !missing.is_empty() {
            return Err(FlowError::Missing(missing));
        }

        let name = file["name"].as_str().unwrap_or("flow").to_owned();
        let config = match (config, file.get("config")) {
            (ConfigUse::Ignored, _) => None,
            (ConfigUse::Required, None) => {
                return Err(FlowError::Shape(
                    "it has no config, which a run with the SDK needs".into(),
                ));
            }
            (ConfigUse::Required, Some(config)) => Some(
                FlowConfig::deserialize(config)
                    .map_err(|error| FlowError::Shape(format!("config: {error}")))?,
            ),
        };
        let Some(steps) = file["steps"].as_array() else {
            return Err(FlowError::Shape("steps is not a list".into()));
        };
        let steps = steps
            .iter()
            .enumerate()
            .map(|(index, step)| Step::parse(index, step))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            name,
            config,
            steps,
        })
    }

    /// What `--scene` does when no flow is given.
    pub fn for_scene() -> Self {
        Self::parse(SCENE_FLOW, ConfigUse::Ignored, &|_| None)
            .unwrap_or_else(|error| unreachable!("the built-in flow is valid: {error}"))
    }
}

impl Step {
    fn parse(index: usize, step: &Value) -> Result<Self, FlowError> {
        let bad = |op: &str, reason: String| FlowError::BadStep {
            index,
            op: op.to_owned(),
            reason,
        };
        let Some(members) = step.as_object() else {
            return Err(bad("?", "it is not an object".into()));
        };
        let Some(name) = members.get("op").and_then(Value::as_str) else {
            return Err(bad("?", "it has no op".into()));
        };
        let is_for_window = WINDOW_OPS.contains(&name);
        if !is_for_window && !SDK_OPS.contains(&name) {
            return Err(FlowError::UnknownOp {
                index,
                op: name.to_owned(),
            });
        }
        let mut members = members.clone();
        let required = match members.remove("required") {
            None => false,
            Some(Value::Bool(required)) => required,
            Some(other) => {
                return Err(bad(name, format!("required is {other}, not true or false")));
            }
        };
        let members = Value::Object(members);
        let op = if is_for_window {
            WindowOp::deserialize(members).map(Op::Window)
        } else {
            SdkOp::deserialize(members).map(Op::Sdk)
        }
        .map_err(|error| bad(name, error.to_string()))?;
        if let Op::Window(WindowOp::Shot { name: shot }) = &op
            && !is_file_name(shot)
        {
            return Err(bad(
                name,
                format!(
                    "the name \"{shot}\" becomes a file name, so it is made of letters, digits, \
                     \".\", \"_\" and \"-\" and starts with a letter or a digit"
                ),
            ));
        }
        Ok(Self {
            name: name.to_owned(),
            required: required || matches!(op, Op::Sdk(SdkOp::Create {})),
            op,
        })
    }
}

/// Replaces every `${NAME}` in the strings of `value`. Names that `lookup` does not know end up
/// in `missing`, each once.
fn fill_in(value: &mut Value, lookup: &dyn Fn(&str) -> Option<String>, missing: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            if text.contains("${") {
                *text = fill_in_text(text, lookup, missing);
            }
        }
        Value::Array(items) => {
            for item in items {
                fill_in(item, lookup, missing);
            }
        }
        Value::Object(members) => {
            for (_, member) in members.iter_mut() {
                fill_in(member, lookup, missing);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn fill_in_text(
    text: &str,
    lookup: &dyn Fn(&str) -> Option<String>,
    missing: &mut Vec<String>,
) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let (before, placeholder) = rest.split_at(start);
        filled.push_str(before);
        let name = placeholder[2..]
            .find('}')
            .map(|end| &placeholder[2..2 + end])
            .filter(|name| is_name(name));
        let Some(name) = name else {
            filled.push_str("${");
            rest = &placeholder[2..];
            continue;
        };
        match lookup(name) {
            Some(value) => filled.push_str(&value),
            None if missing.iter().any(|known| known == name) => {}
            None => missing.push(name.to_owned()),
        }
        rest = &placeholder[name.len() + 3..];
    }
    filled.push_str(rest);
    filled
}

/// Whether a picture of this name stays inside the output folder.
pub fn is_file_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|other| other.is_ascii_alphanumeric() || matches!(other, '.' | '_' | '-'))
}

fn is_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|other| other.is_ascii_alphanumeric() || other == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: &str = r#"{
      "name": "desktop-flow",
      "config": {
        "app_key": "${AIRSHIP_APP_KEY}",
        "token": "${AIRSHIP_TOKEN}",
        "site": "${AIRSHIP_SITE}",
        "app_version": "1.0.0",
        "enabled_features": ["contacts", "tags_and_attributes"],
        "in_app_automation": {"enabled": true, "start_paused": true}
      },
      "steps": [
        {"op": "privacy.disable", "features": ["push", "analytics", "in_app_automation", "feature_flags"]},
        {"op": "privacy.enable", "features": ["contacts", "tags_and_attributes"]},
        {"op": "create"},
        {"op": "contact.reset"},
        {"op": "contact.identify", "id": "${TEST_USER}"},
        {"op": "contact.attributes", "set": {"email": "someone@example.com"}, "remove": []},
        {"op": "locale.set", "language": "en", "country": "GB"},
        {"op": "channel.tags", "group": "device", "set": ["desktop", "windows"]},
        {"op": "channel.id", "save_as": "channel_id"},
        {"op": "iaa.display_delegate", "ready": true},
        {"op": "iaa.paused", "value": false},
        {"op": "screen", "name": "home"},
        {"op": "event", "name": "app_opened", "value": null, "properties": {"app_version": "1.0.0"}},
        {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
        {"op": "wait_for", "what": "scene", "timeout_ms": 10000},
        {"op": "shot", "name": "scene-open"},
        {"op": "click", "text": "Continue"},
        {"op": "type", "label": "Email", "text": "someone@example.com"},
        {"op": "key", "key": "Escape"},
        {"op": "wait", "ms": 500},
        {"op": "data_collection", "enabled": false},
        {"op": "privacy.disable", "features": ["all"]},
        {"op": "drag", "from": [400, 300], "to": [100, 300]},
        {"op": "wheel", "at": [240, 300]}
      ]
    }"#;

    fn environment(name: &str) -> Option<String> {
        let value = match name {
            "AIRSHIP_APP_KEY" => "app-key-1",
            "AIRSHIP_TOKEN" => "token-1",
            "AIRSHIP_SITE" => "http://127.0.0.1:4010",
            "TEST_USER" => "user-1",
            _ => return None,
        };
        Some(value.to_owned())
    }

    fn steps(json: &str) -> Result<Flow, FlowError> {
        let text = format!(r#"{{"name": "t", "steps": {json}}}"#);
        Flow::parse(&text, ConfigUse::Ignored, &|_| None)
    }

    #[test]
    fn reads_every_op_of_the_shared_example() {
        let flow = Flow::parse(DESKTOP, ConfigUse::Required, &environment).unwrap();

        assert_eq!(flow.name, "desktop-flow");
        let names: Vec<&str> = flow.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(names.len(), 24);
        for op in SDK_OPS.iter().chain(&WINDOW_OPS) {
            assert!(names.contains(op), "{op} is missing from {names:?}");
        }
        assert_eq!(
            flow.steps[14].op,
            Op::Window(WindowOp::WaitFor {
                what: Awaited::Scene,
                timeout_ms: 10_000
            })
        );
        assert_eq!(
            flow.steps[16].op,
            Op::Window(WindowOp::Click(Target::Text {
                text: "Continue".into(),
                index: 0
            }))
        );
        assert_eq!(
            flow.steps[18].op,
            Op::Window(WindowOp::Key { key: Key::Escape })
        );
    }

    #[test]
    fn a_step_is_for_the_sdk_or_for_the_window() {
        let flow = Flow::parse(DESKTOP, ConfigUse::Required, &environment).unwrap();

        let for_the_window: Vec<&str> = flow
            .steps
            .iter()
            .filter(|step| matches!(step.op, Op::Window(_)))
            .map(|step| step.name.as_str())
            .collect();
        assert_eq!(
            for_the_window,
            [
                "wait_for", "wait_for", "shot", "click", "type", "key", "wait", "drag", "wheel"
            ]
        );
    }

    #[test]
    fn fills_in_values_from_the_environment() {
        let flow = Flow::parse(DESKTOP, ConfigUse::Required, &environment).unwrap();

        let config = flow.config.unwrap();
        assert_eq!(config.app_key, "app-key-1");
        assert_eq!(config.token, "token-1");
        assert_eq!(config.site, "http://127.0.0.1:4010");
        assert_eq!(config.app_version.as_deref(), Some("1.0.0"));
        assert!(config.in_app_automation.start_paused);
        assert_eq!(
            flow.steps[4].op,
            Op::Sdk(SdkOp::ContactIdentify {
                id: "user-1".into()
            })
        );
    }

    #[test]
    fn refuses_a_flow_whose_values_are_not_in_the_environment() {
        let only_key = |name: &str| (name == "AIRSHIP_APP_KEY").then(|| "app-key-1".to_owned());

        let error = Flow::parse(DESKTOP, ConfigUse::Required, &only_key).unwrap_err();

        assert_eq!(
            error,
            FlowError::Missing(vec![
                "AIRSHIP_TOKEN".into(),
                "AIRSHIP_SITE".into(),
                "TEST_USER".into()
            ])
        );
        assert!(error.to_string().contains("AIRSHIP_TOKEN, AIRSHIP_SITE"));
    }

    #[test]
    fn a_scene_run_neither_reads_nor_fills_in_the_config() {
        let user = |name: &str| (name == "TEST_USER").then(|| "user-1".to_owned());

        let flow = Flow::parse(DESKTOP, ConfigUse::Ignored, &user).unwrap();

        assert_eq!(flow.config, None);
        assert_eq!(flow.steps.len(), 24);
    }

    #[test]
    fn an_sdk_run_needs_a_config() {
        let text = r#"{"name": "t", "steps": [{"op": "create"}]}"#;

        let error = Flow::parse(text, ConfigUse::Required, &|_| None).unwrap_err();

        assert!(matches!(error, FlowError::Shape(_)), "{error}");
        assert!(error.to_string().contains("config"), "{error}");
    }

    #[test]
    fn an_unknown_op_is_named_with_its_step() {
        let error =
            steps(r#"[{"op": "wait", "ms": 1}, {"op": "contact.forget", "id": "a"}]"#).unwrap_err();

        assert_eq!(
            error,
            FlowError::UnknownOp {
                index: 1,
                op: "contact.forget".into()
            }
        );
        assert_eq!(error.to_string(), "step 1: unknown op \"contact.forget\"");
    }

    #[test]
    fn a_step_without_an_op_is_an_error() {
        let error = steps(r#"[{"ms": 1}]"#).unwrap_err();

        assert!(
            matches!(error, FlowError::BadStep { index: 0, .. }),
            "{error}"
        );
    }

    #[test]
    fn a_misspelt_member_is_an_error_and_not_a_default() {
        let error = steps(r#"[{"op": "wait_for", "what": "scene", "timout_ms": 5}]"#).unwrap_err();

        assert!(
            error.to_string().starts_with("step 0 (wait_for): "),
            "{error}"
        );
        assert!(error.to_string().contains("timout_ms"), "{error}");

        let error = steps(r#"[{"op": "create", "now": true}]"#).unwrap_err();
        assert!(
            error.to_string().starts_with("step 0 (create): "),
            "{error}"
        );
    }

    #[test]
    fn a_key_outside_the_format_is_an_error() {
        let error = steps(r#"[{"op": "key", "key": "F5"}]"#).unwrap_err();

        assert!(error.to_string().starts_with("step 0 (key): "), "{error}");
    }

    #[test]
    fn only_create_and_marked_steps_stop_the_run() {
        let flow = steps(
            r#"[{"op": "create"}, {"op": "wait", "ms": 1},
                {"op": "shot", "name": "open", "required": true}]"#,
        )
        .unwrap();

        let required: Vec<bool> = flow.steps.iter().map(|step| step.required).collect();
        assert_eq!(required, [true, false, true]);
    }

    #[test]
    fn members_left_out_take_the_documented_defaults() {
        let flow = steps(
            r#"[{"op": "wait_for", "what": "no_scene"}, {"op": "event", "name": "show_scene"},
                {"op": "click", "text": "OK", "index": 2},
                {"op": "channel.tags", "group": "device", "add": ["a"], "remove": ["b"]},
                {"op": "wheel", "at": [240, 300.5]}]"#,
        )
        .unwrap();

        assert_eq!(
            flow.steps[0].op,
            Op::Window(WindowOp::WaitFor {
                what: Awaited::NoScene,
                timeout_ms: 10_000
            })
        );
        assert_eq!(
            flow.steps[1].op,
            Op::Sdk(SdkOp::Event {
                name: "show_scene".into(),
                value: None,
                properties: Map::new()
            })
        );
        assert_eq!(
            flow.steps[2].op,
            Op::Window(WindowOp::Click(Target::Text {
                text: "OK".into(),
                index: 2
            }))
        );
        assert_eq!(
            flow.steps[3].op,
            Op::Sdk(SdkOp::ChannelTags {
                group: "device".into(),
                set: None,
                add: vec!["a".into()],
                remove: vec!["b".into()]
            })
        );
        assert_eq!(
            flow.steps[4].op,
            Op::Window(WindowOp::Wheel {
                at: (240., 300.5),
                dx: 0.,
                dy: 120.
            })
        );
    }

    fn drag(members: &str) -> Drag {
        let flow = steps(&format!(r#"[{{"op": "drag", {members}}}]"#)).unwrap();
        match &flow.steps[0].op {
            Op::Window(WindowOp::Drag(drag)) => drag.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn ms(time: u64) -> Duration {
        Duration::from_millis(time)
    }

    #[test]
    fn a_straight_drag_goes_in_equal_parts_and_rests_at_its_end() {
        let told =
            r#""from": [400, 300], "to": [100, 330], "steps": 3, "step_ms": 50, "hold_ms": 200"#;
        assert_eq!(
            drag(told),
            Drag {
                from: (400., 300.),
                moves: vec![
                    ((300., 310.), ms(50)),
                    ((200., 320.), ms(100)),
                    ((100., 330.), ms(150)),
                ],
                release: ms(350),
            }
        );

        let drag = drag(r#""from": [400, 300], "to": [100, 300]"#);
        assert_eq!(drag.moves.len(), 20);
        assert_eq!(drag.moves[0], ((385., 300.), ms(20)));
        assert_eq!(drag.moves[19], ((100., 300.), ms(400)));
        assert_eq!(drag.release, ms(800));
    }

    #[test]
    fn a_drag_with_a_shape_adds_the_time_of_its_first_point_to_the_first_move() {
        let points = r#""points": [[400, 300, 100], [300, 300, 50], [250, 310, 16]]"#;
        assert_eq!(
            drag(points),
            Drag {
                from: (400., 300.),
                moves: vec![((300., 300.), ms(150)), ((250., 310.), ms(166))],
                release: ms(166),
            }
        );
        assert_eq!(
            drag(&format!(r#"{points}, "hold_ms": 30"#)).release,
            ms(196)
        );
    }

    #[test]
    fn a_step_for_the_pointer_says_what_is_wrong_with_it() {
        for (step, wanted) in [
            (r#"{"op": "click"}"#, r#"either "text" or "at""#),
            (
                r#"{"op": "click", "text": "OK", "at": [1, 2]}"#,
                r#"either "text" or "at""#,
            ),
            (
                r#"{"op": "click", "at": [1, 2], "index": 1}"#,
                r#""index" goes with "text""#,
            ),
            (r#"{"op": "click", "at": [1]}"#, "tuple of size 2"),
            (r#"{"op": "click", "on": [1, 2]}"#, "on"),
            (r#"{"op": "wheel", "dy": 5}"#, "at"),
            (r#"{"op": "drag", "from": [1, 2]}"#, r#"or "points""#),
            (
                r#"{"op": "drag", "from": [1, 2], "to": [3, 4], "points": [[1, 2, 3], [4, 5, 6]]}"#,
                r#"or "points""#,
            ),
            (
                r#"{"op": "drag", "points": [[1, 2, 3], [4, 5, 6]], "steps": 2}"#,
                r#"or "points""#,
            ),
            (
                r#"{"op": "drag", "points": [[1, 2, 3]]}"#,
                "two or more [x, y, ms]",
            ),
            (r#"{"op": "drag", "points": []}"#, "two or more [x, y, ms]"),
            (
                r#"{"op": "drag", "from": [1, 2], "to": [3, 4], "steps": 0}"#,
                r#""steps" is not a whole number from 1"#,
            ),
            (
                r#"{"op": "drag", "from": [1, 2], "to": [3, 4], "hold_ms": -5}"#,
                r#""hold_ms" has -5"#,
            ),
            (
                r#"{"op": "drag", "points": [[1, 2, 30], [4, 5, -6]]}"#,
                r#""points" has -6"#,
            ),
            (
                r#"{"op": "drag", "from": [1, 2], "to": [3, 4], "speed": 2}"#,
                "speed",
            ),
        ] {
            let error = steps(&format!("[{step}]")).unwrap_err().to_string();
            assert!(error.starts_with("step 0 ("), "{step}: {error}");
            assert!(error.contains(wanted), "{step}: {error}");
        }
    }

    #[test]
    fn text_that_only_looks_like_a_name_is_kept() {
        let flow =
            steps(r#"[{"op": "type", "label": "Price", "text": "$5 or ${ or ${a b}"}]"#).unwrap();

        assert_eq!(
            flow.steps[0].op,
            Op::Window(WindowOp::Type {
                label: "Price".into(),
                text: "$5 or ${ or ${a b}".into()
            })
        );
    }

    #[test]
    fn the_flow_for_a_scene_file_waits_for_the_scene_and_its_images_and_takes_one_picture() {
        let flow = Flow::for_scene();

        let awaited: Vec<Awaited> = flow
            .steps
            .iter()
            .filter_map(|step| match step.op {
                Op::Window(WindowOp::WaitFor { what, .. }) => Some(what),
                _ => None,
            })
            .collect();
        assert_eq!(awaited, [Awaited::Scene, Awaited::Idle]);
        let shots: Vec<usize> = (0..flow.steps.len())
            .filter(|&index| matches!(flow.steps[index].op, Op::Window(WindowOp::Shot { .. })))
            .collect();
        assert_eq!(shots, [flow.steps.len() - 1], "one picture, at the end");
        assert_eq!(
            flow.steps[shots[0]].op,
            Op::Window(WindowOp::Shot {
                name: "open".into()
            })
        );
    }

    #[test]
    fn a_shot_is_named_like_a_file_in_the_output_folder() {
        for name in ["../outside", "a/b", "c:\\x", "", "tree me", "."] {
            let text = serde_json::json!([{"op": "shot", "name": name}]).to_string();
            let error = steps(&text).unwrap_err();
            assert!(
                error.to_string().starts_with("step 0 (shot): "),
                "{name}: {error}"
            );
        }
        assert!(steps(r#"[{"op": "shot", "name": "scene-open_2.dark"}]"#).is_ok());
    }

    #[test]
    fn text_that_is_not_json_is_refused() {
        let error = Flow::parse("steps: []", ConfigUse::Ignored, &|_| None).unwrap_err();

        assert!(matches!(error, FlowError::NotJson(_)), "{error}");
    }
}
