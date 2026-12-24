use std::time::Duration;

use airship_preference_view::{
    ContactChannel, ContactChannelKind, NewContactChannel, PreferenceCenterEvent,
    PreferenceCenterText,
};
use gpui::TestAppContext;
use serde_json::{Value, json};

use crate::{
    center, channel,
    fake::{Fake, down},
    screen::{Screen, open},
};

const FAILED: &str = "That did not work. Please try again.";
const NOT_LOADED: &str = "This list could not be loaded.";

fn prompt(title: &str, submit: &str, done: &str) -> Value {
    json!({
        "type": "prompt",
        "display": {
            "title": title, "description": "Please check it.",
            "footer": "Read our [terms](https://example.com/terms)."
        },
        "submit_button": { "text": submit },
        "cancel_button": { "text": "Not now" },
        "on_submit": { "name": done, "button": { "text": "Fine" } }
    })
}

fn resend(interval: u64) -> Value {
    json!({
        "interval": interval, "message": "Not confirmed yet", "button": { "text": "Send again" },
        "on_success": { "name": "Sent again", "button": { "text": "Fine" } }
    })
}

fn emails(interval: u64) -> Value {
    json!({
        "type": "contact_management", "id": "emails", "platform": "email",
        "display": { "name": "Mail" }, "empty_message": "No mail yet",
        "add": {
            "button": { "text": "Add mail" },
            "view": prompt("New mail address", "Save", "Look into your inbox")
        },
        "remove": {
            "button": { "content_description": "Take away" },
            "view": prompt("Really remove it?", "Yes", "It is gone")
        },
        "registration_options": {
            "type": "double_opt_in", "address_label": "Your address",
            "properties": { "source": "prefs" }, "resend": resend(interval),
            "error_messages": { "invalid": "Not an address", "default": "Try later" }
        }
    })
}

fn sender(id: &str, code: &str, country: &str) -> Value {
    json!({ "sender_id": id, "country_calling_code": code, "display_name": country })
}

fn phones(senders: Value) -> Value {
    json!({
        "type": "contact_management", "id": "phones", "platform": "sms",
        "display": { "name": "Phones" }, "empty_message": "No phones yet",
        "add": { "button": { "text": "Add phone" }, "view": prompt("New phone", "Save", "Sent") },
        "registration_options": {
            "type": "opt_in", "country_label": "From where", "senders": senders,
            "error_messages": { "invalid": "Not a number", "default": "Try later" }
        }
    })
}

fn mail(id: &str, address: &str, is_opted_in: bool) -> ContactChannel {
    ContactChannel {
        channel_id: id.into(),
        kind: ContactChannelKind::Email,
        address: address.into(),
        is_opted_in,
    }
}

fn with(items: Value, addresses: Vec<ContactChannel>) -> Fake {
    let fake = Fake::new(center(items));
    fake.server().addresses = Some(addresses);
    fake
}

fn wait(screen: &mut Screen<'_>, seconds: u64) {
    let time = Duration::from_secs(seconds);
    screen.cx.executor().advance_clock(time);
    screen.cx.run_until_parked();
}

fn added(fake: &Fake) -> Vec<NewContactChannel> {
    fake.server().added.clone()
}

#[gpui::test]
fn addresses_are_left_out_if_the_host_does_not_manage_them(cx: &mut TestAppContext) {
    let mut definition = center(json!([emails(5)]));
    definition["sections"][0]["display"] = json!({ "name": "Where to reach you" });
    let mut screen = open(&Fake::new(definition), cx);
    assert!(!screen.says("Mail"));
    assert!(!screen.says("Where to reach you"));
}

#[gpui::test]
fn each_address_is_shown_with_what_can_be_done_about_it(cx: &mut TestAppContext) {
    let senders = json!([sender("1", "+44", "United Kingdom")]);
    let fake = with(
        json!([emails(0), phones(senders)]),
        vec![
            mail("a", "a***@x.com", true),
            mail("b", "b***@x.com", false),
        ],
    );
    let mut screen = open(&fake, cx);
    for words in [
        "Mail",
        "a hidden @x.com",
        "Not confirmed yet",
        "No phones yet",
    ] {
        assert!(screen.says(words), "{words}");
    }
    assert!(!screen.says("No mail yet"));
    for name in [
        "Take away, a hidden @x.com",
        "Send again, b hidden @x.com",
        "Take away, b hidden @x.com",
        "Add mail",
        "Add phone",
    ] {
        screen.press("tab");
        assert_eq!(screen.focused().as_deref(), Some(name));
    }
    assert!(screen.find("Send again, a hidden @x.com").is_none());
}

