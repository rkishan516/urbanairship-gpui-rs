//! The flow file: what to run. It is read and checked as a whole before anything is sent.

use std::{collections::BTreeSet, time::Duration};

use airship::{AttributeValue, Feature, FeatureSet, Locale, Scope, Site};
use serde_json::{Map, Value};
use url::Url;

use super::secret::Secret;

const CONFIG_MEMBERS: [&str; 6] = [
    "app_key",
    "token",
    "site",
    "app_version",
    "enabled_features",
    "in_app_automation",
];
const APP_KEY_LENGTH: usize = 22;
const DEFAULT_WAIT_FOR: Duration = Duration::from_secs(10);

pub struct Flow {
    pub name: String,
    pub settings: Settings,
    pub steps: Vec<Step>,
    /// What the reader of a run should know about the file.
    pub notes: Vec<String>,
}

pub struct Settings {
    pub app_key: String,
    pub token: String,
    pub site: Site,
    /// The site in words that may be printed.
    pub site_label: String,
    pub app_version: Option<String>,
    pub enabled_features: Option<FeatureSet>,
    pub is_in_app_enabled: Option<bool>,
    pub starts_paused: Option<bool>,
}

pub struct Step {
    pub op: String,
    pub action: Action,
    /// The run stops when this step fails.
    pub is_required: bool,
}

pub enum Action {
    PrivacyEnable(FeatureSet),
    PrivacyDisable(FeatureSet),
    DataCollection(bool),
    Create,
    ContactReset,
    ContactIdentify(String),
    ContactTags(Vec<TagEdit>),
    ContactAttributes(AttributeEdit),
    ContactSubscriptions {
        scope: Scope,
        edit: ListEdit,
    },
    LocaleSet(Locale),
    ChannelTags(Vec<TagEdit>),
    ChannelAttributes(AttributeEdit),
    ChannelSubscriptions(ListEdit),
    ChannelId {
        save_as: String,
    },
    Paused(bool),
    DisplayDelegate {
        is_ready: bool,
    },
    Screen(String),
    Event {
        name: String,
        value: Option<f64>,
        properties: Map<String, Value>,
        transaction_id: Option<String>,
        interaction_type: Option<String>,
        interaction_id: Option<String>,
    },
    Identifiers {
        add: Vec<(String, String)>,
        remove: Vec<String>,
    },
    FlagGet(String),
    FlagInteraction(String),
    PreferenceCenterList,
    PreferenceCenterGet(String),
    Wait(Duration),
    WaitFor {
        what: Awaited,
        timeout: Duration,
    },
    /// Needs a window, which this tool does not have.
    Window,
}

/// The edit of one tag group.
pub struct TagEdit {
    pub group: String,
    pub set: Option<Vec<String>>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

pub struct AttributeEdit {
    pub set: Vec<(String, AttributeValue)>,
    pub remove: Vec<String>,
}

pub struct ListEdit {
    pub subscribe: Vec<String>,
    pub unsubscribe: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Awaited {
    Idle,
    Scene,
    NoScene,
}

/// Reads a flow. `env` gives the values for `${NAME}`, and `secret` learns the credentials among
/// them, because an error may repeat a value.
pub fn parse(
    text: &str,
    env: &dyn Fn(&str) -> Option<String>,
    secret: &Secret,
) -> Result<Flow, String> {
    let mut document: Value =
        serde_json::from_str(text).map_err(|error| format!("the flow is not JSON: {error}"))?;
    let env = |name: &str| env(name).inspect(|value| secret.learn_variable(name, value));
    let mut missing = BTreeSet::new();
    fill(&mut document, &env, &mut missing);
    if let Some(token) = document["config"]["token"].as_str() {
        secret.learn_token(token);
    }
    if !missing.is_empty() {
        let names: Vec<String> = missing.into_iter().collect();
        return Err(format!(
            "the flow names environment variables that are not set or empty: {}",
            names.join(", ")
        ));
    }
    read(&document)
}

fn fill(value: &mut Value, env: &dyn Fn(&str) -> Option<String>, missing: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => *text = filled(text, env, missing),
        Value::Array(items) => {
            for item in items {
                fill(item, env, missing);
            }
        }
        Value::Object(members) => {
            for member in members.values_mut() {
                fill(member, env, missing);
            }
        }
        _ => {}
    }
}

/// Replaces every `${NAME}`. What a variable holds is not read for more names.
fn filled(
    text: &str,
    env: &dyn Fn(&str) -> Option<String>,
    missing: &mut BTreeSet<String>,
) -> String {
    let mut filled = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let after = &rest[start + 2..];
        let name = after.find('}').map(|end| &after[..end]);
        match name.filter(|name| is_variable_name(name)) {
            Some(name) => {
                filled.push_str(&rest[..start]);
                match env(name).filter(|value| !value.is_empty()) {
                    Some(value) => filled.push_str(&value),
                    None => {
                        missing.insert(name.to_owned());
                    }
                }
                rest = &after[name.len() + 1..];
            }
            None => {
                filled.push_str(&rest[..start + 2]);
                rest = after;
            }
        }
    }
    filled.push_str(rest);
    filled
}

