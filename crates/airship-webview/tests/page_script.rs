//! Runs the script that pages get in Node, with just enough of a page around it, and reads what
//! the page's calls send to the app. Without Node on the path the tests say so and pass.

use std::path::PathBuf;
use std::process::Command;

use airship_webview::bridge::{
    BridgeCommand, PageEnvironment, PressedButton, action_finished, page_script, parse_command,
};
use serde_json::{Value, json};

const ADDRESS: &str = "https://example.com/message.html";

const PAGE: &str = r#"
globalThis.window = globalThis;
globalThis.posted = [];
globalThis.heard = [];
globalThis.ipc = { postMessage: (message) => posted.push(message) };
globalThis.document = { dispatchEvent: (event) => { heard.push(event.type); return true; } };
const report = (value) => console.log(JSON.stringify(value));
"#;

/// What a page that got the bridge and then ran `calls` printed with `report(..)`.
fn run(name: &str, environment: &PageEnvironment, calls: &str) -> Option<Value> {
    run_at(name, ADDRESS, &page_script(ADDRESS, environment), calls)
}

/// What a page at `address` that ran `bridge` and then `calls` printed with `report(..)`.
fn run_at(name: &str, address: &str, bridge: &str, calls: &str) -> Option<Value> {
    let script = format!(
        "{PAGE}\nglobalThis.location = {{ href: {address} }};\n{bridge}\n{calls}\n",
        address = Value::from(address),
    );
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.js"));
    std::fs::write(&file, script).expect("the script file");
    let output = match Command::new("node").arg(&file).output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("skipped, Node did not start: {error}");
            return None;
        }
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout);
    Some(serde_json::from_str(printed.trim()).expect("one line of JSON"))
}

fn commands(posted: &Value) -> Vec<BridgeCommand> {
    posted
        .as_array()
        .expect("a list of messages")
        .iter()
        .flat_map(|message| {
            let url = message.as_str().expect("text");
            parse_command(url).unwrap_or_else(|| panic!("{url} is not a command"))
        })
        .collect()
}

#[test]
fn the_page_finds_the_bridge_ready_under_both_names() {
    let Some(page) = run(
        "ready",
        &PageEnvironment::default(),
        "report({ ready: UAirship.isReady, same: Airship === UAirship, heard });",
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({ "ready": true, "same": true, "heard": ["ualibraryready"] })
    );
}

#[test]
fn a_page_at_another_address_does_not_get_the_bridge() {
    let Some(page) = run_at(
        "another_address",
        "https://example.com/other.html",
        &page_script(ADDRESS, &PageEnvironment::default()),
        r#"report({ bridge: typeof UAirship, heard });"#,
    ) else {
        return;
    };

    assert_eq!(page, json!({ "bridge": "undefined", "heard": [] }));
}

#[test]
fn a_page_cannot_pass_for_another_one() {
    let bridge = page_script(ADDRESS, &PageEnvironment::default());
    let deceit = format!(
        "String.prototype.split = () => [{}];\n",
        Value::from(ADDRESS)
    );

    for (name, address) in [
        ("deceit", "https://example.com/other.html".to_owned()),
        ("longer", format!("{ADDRESS}x#")),
        ("query", format!("{ADDRESS}?#")),
        ("dollar", format!("{ADDRESS}$")),
    ] {
        let Some(page) = run_at(
            name,
            &address,
            &format!("{deceit}{bridge}"),
            r#"report({ bridge: typeof UAirship });"#,
        ) else {
            return;
        };

        assert_eq!(page, json!({ "bridge": "undefined" }), "{address}");
    }
}

#[test]
fn a_page_keeps_the_bridge_when_it_moved_to_another_place_in_itself() {
    let loaded = format!("{ADDRESS}#top");
    let now = format!("{ADDRESS}#bottom");

    let Some(page) = run_at(
        "another_fragment",
        &now,
        &page_script(&loaded, &PageEnvironment::default()),
        r#"report({ bridge: typeof UAirship });"#,
    ) else {
        return;
    };

    assert_eq!(page, json!({ "bridge": "object" }));
}

#[test]
fn the_page_reads_what_the_app_knows() {
    let environment = PageEnvironment {
        device_model: Some("desktop".into()),
        channel_id: Some("channel-1".into()),
        app_key: Some("app-key-1".into()),
        named_user: Some("user-1".into()),
        message_id: Some("message-1".into()),
        message_title: Some("Spring".into()),
        message_extras: Some(json!({ "campaign": "spring" })),
    };

    let Some(page) = run(
        "getters",
        &environment,
        "report([UAirship.getDeviceModel(), UAirship.getChannelId(), UAirship.getAppKey(), \
         UAirship.getNamedUser(), UAirship.getMessageExtras()]);",
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!(["desktop", "channel-1", "app-key-1", "user-1", { "campaign": "spring" }])
    );
}

#[test]
fn what_the_app_does_not_know_is_null() {
    let Some(page) = run(
        "unknown",
        &PageEnvironment::default(),
        "report([UAirship.getChannelId(), UAirship.getNamedUser(), UAirship.getMessageExtras()]);",
    ) else {
        return;
    };

    assert_eq!(page, json!([null, null, null]));
}

