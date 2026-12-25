//! What a page can ask of the app through the `UAirship` object.
//!
//! The page's calls reach the app as command addresses such as `uairship://close`, the form
//! Airship's mobile SDKs use, so pages written for those work here.

use serde_json::{Value, json};

use crate::script;

const SCHEME: &str = "uairship://";

/// How many `multi` commands may be inside one another.
const DEPTH: usize = 4;

/// One thing a page asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeCommand {
    /// The page closes itself. An HTML message says which of its buttons was pressed.
    Dismiss { button: Option<PressedButton> },
    /// Actions by name, each with its value. A name can be there more than once.
    RunActions(Vec<(String, Value)>),
    /// One action whose end the page wants to hear of, under the key `callback`.
    RunAction {
        name: String,
        /// `None` when the page sent something that is not JSON.
        argument: Option<Value>,
        callback: String,
    },
    /// The named user of the contact, or `None` to reset the contact.
    SetNamedUser(Option<String>),
}

/// The button of an HTML message that closed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PressedButton {
    pub identifier: String,
    /// The text of its label.
    pub description: String,
    /// Whether the message is not to be shown again.
    pub cancels: bool,
}

/// What a page can read from the app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageEnvironment {
    pub device_model: Option<String>,
    pub channel_id: Option<String>,
    pub app_key: Option<String>,
    pub named_user: Option<String>,
    pub message_id: Option<String>,
    pub message_title: Option<String>,
    /// The extras of the message that shows the page.
    pub message_extras: Option<Value>,
}

/// Reads a command address such as `uairship://close`.
///
/// `None` for every other address. An empty list for a command that asks for nothing that can be
/// done: the web view must not load its address either.
pub fn parse_command(url: &str) -> Option<Vec<BridgeCommand>> {
    let mut commands = Vec::new();
    read(url, DEPTH, &mut commands).then_some(commands)
}

/// Adds what `url` asks for to `commands`. `false` when it is not a command address.
fn read(url: &str, depth: usize, commands: &mut Vec<BridgeCommand>) -> bool {
    let Some(address) = Address::parse(url) else {
        return false;
    };
    match address.command {
        "close" => commands.push(BridgeCommand::Dismiss { button: None }),
        "dismiss" => commands.push(BridgeCommand::Dismiss {
            button: address.segments().first().and_then(|it| pressed_button(it)),
        }),
        "run-basic-actions" => {
            let actions: Vec<_> = address
                .query()
                .map(|(name, value)| (name, Value::String(value)))
                .collect();
            if !actions.is_empty() {
                commands.push(BridgeCommand::RunActions(actions));
            }
        }
        "run-actions" => {
            let actions: Option<Vec<_>> = address
                .query()
                .map(|(name, value)| Some((name, serde_json::from_str(&value).ok()?)))
                .collect();
            if let Some(actions) = actions.filter(|it| !it.is_empty()) {
                commands.push(BridgeCommand::RunActions(actions));
            }
        }
        "run-action-cb" => {
            if let Ok([name, argument, callback]) = <[String; 3]>::try_from(address.segments()) {
                commands.push(BridgeCommand::RunAction {
                    name,
                    argument: serde_json::from_str(&argument).ok(),
                    callback,
                });
            }
        }
        "named_user" => {
            let id = address
                .query()
                .find(|(name, _)| name == "id")
                .map(|(_, id)| id.trim().to_owned())
                .filter(|id| !id.is_empty());
            commands.push(BridgeCommand::SetNamedUser(id));
        }
        "multi" if depth > 0 => {
            for inner in address.query.split('&') {
                read(&decode(inner), depth - 1, commands);
            }
        }
        _ => {}
    }
    true
}

/// The parts of a command address, still percent-encoded.
struct Address<'a> {
    command: &'a str,
    path: &'a str,
    query: &'a str,
}

impl<'a> Address<'a> {
    fn parse(url: &'a str) -> Option<Self> {
        let rest = url.strip_prefix(SCHEME)?;
        let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
        let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (command, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        (!command.is_empty()).then_some(Self {
            command,
            path,
            query,
        })
    }

    fn segments(&self) -> Vec<String> {
        self.path
            .split('/')
            .filter(|it| !it.is_empty())
            .map(decode)
            .collect()
    }

    fn query(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.query.split('&').filter_map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (!name.is_empty()).then(|| (decode(name), decode(value)))
        })
    }
}

fn pressed_button(resolution: &str) -> Option<PressedButton> {
    let resolution: Value = serde_json::from_str(resolution).ok()?;
    let button = resolution.get("button_info")?;
    let identifier = button.get("id")?.as_str().filter(|it| !it.is_empty())?;
    let description = button.get("label")?.get("text")?.as_str()?;
    Some(PressedButton {
        identifier: identifier.to_owned(),
        description: description.to_owned(),
        cancels: button.get("behavior").and_then(Value::as_str) == Some("cancel"),
    })
}

