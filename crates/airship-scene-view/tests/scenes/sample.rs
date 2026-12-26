//! Pieces of layouts, as the server writes them.

use serde_json::{Value, json};

pub fn merged(mut base: Value, extra: Value) -> Value {
    let extra = extra.as_object().unwrap().clone();
    base.as_object_mut().unwrap().extend(extra);
    base
}

pub fn hex(value: &str) -> Value {
    json!({ "default": { "type": "hex", "hex": value, "alpha": 1 } })
}

pub fn label(text: &str) -> Value {
    json!({
        "type": "label",
        "text": text,
        "text_appearance": { "font_size": 14, "color": hex("#000000"), "alignment": "start" },
    })
}

pub fn button(identifier: &str, extra: Value) -> Value {
    let button = json!({
        "type": "label_button",
        "identifier": identifier,
        "label": label(&format!("{identifier} label")),
    });
    merged(button, extra)
}

/// A button that sets state.
pub fn setter(identifier: &str, key: &str, value: Value) -> Value {
    let action = json!({ "type": "set", "key": key, "value": value });
    button(
        identifier,
        json!({ "event_handlers": [{ "type": "tap", "state_actions": [action] }] }),
    )
}

pub fn visible_when(view: Value, key: &str, value: Value) -> Value {
    let when = json!({ "key": key, "value": { "equals": value } });
    let visibility = json!({ "default": false, "invert_when_state_matches": when });
    merged(view, json!({ "visibility": visibility }))
}

pub fn with_state(view: Value) -> Value {
    json!({ "type": "state_controller", "view": view })
}

pub fn sized(width: Value, height: Value, view: Value) -> Value {
    json!({ "size": { "width": width, "height": height }, "view": view })
}

pub fn list(direction: &str, items: Vec<Value>) -> Value {
    json!({ "type": "linear_layout", "direction": direction, "items": items })
}

/// Views below each other, as wide as there is room.
pub fn column(views: Vec<Value>) -> Value {
    let items = views.into_iter();
    let items = items.map(|view| sized(json!("100%"), json!("auto"), view));
    list("vertical", items.collect())
}

pub fn empty(color: &str) -> Value {
    json!({ "type": "empty_view", "background_color": hex(color) })
}

/// Two looks of a control that differ in their colour.
pub fn bindings() -> Value {
    let look = |color: &str| {
        let shape = json!({ "type": "rectangle", "color": hex(color) });
        json!({ "shapes": [shape], "text_appearance": {} })
    };
    json!({ "selected": look("#003366"), "unselected": look("#DDDDDD") })
}

pub fn box_style() -> Value {
    json!({ "type": "checkbox", "bindings": bindings() })
}

pub fn form(views: Vec<Value>) -> Value {
    json!({
        "type": "form_controller",
        "identifier": "survey",
        "submit": "submit_event",
        "view": column(views),
    })
}

pub fn submit() -> Value {
    button(
        "send",
        json!({ "button_click": ["form_submit"], "enabled": ["form_validation"] }),
    )
}

pub fn text_input(identifier: &str, input_type: &str, extra: Value) -> Value {
    let input = json!({
        "type": "text_input",
        "identifier": identifier,
        "input_type": input_type,
        "text_appearance": { "font_size": 14, "color": hex("#000000") },
    });
    merged(input, extra)
}

pub fn page(identifier: &str, extra: Value) -> Value {
    let page = json!({ "identifier": identifier, "view": label(&format!("{identifier} text")) });
    merged(page, extra)
}

/// Moves on after `seconds`, and closes the scene after the last page.
pub fn lasts(seconds: f64) -> Value {
    json!({ "automated_actions": [{
        "identifier": "auto", "delay": seconds, "behaviors": ["pager_next_or_dismiss"],
    }] })
}

/// A pager that takes the room above `below`.
pub fn tour(pager: Value, pages: Vec<Value>, below: Vec<Value>) -> Value {
    let pager = merged(json!({ "type": "pager", "items": pages }), pager);
    let mut items = vec![sized(json!("100%"), json!("100%"), pager)];
    for view in below {
        items.push(sized(json!("100%"), json!(30), view));
    }
    json!({
        "type": "pager_controller", "identifier": "tour", "view": list("vertical", items),
    })
}

pub fn modal(placement: Value, extra: Value, view: Value) -> Value {
    let presentation = json!({ "type": "modal", "default_placement": placement });
    json!({ "version": 1, "presentation": merged(presentation, extra), "view": view })
}

/// 400 by 100 points, 10 from the edge.
pub fn banner(edge: &str, extra: Value, view: Value) -> Value {
    let presentation = json!({
        "type": "banner",
        "default_placement": {
            "size": { "width": 400, "height": 100 },
            "position": { "horizontal": "center", "vertical": edge },
            "margin": { "top": 10, "bottom": 10 },
        },
    });
    json!({ "version": 1, "presentation": merged(presentation, extra), "view": view })
}

pub fn embedded(size: Value, view: Value) -> Value {
    json!({
        "version": 1,
        "presentation": {
            "type": "embedded", "embedded_id": "home", "default_placement": { "size": size },
        },
        "view": view,
    })
}

/// An item of a container in its middle.
pub fn centered(item: Value) -> Value {
    let middle = json!({ "horizontal": "center", "vertical": "center" });
    merged(item, json!({ "position": middle }))
}

/// Three rows whose heights are not whole, 70.6 together.
pub fn uneven_rows() -> Value {
    let row = |height: f64, color| sized(json!("100%"), json!(height), empty(color));
    let rows = vec![
        row(20.4, "#FF0000"),
        row(30.2, "#00FF00"),
        row(20., "#0000FF"),
    ];
    list("vertical", rows)
}