#[test]
fn a_value_cannot_leave_its_place_in_the_script() {
    let environment = PageEnvironment {
        named_user: Some("\"; globalThis.escaped = true; //\u{2028}</script>".into()),
        ..PageEnvironment::default()
    };

    let Some(page) = run(
        "escaping",
        &environment,
        "report({ name: UAirship.getNamedUser(), escaped: globalThis.escaped === true });",
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({
            "name": "\"; globalThis.escaped = true; //\u{2028}</script>",
            "escaped": false,
        })
    );
}

/// Every name of the interface in the public docs of Airship. Their sample page stops at the
/// first one that is missing.
#[test]
fn a_page_can_call_all_that_the_docs_of_airship_name() {
    let environment = PageEnvironment {
        message_id: Some("message-1".into()),
        message_title: Some("Spring".into()),
        ..PageEnvironment::default()
    };
    let Some(page) = run(
        "public_names",
        &environment,
        r#"
        const read = {};
        for (const name of [
            "getUserId", "getMessageId", "getMessageTitle", "getMessageSentDate",
            "getMessageSentDateMS", "getMessageExtras", "getNamedUser", "getChannelId",
            "getAppKey", "getDeviceModel",
        ]) {
            read[name] = UAirship[name]();
        }
        const calls = ["runAction", "editTags", "setNamedUser", "close", "dismiss"];
        report({ read, calls: calls.filter((name) => typeof UAirship[name] !== "function") });
        "#,
    ) else {
        return;
    };

    assert_eq!(
        page,
        json!({
            "read": {
                "getUserId": null, "getMessageId": "message-1", "getMessageTitle": "Spring",
                "getMessageSentDate": null, "getMessageSentDateMS": -1, "getMessageExtras": null,
                "getNamedUser": null, "getChannelId": null, "getAppKey": null,
                "getDeviceModel": null,
            },
            "calls": [],
        })
    );
}

#[test]
fn the_calls_of_a_page_reach_the_app_as_commands() {
    let Some(page) = run(
        "calls",
        &PageEnvironment::default(),
        r#"
        UAirship.setNamedUser(" user-1 ");
        const tags = UAirship.editTags();
        tags.addTag("vip & gold/1=é");
        tags.removeTag("trial");
        tags.apply();
        UAirship.dismiss({
            type: "button_click",
            button_info: { id: "buy", label: { text: "Buy now" }, behavior: "cancel" },
        });
        UAirship.close();
        report(posted);
        "#,
    ) else {
        return;
    };

    assert_eq!(
        commands(&page),
        vec![
            BridgeCommand::SetNamedUser(Some("user-1".into())),
            BridgeCommand::RunActions(vec![("add_tags_action".into(), json!("vip & gold/1=é"))]),
            BridgeCommand::RunActions(vec![("remove_tags_action".into(), json!("trial"))]),
            BridgeCommand::Dismiss {
                button: Some(PressedButton {
                    identifier: "buy".into(),
                    description: "Buy now".into(),
                    cancels: true,
                }),
            },
            BridgeCommand::Dismiss { button: None },
        ]
    );
}

#[test]
fn an_action_of_a_page_reaches_the_app_with_a_key_for_its_answer() {
    let Some(page) = run(
        "run_action",
        &PageEnvironment::default(),
        r#"
        UAirship.runAction("add_custom_event_action", { event_name: "app_opened" }, () => {});
        UAirship.runAction("add_tags_action", "vip", () => {});
        report(posted);
        "#,
    ) else {
        return;
    };

    let commands = commands(&page);
    let [
        BridgeCommand::RunAction {
            name,
            argument,
            callback,
        },
        BridgeCommand::RunAction {
            callback: second, ..
        },
    ] = commands.as_slice()
    else {
        panic!("two actions with callbacks, got {commands:?}");
    };
    assert_eq!(name, "add_custom_event_action");
    assert_eq!(argument, &Some(json!({ "event_name": "app_opened" })));
    assert_ne!(callback, second);
}

#[test]
fn the_answer_of_the_app_reaches_the_callback_of_the_page_once() {
    let finished = action_finished("KEY-0", None);
    let failed = action_finished("KEY-1", Some("Action \"x\" not found"));
    let calls = format!(
        r#"
        const answers = [];
        UAirship.runAction("add_tags_action", "vip", (error, value) => {{
            answers.push({{ error: error === null ? null : error.message, value }});
        }});
        UAirship.runAction("x", null, (error) => {{
            answers.push({{ error: error.message, isError: error instanceof Error }});
        }});
        const keys = posted.map((url) => url.split("/").pop());
        const finished = {finished};
        const failed = {failed};
        eval(finished.replace("KEY-0", keys[0]));
        eval(finished.replace("KEY-0", keys[0]));
        eval(failed.replace("KEY-1", keys[1]));
        report(answers);
        "#,
        finished = Value::from(finished),
        failed = Value::from(failed),
    );

    let Some(page) = run("answers", &PageEnvironment::default(), &calls) else {
        return;
    };

    assert_eq!(
        page,
        json!([
            { "error": null, "value": null },
            { "error": "Action \"x\" not found", "isError": true },
        ])
    );
}

#[test]
fn a_callback_key_cannot_leave_its_place_in_the_answer() {
    let answer = action_finished("'); globalThis.escaped = true; ('", None);
    let calls = format!(
        "eval({answer}); report({{ escaped: globalThis.escaped === true }});",
        answer = Value::from(answer),
    );

    let Some(page) = run("answer_escaping", &PageEnvironment::default(), &calls) else {
        return;
    };

    assert_eq!(page, json!({ "escaped": false }));
}
