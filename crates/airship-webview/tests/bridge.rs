use airship_webview::bridge::{BridgeCommand, PressedButton, parse_command};
use serde_json::json;

fn dismissed(button: Option<PressedButton>) -> Option<Vec<BridgeCommand>> {
    Some(vec![BridgeCommand::Dismiss { button }])
}

#[test]
fn close_dismisses_without_a_button() {
    assert_eq!(parse_command("uairship://close"), dismissed(None));
}

#[test]
fn dismiss_without_a_resolution_dismisses_without_a_button() {
    assert_eq!(parse_command("uairship://dismiss"), dismissed(None));
    assert_eq!(parse_command("uairship://dismiss/"), dismissed(None));
}

#[test]
fn dismiss_names_the_button_of_its_resolution() {
    // {"type":"button_click","button_info":{"id":"buy","label":{"text":"Buy now"}}}
    let url = "uairship://dismiss/%7B%22type%22%3A%22button_click%22%2C%22button_info%22%3A%7B%22id%22%3A%22buy%22%2C%22label%22%3A%7B%22text%22%3A%22Buy%20now%22%7D%7D%7D";

    let button = PressedButton {
        identifier: "buy".into(),
        description: "Buy now".into(),
        cancels: false,
    };
    assert_eq!(parse_command(url), dismissed(Some(button)));
}

#[test]
fn a_button_with_the_cancel_behavior_cancels() {
    // {"button_info":{"id":"no","label":{"text":"No"},"behavior":"cancel"}}
    let url = "uairship://dismiss/%7B%22button_info%22%3A%7B%22id%22%3A%22no%22%2C%22label%22%3A%7B%22text%22%3A%22No%22%7D%2C%22behavior%22%3A%22cancel%22%7D%7D";

    let button = PressedButton {
        identifier: "no".into(),
        description: "No".into(),
        cancels: true,
    };
    assert_eq!(parse_command(url), dismissed(Some(button)));
}

#[test]
fn a_resolution_without_a_complete_button_dismisses_without_one() {
    // {"type":"user_dismissed"}
    let no_button = "uairship://dismiss/%7B%22type%22%3A%22user_dismissed%22%7D";
    // {"button_info":{"id":"buy"}}
    let no_label = "uairship://dismiss/%7B%22button_info%22%3A%7B%22id%22%3A%22buy%22%7D%7D";
    let no_json = "uairship://dismiss/%7Bnot%20json";

    assert_eq!(parse_command(no_button), dismissed(None));
    assert_eq!(parse_command(no_label), dismissed(None));
    assert_eq!(parse_command(no_json), dismissed(None));
}

#[test]
fn basic_actions_take_their_values_as_text() {
    let url = "uairship://run-basic-actions?add_tags_action=vip&add_tags_action=gold%20card&open_external_url_action=https%3A%2F%2Fexample.com%2F%3Fa%3D1";

    let actions = vec![
        ("add_tags_action".to_owned(), json!("vip")),
        ("add_tags_action".to_owned(), json!("gold card")),
        (
            "open_external_url_action".to_owned(),
            json!("https://example.com/?a=1"),
        ),
    ];
    assert_eq!(
        parse_command(url),
        Some(vec![BridgeCommand::RunActions(actions)])
    );
}

#[test]
fn a_basic_action_does_not_read_its_value_as_json() {
    let url = "uairship://run-basic-actions?add_tags_action=%5B1%2C2%5D";

    let actions = vec![("add_tags_action".to_owned(), json!("[1,2]"))];
    assert_eq!(
        parse_command(url),
        Some(vec![BridgeCommand::RunActions(actions)])
    );
}

#[test]
fn actions_take_their_values_as_json() {
    // {"event_name":"app_opened","event_value":2.5}
    let url = "uairship://run-actions?add_custom_event_action=%7B%22event_name%22%3A%22app_opened%22%2C%22event_value%22%3A2.5%7D&add_tags_action=%5B%22vip%22%5D";

    let actions = vec![
        (
            "add_custom_event_action".to_owned(),
            json!({ "event_name": "app_opened", "event_value": 2.5 }),
        ),
        ("add_tags_action".to_owned(), json!(["vip"])),
    ];
    assert_eq!(
        parse_command(url),
        Some(vec![BridgeCommand::RunActions(actions)])
    );
}

