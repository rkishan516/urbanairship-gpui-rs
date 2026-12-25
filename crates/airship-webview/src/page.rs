//! The rules of a page that a message shows: whether its address may open, whether it gets the
//! `UAirship` object, and which of its calls count.

use airship_gpui::layout::report::Resolution;
use serde_json::{Map, Value};

use crate::{
    Scope, UrlAllowList,
    bridge::{self, BridgeCommand, PageEnvironment},
};

/// What a page asked for and may have.
#[derive(Debug, Clone, PartialEq)]
pub enum PageRequest {
    /// Close the message.
    Dismiss(Resolution),
    /// Run these actions together.
    RunActions(Map<String, Value>),
    /// Run this script in the page. It tells the page how an action ended.
    Answer(String),
    /// The named user of the contact, or `None` to reset the contact.
    SetNamedUser(Option<String>),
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

    /// What `message` asks for. `source` is the address of the document that posted it. An
    /// answer runs in that document only.
    pub fn requests(&self, source: &str, message: &str) -> Vec<PageRequest> {
        if !self.uses_bridge(source) {
            return Vec::new();
        }
        let commands = bridge::parse_command(message).unwrap_or_default();
        let requests = commands.into_iter().flat_map(requests_of);
        requests
            .map(|request| match request {
                PageRequest::Answer(script) => {
                    PageRequest::Answer(bridge::only_in(source, &script))
                }
                other => other,
            })
            .collect()
    }

    fn uses_bridge(&self, url: &str) -> bool {
        self.allow_list.is_allowed(url, Scope::JavascriptInterface)
    }
}

fn requests_of(command: BridgeCommand) -> Vec<PageRequest> {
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
        } => vec![
            PageRequest::RunActions(Map::from_iter([(name, argument)])),
            PageRequest::Answer(bridge::action_finished(&callback, None)),
        ],
        BridgeCommand::RunAction {
            argument: None,
            callback,
            ..
        } => vec![PageRequest::Answer(bridge::action_finished(
            &callback,
            Some("Unable to decode arguments payload"),
        ))],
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