/// Undoes percent-encoding. What is not UTF-8 afterwards becomes U+FFFD.
fn decode(text: &str) -> String {
    let mut bytes = text.bytes();
    let mut decoded = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        let mut ahead = bytes.clone();
        let encoded = (byte == b'%')
            .then(|| ahead.next().zip(ahead.next()))
            .flatten()
            .and_then(|(high, low)| Some(hex(high)? << 4 | hex(low)?));
        match encoded {
            Some(byte) => {
                decoded.push(byte);
                bytes = ahead;
            }
            None => decoded.push(byte),
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex(digit: u8) -> Option<u8> {
    let value = char::from(digit).to_digit(16)?;
    u8::try_from(value).ok()
}

/// The script that gives the page at the address `page` the `UAirship` object.
///
/// It does nothing in any other page, so it can run a moment after the page was checked.
pub fn page_script(page: &str, environment: &PageEnvironment) -> String {
    let environment = json!({
        "deviceModel": environment.device_model,
        "channelId": environment.channel_id,
        "appKey": environment.app_key,
        "namedUser": environment.named_user,
        "messageId": environment.message_id,
        "messageTitle": environment.message_title,
        "messageExtras": environment.message_extras,
    });
    let script = format!("({BRIDGE})({});", script::literal(&environment));
    only_in(page, &script)
}

/// `script`, made to do nothing where another page than the one at the address `page` shows.
///
/// It compares with operators only, because a page can replace every method that a comparison
/// could call. An address between `page#` and `page$` is a place in the same page.
pub fn only_in(page: &str, script: &str) -> String {
    let page = without_fragment(page);
    let [page, place, end] = [page.to_owned(), format!("{page}#"), format!("{page}$")]
        .map(|it| script::literal(&it.into()));
    format!(
        "if (window.location.href === {page} || \
         (window.location.href >= {place} && window.location.href < {end})) {{ {script} }}"
    )
}

fn without_fragment(url: &str) -> &str {
    url.split_once('#').map_or(url, |(before, _)| before)
}

/// The script that tells a page how the action it started with the key `callback` ended.
pub fn action_finished(callback: &str, error: Option<&str>) -> String {
    let error = error.map_or_else(
        || "null".to_owned(),
        |message| format!("new Error({})", script::literal(&Value::from(message))),
    );
    format!(
        "window.UAirship && window.UAirship.finishAction({error}, null, {});",
        script::literal(&Value::from(callback)),
    )
}

const BRIDGE: &str = r##"function (environment) {
  if (window.UAirship && window.UAirship.isReady) {
    return;
  }
  var part = encodeURIComponent;
  var send = function (command) {
    window.ipc.postMessage(command);
  };
  var tagCommand = function (action, tag) {
    return "uairship://run-basic-actions?" + action + "=" + part(tag);
  };
  var callbacks = new Map();
  var started = 0;
  var bridge = {
    isReady: true,
    getDeviceModel: function () {
      return environment.deviceModel;
    },
    getChannelId: function () {
      return environment.channelId;
    },
    getAppKey: function () {
      return environment.appKey;
    },
    getNamedUser: function () {
      return environment.namedUser;
    },
    getMessageId: function () {
      return environment.messageId;
    },
    getMessageTitle: function () {
      return environment.messageTitle;
    },
    getMessageExtras: function () {
      return environment.messageExtras;
    },
    // Known for a message of a message center only. Pages written for one call them too.
    getUserId: function () {
      return null;
    },
    getMessageSentDate: function () {
      return null;
    },
    getMessageSentDateMS: function () {
      return -1;
    },
    close: function () {
      send("uairship://close");
    },
    dismiss: function (resolution) {
      var which = resolution === undefined ? "" : "/" + part(JSON.stringify(resolution));
      send("uairship://dismiss" + which);
    },
    setNamedUser: function (name) {
      var who = name === undefined || name === null ? "" : "?id=" + part(name);
      send("uairship://named_user" + who);
    },
    editTags: function () {
      var commands = [];
      var editor = {
        addTag: function (tag) {
          commands.push(tagCommand("add_tags_action", tag));
          return editor;
        },
        removeTag: function (tag) {
          commands.push(tagCommand("remove_tags_action", tag));
          return editor;
        },
        apply: function () {
          if (commands.length > 0) {
            send("uairship://multi?" + commands.map(part).join("&"));
          }
          commands = [];
        },
      };
      return editor;
    },
    runAction: function (name, argument, callback) {
      started += 1;
      var key = "ua-cb-" + started;
      var value = argument === undefined ? null : argument;
      callbacks.set(key, callback);
      send("uairship://run-action-cb/" + part(name) + "/" + part(JSON.stringify(value)) + "/" + key);
    },
    finishAction: function (error, value, key) {
      var callback = callbacks.get(key);
      callbacks.delete(key);
      if (typeof callback !== "function") {
        return;
      }
      if (error) {
        callback(error);
      } else {
        callback(null, value);
      }
    },
  };
  window.UAirship = bridge;
  window.Airship = bridge;
  document.dispatchEvent(new Event("ualibraryready"));
}"##;
