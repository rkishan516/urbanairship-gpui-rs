use std::{cell::RefCell, rc::Rc};

use airship_gpui::{ActionContext, open_preference_center};
use gpui::TestAppContext;
use serde_json::json;

use crate::support::{App, World};

const DELAYS: &str = "bfa3caa1-9b6c-551f-b603-2d8d3066f39f/2d78ca53-94cb-5b57-be6b-54f4ac25360f";
const BOARDING: &str = "bfa3caa1-9b6c-551f-b603-2d8d3066f39f/f480f2d9-00bd-5de4-991f-e36b96e607a5";
const TURN_ON: &str =
    "0f01bdf6-bc89-5f17-bac8-bc299b1b13c4/d7328bb9-9e03-5663-9a92-715a46c0ba68/button";

impl App {
    fn open_preferences_by_action(&mut self) {
        let actions = self.airship.actions().clone();
        let open = json!({ "open_preference_center_action": "tidewater_preferences" });
        let open = open.as_object().unwrap().clone();
        let context = ActionContext::user_interaction();
        self.wait_for(async move { actions.run(&open, context).await });
    }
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
