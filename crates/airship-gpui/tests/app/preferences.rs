use std::{cell::RefCell, rc::Rc, time::Duration};

use airship_gpui::{ActionContext, open_preference_center, preference_center};
use gpui::{TestAppContext, px, size};
use serde_json::json;

use crate::support::{App, World};

const DELAYS: &str = "bfa3caa1-9b6c-551f-b603-2d8d3066f39f/2d78ca53-94cb-5b57-be6b-54f4ac25360f";
const BOARDING: &str = "bfa3caa1-9b6c-551f-b603-2d8d3066f39f/f480f2d9-00bd-5de4-991f-e36b96e607a5";
const EMAILS: &str = "62ae36a6-af75-5e04-a335-603c76beb187/bb3d4fb4-aff4-552a-868e-f4cfda068dde";
const PHONES: &str = "62ae36a6-af75-5e04-a335-603c76beb187/2f7214e5-1978-529e-ae82-cefdfaec828c";
const TURN_ON: &str =
    "0f01bdf6-bc89-5f17-bac8-bc299b1b13c4/d7328bb9-9e03-5663-9a92-715a46c0ba68/button";
/// The seconds between two confirmation messages in the definition of the mock server.
const RESEND_INTERVAL: u64 = 15;

impl App {
    fn open_preferences_by_action(&mut self) {
        let actions = self.airship.actions().clone();
        let open = json!({ "open_preference_center_action": "tidewater_preferences" });
        let open = open.as_object().unwrap().clone();
        let context = ActionContext::user_interaction();
        self.wait_for(async move { actions.run(&open, context).await });
    }

    /// Puts the preference center on the page, in a window so high that nothing has to be scrolled.
    fn place_preferences(&mut self) {
        self.window.simulate_resize(size(px(800.), px(4000.)));
        self.add_view(|window, cx| preference_center("tidewater_preferences", window, cx));
    }

    fn send_address(&mut self, item: &str, address: &str) {
        self.click(selector(format!("{item}/add")));
        self.until_seen("dialog/panel");
        self.window.simulate_input(address);
        self.click("dialog/submit");
    }

    /// Adds an address in the dialog of `item`. Returns its channel id at the server.
    fn add_address(&mut self, item: &str, address: &str, platform: &str) -> String {
        self.send_address(item, address);
        let id = self.until(platform, |app| {
            let contact = app.airship.contact().id()?;
            let contact = app.server.contact(contact.as_str())?;
            let mut channels = contact.channels.into_iter();
            let added = channels.find(|channel| channel.device_type == platform)?;
            Some(added.channel_id)
        });
        self.close_message();
        id
    }

    fn address_lists_asked_for(&self) -> usize {
        self.server
            .requests_to("/api/contacts/associated_types/*")
            .len()
    }

    /// The dialog that reports a success.
    fn close_message(&mut self) {
        self.click("dialog/submit");
        self.until_gone("dialog/panel");
    }
}

fn selector(name: String) -> &'static str {
    name.leak()
}

#[gpui::test]
fn a_switch_in_the_preference_center_saves(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.open_preferences_by_action();
    app.click(DELAYS);
    app.until("subscription", |app| {
        let channel = app.server.channel(&app.channel_id())?;
        channel
            .subscription_lists
            .contains("sailing_delays")
            .then_some(())
    });
    app.click("airship-preferences-close");
    app.until_gone(DELAYS);
    app.assert_no_violations();
}

#[gpui::test]
fn the_preference_center_follows_the_opt_in(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    cx.update(|cx| open_preference_center("tidewater_preferences", cx))
        .unwrap();
    app.until_seen(DELAYS);
    assert!(!app.sees(BOARDING));
    app.click(TURN_ON);
    app.until_seen(BOARDING);
    assert!(!app.sees(TURN_ON));
    assert!(app.airship.push().is_opted_in());
}

#[gpui::test]
fn preferences_on_a_page_that_is_not_open_yet_ask_for_nothing(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    let window = &mut app.window;
    let view = window.update(|window, cx| preference_center("tidewater_preferences", window, cx));
    app.settle();
    assert_eq!(app.address_lists_asked_for(), 0);
    drop(view);
}

#[gpui::test]
fn the_preference_center_asks_for_the_addresses_once(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.place_preferences();
    app.until_seen(selector(format!("{EMAILS}/add")));
    app.settle();
    assert_eq!(app.address_lists_asked_for(), 1);
}

