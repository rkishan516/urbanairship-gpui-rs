//! What Airship learns about an address that the form of a message registers.

use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::support::World;

/// A form that asks for the address to send a newsletter to.
fn sign_up() -> Value {
    let text = json!({ "font_size": 14 });
    let email = json!({
        "type": "text_input",
        "identifier": "email",
        "input_type": "email",
        "required": true,
        "text_appearance": text,
        "email_registration": { "type": "commercial", "commercial_opted_in": true },
    });
    let send = json!({
        "type": "label_button",
        "identifier": "send",
        "label": { "type": "label", "text": "Send", "text_appearance": text },
        "button_click": ["form_submit"],
    });
    let items = [email, send]
        .map(|view| json!({ "size": { "width": "100%", "height": "auto" }, "view": view }));
    json!({
        "type": "form_controller",
        "identifier": "newsletter",
        "response_type": "user_feedback",
        "submit": "submit_event",
        "view": { "type": "linear_layout", "direction": "vertical", "items": items },
    })
}

#[gpui::test]
fn the_server_learns_how_an_address_of_a_form_is_registered(cx: &mut TestAppContext) {
    let mut app = World::with_scene("newsletter", sign_up()).launch(cx);
    app.open_screen("newsletter");
    app.click("email");
    app.window.simulate_input("ada@ferry.example");
    app.click("send");
    let results = app.until_events("in_app_form_result", 1);
    assert_eq!(
        results[0]["data"]["forms"]["newsletter"]["children"]["email"],
        json!({
            "type": "email_input",
            "value": "ada@ferry.example",
            "registration": { "type": "commercial", "commercial_opted_in": true },
        })
    );
    app.assert_no_violations();
}