#[gpui::test]
fn a_number_cannot_be_added_without_somebody_to_send_from(cx: &mut TestAppContext) {
    let mut screen = open(&with(json!([phones(json!([]))]), Vec::new()), cx);
    assert!(screen.says("No phones yet"));
    assert!(screen.find("Add phone").is_none());
}

#[gpui::test]
fn an_email_address_is_added_with_the_keyboard(cx: &mut TestAppContext) {
    let fake = with(json!([emails(5)]), Vec::new());
    let mut screen = open(&fake, cx);
    screen.press("tab enter");
    assert!(screen.says("New mail address"));
    assert!(screen.says("Your address"));
    screen.cx.simulate_input(" me@example.com ");
    fake.hold();
    screen.press("enter enter");
    fake.flow();

    assert!(screen.says("Look into your inbox"));
    let properties = json!({ "source": "prefs" }).as_object().unwrap().clone();
    let address = "me@example.com".into();
    assert_eq!(
        added(&fake),
        [NewContactChannel::Email {
            address,
            properties
        }],
        "it is sent once"
    );
    assert_eq!(screen.focused().as_deref(), Some("Fine"));
    screen.press("enter");
    assert!(!screen.says("Look into your inbox"));
    assert!(screen.says("me@example.com"));
    assert_eq!(screen.focused().as_deref(), Some("Add mail"));
}

#[gpui::test]
fn a_phone_number_goes_with_the_country_that_was_chosen(cx: &mut TestAppContext) {
    let senders = json!([
        sender("1", "+44", "United Kingdom"),
        sender("1", "+49", "Germany")
    ]);
    let fake = with(json!([phones(senders)]), Vec::new());
    let mut screen = open(&fake, cx);
    screen.click("Add phone");
    screen.cx.simulate_input("0151 / 234-567");
    screen.press("shift-tab");
    assert_eq!(screen.focused().as_deref(), Some("From where"));
    screen.press("enter down enter");
    screen.click("Save");

    let [NewContactChannel::Sms { number, sender }] = &added(&fake)[..] else {
        panic!("one number was expected: {:?}", added(&fake));
    };
    assert_eq!(number, "0151234567");
    assert_eq!(sender.display_name, "Germany");
    assert!(screen.says("Sent"));
}

#[gpui::test]
fn an_address_that_cannot_be_right_is_not_sent(cx: &mut TestAppContext) {
    let senders = json!([sender("1", "+44", "United Kingdom")]);
    let fake = with(json!([emails(5), phones(senders)]), Vec::new());
    let mut screen = open(&fake, cx);
    for (add, typed, mistake) in [
        ("Add mail", "", "Not an address"),
        ("Add mail", "me", "Not an address"),
        ("Add mail", "me@home", "Not an address"),
        ("Add mail", "me@ex ample.com", "Not an address"),
        ("Add phone", "call me", "Not a number"),
    ] {
        screen.click(add);
        screen.cx.simulate_input(typed);
        screen.click("Save");
        assert!(screen.says(mistake), "{typed}");
        let focused = screen.focused().unwrap();
        assert!(focused.ends_with(mistake), "{focused}");
        screen.cx.simulate_input("x");
        assert!(!screen.says(mistake), "the mistake may be corrected by now");
        screen.click("Not now");
    }
    assert_eq!(added(&fake), []);
}

#[gpui::test]
fn the_dialog_says_why_an_address_was_not_added(cx: &mut TestAppContext) {
    let fake = with(json!([emails(5)]), Vec::new());
    let mut screen = open(&fake, cx);
    let mut events = screen.events();
    screen.click("Add mail");
    screen.cx.simulate_input("me@example.com");
    fake.server().takes_no_address = true;
    screen.click("Save");
    assert!(screen.says("Not an address"));

    fake.server().offline = true;
    screen.click("Save");
    assert!(screen.says("Try later"));
    assert_eq!(
        events.try_recv().ok(),
        Some(PreferenceCenterEvent::ContactChannelFailed(down()))
    );

    fake.server().offline = false;
    fake.server().takes_no_address = false;
    screen.click("Save");
    assert!(screen.says("Look into your inbox"));
}