fn is_variable_name(name: &str) -> bool {
    let mut letters = name.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && letters.all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
}

fn read(document: &Value) -> Result<Flow, String> {
    let flow = Members::of(document).ok_or("the flow is not an object")?;
    let config = flow.0.get("config").and_then(Members::of);
    let config = config.ok_or("the flow has no `config` object")?;
    let steps = flow.0.get("steps").and_then(Value::as_array);
    let steps = steps.ok_or("the flow has no `steps` list")?;
    let mut notes = Vec::new();
    let unknown: Vec<&str> = config
        .0
        .keys()
        .map(String::as_str)
        .filter(|name| !CONFIG_MEMBERS.contains(name))
        .collect();
    if !unknown.is_empty() {
        notes.push(format!(
            "config members this tool has no use for: {}",
            unknown.join(", ")
        ));
    }
    Ok(Flow {
        name: flow.text("name").unwrap_or_else(|_| "flow".to_owned()),
        settings: settings(&config).map_err(|error| format!("config: {error}"))?,
        steps: steps
            .iter()
            .enumerate()
            .map(|(index, step)| self::step(step).map_err(|error| format!("step {index}: {error}")))
            .collect::<Result<_, _>>()?,
        notes,
    })
}

fn settings(config: &Members) -> Result<Settings, String> {
    let (site, site_label) = site(&config.text("site")?)?;
    let in_app = config.0.get("in_app_automation").and_then(Members::of);
    let in_app_flag = |name: &str| match &in_app {
        Some(in_app) => in_app.flag(name),
        None => Ok(None),
    };
    Ok(Settings {
        app_key: app_key(config.text("app_key")?)?,
        token: config.text("token")?,
        site,
        site_label,
        app_version: config.optional_text("app_version")?,
        enabled_features: config
            .texts("enabled_features")?
            .map(|names| features(&names))
            .transpose()?,
        is_in_app_enabled: in_app_flag("enabled")?,
        starts_paused: in_app_flag("start_paused")?,
    })
}

/// What has another shape may be the token, so the error does not repeat it.
fn app_key(key: String) -> Result<String, String> {
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
    if key.len() == APP_KEY_LENGTH && key.bytes().all(is_allowed) {
        Ok(key)
    } else {
        Err(format!(
            "`app_key` must have {APP_KEY_LENGTH} characters of A-Z a-z 0-9 _ -"
        ))
    }
}

/// `eu`, `us`, or the address of a mock server. Anything else may be the token, so the error
/// does not repeat it.
fn site(name: &str) -> Result<(Site, String), String> {
    match name {
        "eu" => Ok((Site::Eu, "eu".to_owned())),
        "us" => Ok((Site::Us, "us".to_owned())),
        address => match Url::parse(address) {
            Ok(url) if ["http", "https"].contains(&url.scheme()) && url.has_host() => {
                let label = format!("mock server at {}", url.origin().ascii_serialization());
                Ok((Site::Custom(url), label))
            }
            _ => Err("`site` must be eu, us or the address of a mock server".to_owned()),
        },
    }
}