#[gpui::test]
fn the_app_opens_the_links_of_a_preference_dialog(cx: &mut TestAppContext) {
    let world = World::new();
    let opened = Rc::new(RefCell::new(Vec::new()));
    let seen = opened.clone();
    let options = world.options().on_open_url(move |url, _, _| {
        seen.borrow_mut().push(url.to_string());
        true
    });
    let mut app = world.launch_with(options, cx);
    app.place_preferences();
    app.click(selector(format!("{EMAILS}/add")));
    app.until_seen("dialog/panel");
    app.press("tab");
    app.press("enter");
    app.until("link", |_| opened.borrow().first().cloned());
    assert_eq!(*opened.borrow(), ["https://example.com/terms"]);
    assert_eq!(app.window.opened_url(), None);
}

#[gpui::test]
fn the_app_can_open_its_own_preferences(cx: &mut TestAppContext) {
    let world = World::new();
    let opened = Rc::new(RefCell::new(Vec::new()));
    let log = opened.clone();
    let options = world
        .options()
        .on_open_preference_center(move |id, _| log.borrow_mut().push(id.to_owned()));
    let mut app = world.launch_with(options, cx);
    app.open_preferences_by_action();
    assert_eq!(*opened.borrow(), ["tidewater_preferences"]);
    app.settle();
    assert!(!app.sees("airship-preferences-close"));
}

#[gpui::test]
fn addresses_are_managed_in_the_preference_center(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.place_preferences();
    for (item, address, platform) in [
        (EMAILS, "ada@ferry.example", "email"),
        (PHONES, "4155550100", "sms"),
    ] {
        let id = app.add_address(item, address, platform);
        let resend = selector(format!("{item}/{id}/resend"));
        let remove = selector(format!("{item}/{id}/remove"));

        app.until_seen(remove);
        assert!(!app.sees(resend));
        app.wait(RESEND_INTERVAL);
        app.click(resend);
        app.until_seen("dialog/panel");
        app.close_message();
        let sent = app.server.requests_to("/api/channels/resend");
        let sent = &sent.last().unwrap().body;
        assert_eq!(*sent, json!({ "channel_id": id, "channel_type": platform }));

        app.click(remove);
        app.click("dialog/submit");
        app.until("removal at the server", |app| {
            let contact = app.airship.contact().id()?;
            let contact = app.server.contact(contact.as_str())?;
            let is_gone = contact.channels.iter().all(|it| it.channel_id != id);
            is_gone.then_some(())
        });
        app.until_seen("dialog/panel");
        app.close_message();
        assert!(!app.sees(remove));
    }
    app.assert_no_violations();
}

#[gpui::test]
fn an_address_that_airship_refuses_can_be_corrected(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.place_preferences();
    app.send_address(PHONES, "12345");
    app.until("validation", |app| {
        let checked = app.server.requests_to("/api/channels/sms/format");
        (!checked.is_empty()).then_some(())
    });
    app.settle();
    assert!(app.sees("dialog/panel"));
    let registered = app.server.requests_to("/api/channels/restricted/sms");
    assert!(registered.is_empty());
}

#[gpui::test]
fn a_number_is_not_given_to_the_user_who_logs_in_while_it_is_checked(cx: &mut TestAppContext) {
    const CHECK: &str = "/api/channels/sms/format";
    let mut app = World::new().launch(cx);
    app.place_preferences();
    // Both answers are held as long, so the first number is dealt with before the second.
    app.server.delay_next(CHECK, 2, Duration::from_secs(1));
    app.send_address(PHONES, "4155550100");
    app.until("the check", |app| {
        (!app.server.requests_to(CHECK).is_empty()).then_some(())
    });
    let contact = app.airship.contact().clone();
    app.wait_for(async move { contact.identify("bob").await })
        .unwrap();
    app.until_gone("dialog/panel");

    app.send_address(PHONES, "4155550101");
    let registered = app.until("a registration", |app| {
        let registered = app.server.requests_to("/api/channels/restricted/sms");
        let numbers = registered.iter().map(|it| it.body["msisdn"].clone());
        let numbers: Vec<_> = numbers.collect();
        (!numbers.is_empty()).then_some(numbers)
    });
    assert_eq!(registered, ["4155550101"]);
}