#[gpui::test]
fn a_dialog_that_was_closed_hears_nothing_of_its_request(cx: &mut TestAppContext) {
    let fake = with(json!([emails(5)]), Vec::new());
    let mut screen = open(&fake, cx);
    screen.click("Add mail");
    screen.cx.simulate_input("me@example.com");
    fake.hold();
    screen.click("Save");
    screen.press("escape");
    screen.click("Add mail");
    screen.cx.simulate_input("other");
    fake.flow();
    assert!(!screen.says("Look into your inbox"));
    assert!(screen.says("other"), "the second dialog keeps its content");
    screen.press("escape");
    assert!(screen.says("me@example.com"), "the address was added");
}

#[gpui::test]
fn another_confirmation_can_be_asked_for_after_a_while(cx: &mut TestAppContext) {
    const AGAIN: &str = "Send again, me@example.com";
    let fake = with(
        json!([emails(30)]),
        vec![mail("a", "me@example.com", false)],
    );
    let mut screen = open(&fake, cx);
    assert!(screen.says("Not confirmed yet"));
    screen.click(AGAIN);
    assert_eq!(fake.server().resent, ["a"]);
    assert!(screen.says("Sent again"));
    screen.click("Fine");
    assert!(screen.find(AGAIN).is_none());
    wait(&mut screen, 29);
    assert!(screen.find(AGAIN).is_none());
    // A refresh does not start the wait again.
    screen.update(|view, cx| view.refresh(cx));
    wait(&mut screen, 1);

    fake.server().offline = true;
    screen.click(AGAIN);
    assert!(screen.says(FAILED));
    assert!(
        screen.find(AGAIN).is_some(),
        "it can be tried again at once"
    );
}

#[gpui::test]
fn a_new_address_has_just_got_its_message(cx: &mut TestAppContext) {
    const AGAIN: &str = "Send again, me@example.com";
    let fake = with(json!([emails(30)]), Vec::new());
    let mut screen = open(&fake, cx);
    screen.click("Add mail");
    screen.cx.simulate_input("me@example.com");
    screen.click("Save");
    screen.click("Fine");
    assert!(screen.says("Not confirmed yet"));
    wait(&mut screen, 29);
    assert!(screen.find(AGAIN).is_none());
    wait(&mut screen, 1);
    assert!(screen.find(AGAIN).is_some());
}

#[gpui::test]
fn an_absurd_wait_is_survived(cx: &mut TestAppContext) {
    let fake = with(
        json!([emails(u64::MAX)]),
        vec![mail("a", "me@example.com", false)],
    );
    let mut screen = open(&fake, cx);
    screen.click("Send again, me@example.com");
    assert!(screen.says("Sent again"));
}

#[gpui::test]
fn addresses_that_do_not_load_leave_the_rest_usable(cx: &mut TestAppContext) {
    let fake = with(
        json!([channel("sport", "Sport"), emails(30)]),
        vec![mail("a", "me@example.com", false)],
    );
    fake.server().addresses_offline = true;
    let mut screen = open(&fake, cx);
    assert!(screen.says(NOT_LOADED));
    assert!(!screen.says("No mail yet"), "nobody knows that");
    for name in ["Sport", "Try again", "Add mail"] {
        screen.press("tab");
        assert_eq!(screen.focused().as_deref(), Some(name));
    }
    screen.click("Sport");
    assert_eq!(fake.server().channel_lists, ["sport"]);

    let mut events = screen.events();
    screen.click("Try again");
    assert!(screen.says(NOT_LOADED));
    fake.server().addresses_offline = false;
    screen.click("Try again");
    assert!(!screen.says(NOT_LOADED));
    assert!(screen.find("Send again, me@example.com").is_some());
    let events: Vec<_> = std::iter::from_fn(|| events.try_recv().ok()).collect();
    assert_eq!(
        events,
        [
            PreferenceCenterEvent::ContactChannelFailed(down()),
            PreferenceCenterEvent::Loaded,
            PreferenceCenterEvent::Loaded
        ]
    );
}

#[gpui::test]
fn addresses_stay_if_they_cannot_be_loaded_again(cx: &mut TestAppContext) {
    let fake = with(json!([emails(5)]), vec![mail("a", "me@example.com", true)]);
    let mut screen = open(&fake, cx);
    fake.server().addresses_offline = true;
    screen.update(|view, cx| view.refresh(cx));
    assert!(screen.says("me@example.com"));
    assert!(screen.says(NOT_LOADED));
}

#[gpui::test]
fn the_app_opens_the_links_of_a_dialog(cx: &mut TestAppContext) {
    let fake = with(json!([emails(5)]), Vec::new());
    let mut screen = open(&fake, cx);
    screen.click("Add mail");
    screen.press("tab enter");
    assert_eq!(fake.server().opened_links, ["https://example.com/terms"]);
}