#[test]
fn no_action_runs_when_one_value_is_not_json() {
    let url = "uairship://run-actions?add_tags_action=%5B%22vip%22%5D&remove_tags_action=%7Bbroken";

    assert_eq!(parse_command(url), Some(vec![]));
}

#[test]
fn an_action_command_without_actions_does_nothing() {
    assert_eq!(parse_command("uairship://run-actions"), Some(vec![]));
    assert_eq!(parse_command("uairship://run-basic-actions?"), Some(vec![]));
}

#[test]
fn an_action_with_a_callback_carries_its_name_its_argument_and_its_key() {
    // {"event_name":"app_opened"}
    let url = "uairship://run-action-cb/add_custom_event_action/%7B%22event_name%22%3A%22app_opened%22%7D/ua-cb-7";

    let command = BridgeCommand::RunAction {
        name: "add_custom_event_action".into(),
        argument: Some(json!({ "event_name": "app_opened" })),
        callback: "ua-cb-7".into(),
    };
    assert_eq!(parse_command(url), Some(vec![command]));
}

#[test]
fn an_argument_that_is_not_json_still_reaches_the_callback() {
    let url = "uairship://run-action-cb/add_tags_action/%7Bbroken/ua-cb-8";

    let command = BridgeCommand::RunAction {
        name: "add_tags_action".into(),
        argument: None,
        callback: "ua-cb-8".into(),
    };
    assert_eq!(parse_command(url), Some(vec![command]));
}

#[test]
fn an_action_with_a_callback_needs_exactly_three_parts() {
    assert_eq!(
        parse_command("uairship://run-action-cb/add_tags_action/%22vip%22"),
        Some(vec![])
    );
    assert_eq!(
        parse_command("uairship://run-action-cb/add_tags_action/%22vip%22/ua-cb-1/more"),
        Some(vec![])
    );
}

#[test]
fn a_named_user_is_trimmed() {
    assert_eq!(
        parse_command("uairship://named_user?id=%20user-1%20"),
        Some(vec![BridgeCommand::SetNamedUser(Some("user-1".into()))])
    );
}

#[test]
fn an_empty_or_missing_named_user_resets_the_contact() {
    let reset = Some(vec![BridgeCommand::SetNamedUser(None)]);

    assert_eq!(parse_command("uairship://named_user?id="), reset);
    assert_eq!(parse_command("uairship://named_user?id=%20"), reset);
    assert_eq!(parse_command("uairship://named_user"), reset);
}

#[test]
fn multi_runs_each_of_its_commands_in_order() {
    let url = "uairship://multi?uairship%3A%2F%2Frun-basic-actions%3Fadd_tags_action%3Dvip&uairship%3A%2F%2Fnamed_user%3Fid%3Duser-1&uairship%3A%2F%2Fclose&";

    let commands = vec![
        BridgeCommand::RunActions(vec![("add_tags_action".to_owned(), json!("vip"))]),
        BridgeCommand::SetNamedUser(Some("user-1".into())),
        BridgeCommand::Dismiss { button: None },
    ];
    assert_eq!(parse_command(url), Some(commands));
}

#[test]
fn multi_skips_what_is_not_a_command() {
    let url = "uairship://multi?https%3A%2F%2Fexample.com%2F&uairship%3A%2F%2Fclose";

    assert_eq!(parse_command(url), dismissed(None));
}

#[test]
fn an_unknown_command_is_taken_and_does_nothing() {
    assert_eq!(parse_command("uairship://unknown/a?b=c"), Some(vec![]));
}

#[test]
fn other_addresses_are_not_commands() {
    assert_eq!(parse_command("https://example.com/uairship://close"), None);
    assert_eq!(parse_command("uairship:close"), None);
    assert_eq!(parse_command("about:blank"), None);
    assert_eq!(parse_command(""), None);
}
