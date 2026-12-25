//! The rules of a page that a message shows: whether its address may open, whether it gets the
//! `UAirship` object, and which of its calls count.

use airship_gpui::{ActionOutcome, layout::report::Resolution};
use serde_json::{Map, Value};
use url::Url;

use crate::{
    Scope, UrlAllowList,
    bridge::{self, BridgeCommand, PageEnvironment},
};

/// The scheme, the host and the path of `url`. The rest can hold personal data, which does not
/// belong into a log.
pub fn for_log(url: &str) -> String {
    let Ok(url) = Url::parse(url) else {
        return "an address that cannot be read".into();
    };
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{}://{host}:{port}{}", url.scheme(), url.path()),
        (Some(host), None) => format!("{}://{host}{}", url.scheme(), url.path()),
        // Everything after the scheme of a `data:` address is content.
        (None, _) => format!("{}:", url.scheme()),
    }
}

/// What a page asked for and may have.
#[derive(Debug, Clone, PartialEq)]
pub enum PageRequest {
    /// Close the message.
    Dismiss(Resolution),
    /// Run these actions together.
    RunActions(Map<String, Value>),
    /// Run one action, then the script of [`ActionCall::answer`] in the page.
    RunAction(ActionCall),
    /// Run this script in the page. It tells the page how an action ended.
    Answer(String),
    /// The named user of the contact, or `None` to reset the contact.
    SetNamedUser(Option<String>),
}

/// An action whose end the page wants to hear of.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionCall {
    pub name: String,
    pub argument: Value,
    /// The address of the document that asked.
    source: String,
    callback: String,
}

impl ActionCall {
    /// The script that gives the callback of the page its answer: `null`, or the error.
    ///
    /// It does nothing in another document than the one that asked. Without an outcome the
    /// action counts as done, because an app that runs actions its own way tells nothing.
    pub fn answer(&self, outcome: Option<&ActionOutcome>) -> String {
        let error = match outcome {
            None | Some(ActionOutcome::Done) => None,
            Some(ActionOutcome::Failed(error)) => Some(error.to_string()),
            Some(ActionOutcome::Unknown) => Some(format!("Action {} not found", self.name)),
        };
        answer(&self.source, &self.callback, error.as_deref())
    }
}

fn answer(source: &str, callback: &str, error: Option<&str>) -> String {
    bridge::only_in(source, &bridge::action_finished(callback, error))
}

/// The page that a web view shows, noted when the page begins.
///
/// Asking the web view later, when a command of the page is read, could give the page that came
/// after it, and that one may have more rights.
#[derive(Debug, Clone, Default)]
pub struct Visit {
    address: Option<String>,
}

impl Visit {
    /// The page at `address` takes the place of the one before, and its scripts run from now on.
    pub fn began(&mut self, address: String) {
        self.address = Some(address);
    }

    /// The address of the page that goes to another one now. `None` before the first page.
    pub fn source(&self) -> Option<&str> {
        self.address.as_deref()
    }
}

/// Decides for the pages of one app.
#[derive(Debug, Clone, Default)]
pub struct PageRules {
    allow_list: UrlAllowList,
}

impl PageRules {
    pub fn new(allow_list: UrlAllowList) -> Self {
        Self { allow_list }
    }

    /// Whether a message may show the page at `url`.
    pub fn opens(&self, url: &str) -> bool {
        self.allow_list.is_allowed(url, Scope::OpenUrl)
    }

    /// The script for the page that finished loading at `url`, if that page may have the
    /// `UAirship` object.
    pub fn bridge_script(&self, url: &str, environment: &PageEnvironment) -> Option<String> {
        self.uses_bridge(url)
            .then(|| bridge::page_script(url, environment))
    }

    /// What `message` asks for. `source` is the address of the document that posted it.
    pub fn requests(&self, source: &str, message: &str) -> Vec<PageRequest> {
        if !self.uses_bridge(source) {
            return Vec::new();
        }
        let commands = bridge::parse_command(message).unwrap_or_default();
        commands
            .into_iter()
            .flat_map(|command| requests_of(command, source))
            .collect()
    }

    fn uses_bridge(&self, url: &str) -> bool {
        self.allow_list.is_allowed(url, Scope::JavascriptInterface)
    }
}

fn requests_of(command: BridgeCommand, source: &str) -> Vec<PageRequest> {
    match command {
        BridgeCommand::Dismiss { button } => {
            let resolution = button.map_or(Resolution::UserDismissed, |button| {
                Resolution::ButtonClick {
                    button_identifier: button.identifier,
                }
            });
            vec![PageRequest::Dismiss(resolution)]
        }
        BridgeCommand::RunActions(actions) => together(actions)
            .into_iter()
            .map(PageRequest::RunActions)
            .collect(),
        BridgeCommand::RunAction {
            name,
            argument: Some(argument),
            callback,
        } => vec![PageRequest::RunAction(ActionCall {
            name,
            argument,
            source: source.to_owned(),
            callback,
        })],
        BridgeCommand::RunAction {
            argument: None,
            callback,
            ..
        } => {
            let error = Some("Unable to decode arguments payload");
            vec![PageRequest::Answer(answer(source, &callback, error))]
        }
        BridgeCommand::SetNamedUser(id) => vec![PageRequest::SetNamedUser(id)],
    }
}

/// Actions that can run together. A name that comes again begins the next group.
fn together(actions: Vec<(String, Value)>) -> Vec<Map<String, Value>> {
    let mut groups: Vec<Map<String, Value>> = Vec::new();
    for (name, value) in actions {
        match groups.last_mut() {
            Some(group) if !group.contains_key(&name) => {
                group.insert(name, value);
            }
            _ => groups.push(Map::from_iter([(name, value)])),
        }
    }
    groups
}