#[gpui::test]
fn an_open_dialog_takes_new_words(cx: &mut TestAppContext) {
    let mut phones = phones(json!([
        sender("1", "+44", "United Kingdom"),
        sender("1", "+49", "Germany")
    ]));
    let options = phones["registration_options"].as_object_mut().unwrap();
    options.remove("country_label");
    options.remove("error_messages");
    let mut screen = open(&with(json!([phones]), Vec::new()), cx);
    screen.click("Add phone");
    screen.click("Save");
    screen.update(|view, cx| {
        let text = PreferenceCenterText {
            phone: "Telefon".into(),
            country: "Land".into(),
            invalid_address: "Bitte pruefen".into(),
            ..PreferenceCenterText::default()
        };
        view.set_text(text, cx);
    });
    assert_eq!(screen.focused().as_deref(), Some("Telefon. Bitte pruefen"));
    screen.press("shift-tab");
    assert_eq!(screen.focused().as_deref(), Some("Land"));
}

#[gpui::test]
fn an_address_is_removed_after_a_question(cx: &mut TestAppContext) {
    const REMOVE: &str = "Take away, me@example.com";
    let fake = with(json!([emails(5)]), vec![mail("a", "me@example.com", true)]);
    let mut screen = open(&fake, cx);
    screen.press("tab enter");
    assert!(screen.says("Really remove it?"));
    assert_eq!(screen.focused().as_deref(), Some("Not now"));
    screen.press("enter");
    assert!(!screen.says("Really remove it?"));
    assert_eq!(screen.focused().as_deref(), Some(REMOVE));

    fake.hold();
    screen.press("enter tab enter");
    assert!(screen.find(REMOVE).is_none(), "it goes at once");
    assert!(screen.says("No mail yet"));
    screen.update(|view, cx| view.refresh(cx));
    fake.answer();
    screen.cx.run_until_parked();
    assert!(screen.find(REMOVE).is_none());
    fake.flow();
    assert!(screen.says("It is gone"));
    assert_eq!(fake.server().addresses, Some(Vec::new()));
    screen.press("enter");
    assert!(!screen.says("It is gone"));
    screen.press("tab");
    assert_eq!(screen.focused().as_deref(), Some("Add mail"));
}

#[gpui::test]
fn an_address_that_could_not_be_removed_comes_back(cx: &mut TestAppContext) {
    const REMOVE: &str = "Take away, me@example.com";
    let fake = with(json!([emails(5)]), vec![mail("a", "me@example.com", true)]);
    let mut screen = open(&fake, cx);
    let mut events = screen.events();
    fake.server().offline = true;
    screen.click(REMOVE);
    screen.click("Yes");
    assert!(screen.find(REMOVE).is_some());
    assert!(screen.says(FAILED));
    assert!(!screen.says("It is gone"));
    assert_eq!(
        events.try_recv().ok(),
        Some(PreferenceCenterEvent::ContactChannelFailed(down()))
    );
}

#[gpui::test]
fn the_next_contact_sees_nothing_of_the_last_one(cx: &mut TestAppContext) {
    let fake = with(
        json!([emails(5), channel("sport", "Sport")]),
        vec![mail("a", "me@example.com", true)],
    );
    let mut screen = open(&fake, cx);
    screen.press("tab tab enter");
    screen.cx.simulate_input("second@example.com");
    fake.hold();
    screen.press("enter");
    fake.server().release_later_calls();
    fake.server().addresses = Some(Vec::new());
    screen.update(|view, cx| view.contact_changed(cx));
    assert!(!screen.says("New mail address"), "the dialog is gone");
    assert!(!screen.says("me@example.com"));

    fake.server().offline = true;
    fake.answer();
    screen.cx.run_until_parked();
    assert!(!screen.says(FAILED), "that was about the last contact");
    screen.press("tab");
    assert_eq!(screen.focused().as_deref(), Some("Add mail"));
}

#[gpui::test]
fn a_dialog_fits_into_a_small_window(cx: &mut TestAppContext) {
    let fake = with(json!([emails(5)]), Vec::new());
    let mut screen = open(&fake, cx);
    screen.click("Add mail");
    screen.resize(260., 200.);
    let panel = screen.cx.debug_bounds("dialog/panel").unwrap();
    let window = screen.window();
    assert!(panel.is_contained_within(&window), "{panel:?} {window:?}");
}
