//! What a page may do, by the address it has.

use airship_gpui::{ActionOutcome, Error, layout::report::Resolution};
use airship_webview::{
    UrlAllowList,
    bridge::{self, PageEnvironment},
    page::{self, PageRequest, PageRules, Visit},
};
use serde_json::{Map, Value, json};

const ALLOWED: &str = "https://www.airship.com/message";
const OTHER: &str = "https://example.com/page";

fn rules() -> PageRules {
    PageRules::new(UrlAllowList::default())
}

fn actions(value: Value) -> Map<String, Value> {
    value.as_object().expect("an object").clone()
}

#[test]
fn a_log_leaves_out_what_an_address_can_say_about_the_user() {
    for (url, logged) in [
        (
            "https://user:pass@shop.example/offer?email=a#b",
            "https://shop.example/offer",
        ),
        (
            "http://127.0.0.1:8080/clip.mp4?token=a",
            "http://127.0.0.1:8080/clip.mp4",
        ),
        ("data:text/html,<p>Dear reader", "data:"),
        ("no address?token=a", "an address that cannot be read"),
    ] {
        assert_eq!(page::for_log(url), logged);
    }
}

#[test]
fn a_message_opens_every_address_unless_the_app_narrows_the_list() {
    let narrow = UrlAllowList::empty()
        .allow_open_url("https://example.com")
        .expect("a pattern");

    assert!(rules().opens(OTHER));
    assert!(PageRules::new(narrow.clone()).opens(OTHER));
    assert!(!PageRules::new(narrow).opens(ALLOWED));
}

#[test]
fn only_a_page_on_the_list_gets_the_bridge() {
    let environment = PageEnvironment::default();

    assert_eq!(
        rules().bridge_script(ALLOWED, &environment),
        Some(bridge::page_script(ALLOWED, &environment)),
    );
    assert_eq!(rules().bridge_script(OTHER, &environment), None);
}

#[test]
fn a_page_that_closes_itself_counts_as_dismissed_by_the_user() {
    assert_eq!(
        rules().requests(ALLOWED, "uairship://close"),
        [PageRequest::Dismiss(Resolution::UserDismissed)],
    );
    assert_eq!(
        rules().requests(ALLOWED, "uairship://dismiss"),
        [PageRequest::Dismiss(Resolution::UserDismissed)],
    );
}

#[test]
fn a_page_that_names_its_button_counts_as_a_click_on_that_button() {
    let call = "uairship://dismiss/%7B%22button_info%22%3A%7B%22id%22%3A%22buy%22%2C%22label%22\
                %3A%7B%22text%22%3A%22Buy%22%7D%7D%7D";

    assert_eq!(
        rules().requests(ALLOWED, call),
        [PageRequest::Dismiss(Resolution::ButtonClick {
            button_identifier: "buy".into()
        })],
    );
}

#[test]
fn the_calls_of_a_page_that_is_not_on_the_list_do_not_count() {
    assert_eq!(rules().requests(OTHER, "uairship://close"), []);
    assert_eq!(
        rules().requests(OTHER, "uairship://run-basic-actions?add_tags_action=a"),
        [],
    );
    assert_eq!(rules().requests("about:blank", "uairship://close"), []);
}

#[test]
fn a_command_belongs_to_the_page_that_showed_when_it_was_given() {
    let mut visit = Visit::default();
    assert_eq!(visit.source(), None);

    visit.began(OTHER.into());
    let given = visit.source().map(str::to_owned);
    visit.began(ALLOWED.into());

    assert_eq!(given.as_deref(), Some(OTHER));
    assert_eq!(visit.source(), Some(ALLOWED));
}

#[test]
fn what_is_not_a_command_asks_for_nothing() {
    assert_eq!(rules().requests(ALLOWED, "hello"), []);
    assert_eq!(rules().requests(ALLOWED, "https://example.com/close"), []);
}

#[test]
fn actions_of_one_call_run_together() {
    let call = "uairship://run-basic-actions?add_tags_action=a&remove_tags_action=b";

    assert_eq!(
        rules().requests(ALLOWED, call),
        [PageRequest::RunActions(actions(json!({
            "add_tags_action": "a",
            "remove_tags_action": "b",
        })))],
    );
}

#[test]
fn an_action_that_a_call_names_twice_runs_twice() {
    let call = "uairship://run-basic-actions?add_tags_action=a&add_tags_action=b";

    assert_eq!(
        rules().requests(ALLOWED, call),
        [
            PageRequest::RunActions(actions(json!({ "add_tags_action": "a" }))),
            PageRequest::RunActions(actions(json!({ "add_tags_action": "b" }))),
        ],
    );
}

#[test]
fn an_action_with_a_callback_runs_and_the_page_hears_how_it_ended() {
    let message = "uairship://run-action-cb/add_tags_action/%22a%22/ua-cb-1";

    let requests = rules().requests(ALLOWED, message);
    let [PageRequest::RunAction(call)] = requests.as_slice() else {
        panic!("one action, got {requests:?}");
    };
    assert_eq!(
        (call.name.as_str(), &call.argument),
        ("add_tags_action", &json!("a"))
    );
    let missing = Error::InvalidValue("no tag".into());
    let failed = missing.to_string();
    for (outcome, error) in [
        (None, None),
        (Some(ActionOutcome::Done), None),
        (
            Some(ActionOutcome::Unknown),
            Some("Action add_tags_action not found"),
        ),
        (Some(ActionOutcome::Failed(missing)), Some(failed.as_str())),
    ] {
        assert_eq!(
            call.answer(outcome.as_ref()),
            bridge::only_in(ALLOWED, &bridge::action_finished("ua-cb-1", error)),
        );
    }
}

#[test]
fn an_action_whose_argument_is_not_json_does_not_run_and_the_page_hears_why() {
    let call = "uairship://run-action-cb/add_tags_action/a%7B/ua-cb-2";

    assert_eq!(
        rules().requests(ALLOWED, call),
        [PageRequest::Answer(bridge::only_in(
            ALLOWED,
            &bridge::action_finished("ua-cb-2", Some("Unable to decode arguments payload")),
        ))],
    );
}

#[test]
fn a_page_names_the_user_or_resets_the_contact() {
    assert_eq!(
        rules().requests(ALLOWED, "uairship://named_user?id=user-1"),
        [PageRequest::SetNamedUser(Some("user-1".into()))],
    );
    assert_eq!(
        rules().requests(ALLOWED, "uairship://named_user"),
        [PageRequest::SetNamedUser(None)],
    );
}

#[test]
fn the_calls_of_one_message_keep_their_order() {
    let call = "uairship://multi?uairship%3A%2F%2Frun-basic-actions%3Fadd_tags_action%3Da&\
                uairship%3A%2F%2Fclose";

    assert_eq!(
        rules().requests(ALLOWED, call),
        [
            PageRequest::RunActions(actions(json!({ "add_tags_action": "a" }))),
            PageRequest::Dismiss(Resolution::UserDismissed),
        ],
    );
}