/// Feature names as the Web SDK spells them, plus `all` and `none`.
fn features(names: &[String]) -> Result<FeatureSet, String> {
    let mut features = FeatureSet::new();
    for name in names {
        match name.as_str() {
            "all" => features.extend(Feature::ALL),
            "none" => {}
            name => match Feature::ALL.into_iter().find(|it| it.as_str() == name) {
                Some(feature) => {
                    features.insert(feature);
                }
                None => return Err(format!("unknown feature {name:?}")),
            },
        }
    }
    Ok(features)
}

fn step(value: &Value) -> Result<Step, String> {
    let step = Members::of(value).ok_or("a step must be an object")?;
    let op = step.text("op")?;
    let action = action(&op, &step).map_err(|error| format!("{op}: {error}"))?;
    Ok(Step {
        // Without a channel nothing after it can work.
        is_required: matches!(action, Action::Create) || step.flag("required")? == Some(true),
        action,
        op,
    })
}

fn action(op: &str, step: &Members) -> Result<Action, String> {
    Ok(match op {
        "privacy.enable" => Action::PrivacyEnable(features(&step.required_texts("features")?)?),
        "privacy.disable" => Action::PrivacyDisable(features(&step.required_texts("features")?)?),
        "data_collection" => Action::DataCollection(step.required_flag("enabled")?),
        "create" => Action::Create,
        "contact.reset" => Action::ContactReset,
        "contact.identify" => Action::ContactIdentify(step.text("id")?),
        "contact.tags" => Action::ContactTags(tag_edits(step)?),
        "contact.attributes" => Action::ContactAttributes(attribute_edit(step)?),
        "contact.subscriptions" => Action::ContactSubscriptions {
            scope: step
                .text("scope")?
                .parse()
                .map_err(|error: airship::Error| error.to_string())?,
            edit: list_edit(step)?,
        },
        "locale.set" => {
            let language = step.text("language")?;
            let tag = match step.optional_text("country")? {
                Some(country) => format!("{language}-{country}"),
                None => language,
            };
            let locale = tag.parse().map_err(|error| format!("{error}"))?;
            Action::LocaleSet(locale)
        }
        "channel.tags" => Action::ChannelTags(tag_edits(step)?),
        "channel.attributes" => Action::ChannelAttributes(attribute_edit(step)?),
        "channel.subscriptions" => Action::ChannelSubscriptions(list_edit(step)?),
        "channel.id" => Action::ChannelId {
            save_as: step
                .optional_text("save_as")?
                .unwrap_or_else(|| "channel_id".to_owned()),
        },
        "iaa.paused" => Action::Paused(step.required_flag("value")?),
        "iaa.display_delegate" => Action::DisplayDelegate {
            is_ready: step.flag("ready")?.unwrap_or(true),
        },
        "screen" => Action::Screen(step.text("name")?),
        "event" => Action::Event {
            name: step.text("name")?,
            value: step.number("value")?,
            properties: match step.0.get("properties") {
                None | Some(Value::Null) => Map::new(),
                Some(Value::Object(properties)) => properties.clone(),
                Some(_) => return Err("`properties` must be an object".into()),
            },
            transaction_id: step.optional_text("transaction_id")?,
            interaction_type: step.optional_text("interaction_type")?,
            interaction_id: step.optional_text("interaction_id")?,
        },
        "identifiers" => Action::Identifiers {
            add: match step.0.get("add") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Object(add)) => add
                    .iter()
                    .map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                    .collect::<Option<_>>()
                    .ok_or("`add` must hold texts")?,
                Some(_) => return Err("`add` must be an object of keys and texts".into()),
            },
            remove: step.texts("remove")?.unwrap_or_default(),
        },
        "flag.get" => Action::FlagGet(step.text("name")?),
        "flag.interaction" => Action::FlagInteraction(step.text("name")?),
        "preference_center.list" => Action::PreferenceCenterList,
        "preference_center.get" => Action::PreferenceCenterGet(step.text("id")?),
        "wait" => {
            let ms = step.number("ms")?.ok_or("`ms` is missing")?;
            Action::Wait(milliseconds(ms, "ms")?)
        }
        "wait_for" => Action::WaitFor {
            what: match step.text("what")?.as_str() {
                "idle" => Awaited::Idle,
                "scene" => Awaited::Scene,
                "no_scene" => Awaited::NoScene,
                other => return Err(format!("cannot wait for {other:?}")),
            },
            timeout: match step.number("timeout_ms")? {
                Some(ms) => milliseconds(ms, "timeout_ms")?,
                None => DEFAULT_WAIT_FOR,
            },
        },
        "shot" | "click" | "type" | "key" | "drag" | "wheel" => Action::Window,
        unknown => return Err(format!("unknown op {unknown:?}")),
    })
}

