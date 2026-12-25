//! In-app automation data that holds one scene and nothing else, for a scene run.

use serde_json::{Map, Value, json};
use uuid::Uuid;

/// The custom event that shows the scene when no other is named.
pub const DEFAULT_SCENE_EVENT: &str = "show_scene";

/// The members that tell a message, and those that tell a layout.
const MESSAGE: [&str; 2] = ["display_type", "display"];
const LAYOUT: [&str; 2] = ["presentation", "view"];
const MESSAGE_NAME: &str = "Scene";
const CREATED: &str = "2026-01-05T09:00:00";

/// The file given as a scene holds neither of the two things a scene can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "a scene file holds a message (\"display_type\" and \"display\") or a layout (\"presentation\" and \"view\")"
)]
pub struct NotAScene;

/// The data of an `in_app_messages` payload whose only schedule shows `scene` each time the
/// custom event `event` is tracked.
pub fn only(scene: Value, event: &str) -> Result<Value, NotAScene> {
    let message = message(scene)?;
    // The id follows the content, so that an SDK with storage of an earlier run sees another
    // scene as another schedule, and two runs with one scene report the same id.
    let id = Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("{event}\n{message}").as_bytes(),
    );
    let trigger = json!({
        "id": Uuid::new_v5(&id, b"trigger"),
        "type": "custom_event_count",
        "goal": 1,
        "predicate": { "and": [{ "key": "event_name", "value": { "equals": event } }] }
    });
    let schedule = json!({
        "id": id,
        "type": "in_app_message",
        "created": CREATED,
        "last_updated": CREATED,
        "limit": 0,
        "priority": 0,
        "triggers": [trigger],
        "product_id": "in_app_message",
        "metadata": { "name": message["name"] },
        "reporting_context": { "content_types": ["scene"] },
        "message": message
    });
    Ok(json!({ "frequency_constraints": [], "in_app_messages": [schedule] }))
}

fn has(members: &Map<String, Value>, names: [&str; 2]) -> bool {
    names.iter().all(|name| members.contains_key(*name))
}

/// What a scene file is about: the file itself, or else the message in `in_app_message.message`
/// or the layout in `layout`.
fn unwrapped(mut file: Value) -> Value {
    let holds = |place: &str, names| {
        let members = file.pointer(place).and_then(Value::as_object);
        members.is_some_and(|members| has(members, names))
    };
    if holds("", MESSAGE) || holds("", LAYOUT) {
        return file;
    }
    let inner = [("/in_app_message/message", MESSAGE), ("/layout", LAYOUT)]
        .into_iter()
        .find(|(place, names)| holds(place, *names));
    match inner.and_then(|(place, _)| file.pointer_mut(place)) {
        Some(inner) => inner.take(),
        None => file,
    }
}

/// A message is served with its own members. A layout is wrapped in a message.
fn message(scene: Value) -> Result<Value, NotAScene> {
    let Value::Object(mut members) = unwrapped(scene) else {
        return Err(NotAScene);
    };
    if has(&members, MESSAGE) {
        // An audience condition would let the SDK skip the scene.
        members.remove("audience");
    } else if has(&members, LAYOUT) {
        let layout = Value::Object(std::mem::take(&mut members));
        members.insert("display_type".into(), "layout".into());
        members.insert("display".into(), json!({ "layout": layout }));
    } else {
        return Err(NotAScene);
    }
    let mut message = Map::new();
    let name = members.remove("name").filter(Value::is_string);
    message.insert("name".into(), name.unwrap_or(MESSAGE_NAME.into()));
    message.extend(members);
    message.insert("source".into(), "remote-data".into());
    Ok(Value::Object(message))
}