/// One group as members of the step, or several as `groups`.
fn tag_edits(step: &Members) -> Result<Vec<TagEdit>, String> {
    let edit = |group: String, members: &Members| {
        Ok(TagEdit {
            group,
            set: members.texts("set")?,
            add: members.texts("add")?.unwrap_or_default(),
            remove: members.texts("remove")?.unwrap_or_default(),
        })
    };
    match step.0.get("groups") {
        None | Some(Value::Null) => Ok(vec![edit(step.text("group")?, step)?]),
        Some(Value::Object(groups)) => groups
            .iter()
            .map(|(group, value)| {
                let members = Members::of(value);
                let members =
                    members.ok_or_else(|| format!("group {group:?} must be an object"))?;
                edit(group.clone(), &members)
            })
            .collect(),
        Some(_) => Err("`groups` must be an object".into()),
    }
}

fn attribute_edit(step: &Members) -> Result<AttributeEdit, String> {
    Ok(AttributeEdit {
        set: attributes(step)?,
        remove: step.texts("remove")?.unwrap_or_default(),
    })
}

fn list_edit(step: &Members) -> Result<ListEdit, String> {
    Ok(ListEdit {
        subscribe: step.texts("subscribe")?.unwrap_or_default(),
        unsubscribe: step.texts("unsubscribe")?.unwrap_or_default(),
    })
}

fn attributes(step: &Members) -> Result<Vec<(String, AttributeValue)>, String> {
    let set = match step.0.get("set") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Object(set)) => set,
        Some(_) => return Err("`set` must be an object of attribute names and values".into()),
    };
    set.iter()
        .map(|(name, value)| {
            let value = match value {
                Value::String(text) => AttributeValue::String(text.clone()),
                Value::Number(number) => {
                    AttributeValue::Number(number.as_f64().unwrap_or(f64::NAN))
                }
                _ => return Err(format!("attribute {name:?} must be text or a number")),
            };
            Ok((name.clone(), value))
        })
        .collect()
}

fn milliseconds(ms: f64, name: &str) -> Result<Duration, String> {
    Duration::try_from_secs_f64(ms / 1000.0).map_err(|_| format!("`{name}` must not be negative"))
}

/// The members of an object, read with errors that name them.
struct Members<'a>(&'a Map<String, Value>);

impl<'a> Members<'a> {
    fn of(value: &'a Value) -> Option<Self> {
        value.as_object().map(Self)
    }

    fn text(&self, name: &str) -> Result<String, String> {
        self.optional_text(name)?
            .filter(|text| !text.is_empty())
            .ok_or_else(|| format!("`{name}` is missing"))
    }

    fn optional_text(&self, name: &str) -> Result<Option<String>, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("`{name}` must be text")),
        }
    }

    fn flag(&self, name: &str) -> Result<Option<bool>, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(flag)) => Ok(Some(*flag)),
            Some(_) => Err(format!("`{name}` must be true or false")),
        }
    }

    fn required_flag(&self, name: &str) -> Result<bool, String> {
        self.flag(name)?
            .ok_or_else(|| format!("`{name}` is missing"))
    }

    fn number(&self, name: &str) -> Result<Option<f64>, String> {
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(number)) => Ok(number.as_f64()),
            Some(_) => Err(format!("`{name}` must be a number")),
        }
    }

    fn texts(&self, name: &str) -> Result<Option<Vec<String>>, String> {
        let wrong = || format!("`{name}` must be a list of texts");
        match self.0.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned).ok_or_else(wrong))
                .collect::<Result<_, _>>()
                .map(Some),
            Some(_) => Err(wrong()),
        }
    }

    fn required_texts(&self, name: &str) -> Result<Vec<String>, String> {
        self.texts(name)?
            .ok_or_else(|| format!("`{name}` is missing"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const DESKTOP: &str = include_str!("../../../../../tools/flows/desktop-flow.json");
    const SIGN_OUT: &str = include_str!("../../../../../tools/flows/sign-out.json");
    const APP_KEY: &str = "mockAppKey000000000000";

    fn env(name: &str) -> Option<String> {
        match name {
            "AIRSHIP_APP_KEY" => Some(APP_KEY.into()),
            "AIRSHIP_TOKEN" => Some("the-token".into()),
            "AIRSHIP_SITE" => Some("eu".into()),
            "TEST_USER" => Some("user-1".into()),
            "EMPTY" => Some(String::new()),
            _ => None,
        }
    }

    fn parse(text: &str) -> Result<Flow, String> {
        super::parse(text, &env, &Secret::default())
    }

    fn flow(steps: Value) -> String {
        json!({
            "name": "t",
            "config": {"app_key": APP_KEY, "token": "${AIRSHIP_TOKEN}", "site": "us"},
            "steps": steps,
        })
        .to_string()
    }

    fn error(steps: Value) -> String {
        match parse(&flow(steps)) {
            Ok(_) => panic!("the flow was accepted"),
            Err(error) => error,
        }
    }

    #[test]
    fn the_desktop_flow_is_read_with_values_from_the_environment() {
        let flow = parse(DESKTOP).unwrap();

        assert_eq!(flow.name, "desktop-flow");
        assert_eq!(flow.settings.app_key, APP_KEY);
        assert_eq!(flow.settings.token, "the-token");
        assert_eq!(flow.settings.site, Site::Eu);
        assert_eq!(flow.settings.site_label, "eu");
        assert_eq!(flow.settings.app_version.as_deref(), Some("1.0.0"));
        assert_eq!(
            flow.settings.enabled_features,
            Some(FeatureSet::from([
                Feature::Contacts,
                Feature::TagsAndAttributes
            ]))
        );
        assert_eq!(flow.settings.is_in_app_enabled, Some(true));
        assert_eq!(flow.settings.starts_paused, Some(true));
        assert_eq!(flow.steps.len(), 24);
        assert!(flow.notes.is_empty());
        assert!(matches!(&flow.steps[5].action, Action::ContactIdentify(id) if id == "user-1"));
        let ops: Vec<&str> = flow.steps[15..21].iter().map(|it| it.op.as_str()).collect();
        assert_eq!(
            ops,
            ["wait_for", "wait_for", "shot", "click", "type", "key"]
        );
        assert!(
            flow.steps[17..21]
                .iter()
                .all(|it| matches!(it.action, Action::Window))
        );
    }

    #[test]
    fn the_sign_out_flow_is_read() {
        let flow = parse(SIGN_OUT).unwrap();

        assert_eq!(flow.name, "sign-out");
        let ops: Vec<&str> = flow.steps.iter().map(|it| it.op.as_str()).collect();
        assert_eq!(
            ops,
            [
                "iaa.paused",
                "data_collection",
                "privacy.disable",
                "privacy.enable",
                "contact.reset",
                "privacy.disable"
            ]
        );
        assert!(matches!(&flow.steps[2].action, Action::PrivacyDisable(all) if all.len() == 6));
    }

    #[test]
    fn every_missing_or_empty_variable_is_named_and_no_value_is() {
        let text = json!({
            "name": "t",
            "config": {"app_key": "${NO_KEY}", "token": "${AIRSHIP_TOKEN}", "site": "${EMPTY}"},
            "steps": [{"op": "contact.identify", "id": "a-${NO_USER}-${TEST_USER}"}],
        })
        .to_string();

        let error = parse(&text).err().unwrap();

        assert!(error.ends_with(": EMPTY, NO_KEY, NO_USER"), "{error}");
        assert!(
            !error.contains("the-token") && !error.contains("user-1"),
            "{error}"
        );
    }

    #[test]
    fn only_whole_placeholders_are_filled() {
        let mut missing = BTreeSet::new();

        let filled = filled(
            "$A ${ } ${1A} ${TEST_USER}${TEST_USER} ${",
            &env,
            &mut missing,
        );

        assert_eq!(filled, "$A ${ } ${1A} user-1user-1 ${");
        assert!(missing.is_empty());
    }

    #[test]
    fn an_unknown_op_is_named_with_its_step() {
        let error = error(json!([{"op": "create"}, {"op": "fly"}]));

        assert_eq!(error, "step 1: fly: unknown op \"fly\"");
    }

    #[test]
    fn a_token_that_an_error_repeats_is_known_by_then() {
        let secret = Secret::default();
        let text = flow(json!([{"op": "wait_for", "what": "${AIRSHIP_TOKEN}"}]));

        let error = super::parse(&text, &env, &secret).err().unwrap();

        assert_eq!(
            secret.clean(&error),
            "step 0: wait_for: cannot wait for \"<token>\""
        );
    }

    #[test]
    fn an_app_key_has_22_letters_digits_underscores_or_hyphens() {
        for key in [APP_KEY, "aZ09_-aZ09_-aZ09_-aZ09", "----------------------"] {
            assert_eq!(app_key(key.to_owned()).as_deref(), Ok(key));
        }
        for other in [
            "mockAppKey00000000000",
            "mockAppKey0000000000000",
            "mockAppKey00000000000+",
            "mockAppKey00000000000/",
            "mockAppKey00000000000 ",
            "mockAppKey00000000000\u{e9}",
            "mockAppKey0000000000\u{e9}",
        ] {
            let error = app_key(other.to_owned()).unwrap_err();
            assert!(!error.contains(other), "{error}");
        }
    }

    #[test]
    fn a_step_says_what_it_lacks() {
        assert_eq!(
            error(json!([{"op": "privacy.enable", "features": ["contacts", "telepathy"]}])),
            "step 0: privacy.enable: unknown feature \"telepathy\""
        );
        assert_eq!(
            error(json!([{"op": "data_collection"}])),
            "step 0: data_collection: `enabled` is missing"
        );
        assert_eq!(
            error(json!([{"op": "contact.attributes", "set": {"age": true}}])),
            "step 0: contact.attributes: attribute \"age\" must be text or a number"
        );
        assert_eq!(error(json!(["create"])), "step 0: a step must be an object");
    }

    #[test]
    fn create_is_always_required_and_other_steps_when_they_say_so() {
        let flow = parse(&flow(json!([
            {"op": "create"},
            {"op": "screen", "name": "home"},
            {"op": "screen", "name": "home", "required": true},
        ])))
        .unwrap();

        let required: Vec<bool> = flow.steps.iter().map(|it| it.is_required).collect();
        assert_eq!(required, [true, false, true]);
    }

    #[test]
    fn steps_read_their_members() {
        let flow = parse(&flow(json!([
            {"op": "channel.tags", "group": "device", "add": ["a"], "remove": ["b"]},
            {"op": "locale.set", "language": "en", "country": "GB"},
            {"op": "event", "name": "bought", "value": 2.5, "properties": {"n": 1}},
            {"op": "wait_for", "what": "no_scene"},
            {"op": "contact.attributes", "set": {"seats": 4, "name": "Ada"}, "remove": ["x"]},
            {"op": "channel.id"},
            {"op": "iaa.display_delegate"},
            {"op": "contact.tags", "groups": {"crew": {"set": ["a"]}, "loyalty": {"add": ["b"]}}},
            {"op": "contact.subscriptions", "scope": "email", "subscribe": ["news"]},
            {"op": "identifiers", "add": {"crm": "42"}, "remove": ["old"]},
        ])))
        .unwrap();

        let tag_edits = |step: usize| match &flow.steps[step].action {
            Action::ChannelTags(edits) | Action::ContactTags(edits) => edits,
            _ => panic!("not a tag edit"),
        };
        let [edit] = &tag_edits(0)[..] else {
            panic!("not one group");
        };
        assert_eq!(
            (
                &edit.group[..],
                &edit.set,
                edit.add.len(),
                edit.remove.len()
            ),
            ("device", &None, 1, 1)
        );
        let groups: Vec<&str> = tag_edits(7).iter().map(|edit| &edit.group[..]).collect();
        assert_eq!(groups, ["crew", "loyalty"]);
        assert!(matches!(
            &flow.steps[8].action,
            Action::ContactSubscriptions { scope: Scope::Email, edit } if edit.subscribe == ["news"]
        ));
        assert!(matches!(
            &flow.steps[9].action,
            Action::Identifiers { add, remove }
                if add == &[("crm".to_owned(), "42".to_owned())] && remove == &["old"]
        ));
        assert!(
            matches!(&flow.steps[1].action, Action::LocaleSet(it) if it.to_string() == "en-GB")
        );
        let Action::Event {
            name,
            value,
            properties,
            ..
        } = &flow.steps[2].action
        else {
            panic!("not an event");
        };
        assert_eq!(
            (name.as_str(), *value, properties.len()),
            ("bought", Some(2.5), 1)
        );
        let Action::WaitFor { what, timeout } = &flow.steps[3].action else {
            panic!("not a wait");
        };
        assert_eq!((*what, *timeout), (Awaited::NoScene, DEFAULT_WAIT_FOR));
        let Action::ContactAttributes(AttributeEdit { set, remove }) = &flow.steps[4].action else {
            panic!("not an attribute edit");
        };
        assert_eq!(set[0], ("seats".to_owned(), AttributeValue::Number(4.0)));
        assert_eq!(
            set[1],
            ("name".to_owned(), AttributeValue::String("Ada".into()))
        );
        assert_eq!(remove, &["x"]);
        assert!(
            matches!(&flow.steps[5].action, Action::ChannelId { save_as } if save_as == "channel_id")
        );
        assert!(matches!(
            &flow.steps[6].action,
            Action::DisplayDelegate { is_ready: true }
        ));
    }

    #[test]
    fn the_site_is_eu_us_or_a_mock_server() {
        assert!(matches!(site("us"), Ok((Site::Us, _))));
        let (custom, label) = site("http://127.0.0.1:4010").unwrap();
        assert!(matches!(custom, Site::Custom(_)));
        assert_eq!(label, "mock server at http://127.0.0.1:4010");
        for other in ["europe", "ftp://example.com"] {
            let error = site(other).unwrap_err();
            assert!(!error.contains(other), "{error}");
        }
    }

    #[test]
    fn config_members_of_other_tools_are_noted() {
        let text = json!({
            "config": {"app_key": APP_KEY, "token": "t", "site": "us", "window": {"width": 480}},
            "steps": [],
        })
        .to_string();

        let flow = parse(&text).unwrap();

        assert_eq!(flow.name, "flow");
        assert_eq!(
            flow.notes,
            ["config members this tool has no use for: window"]
        );
    }
}
