//! Views that the app keeps while its windows come and go.

use airship_gpui::{AirshipLayer, Error};
use gpui::{
    AppContext, Context, Entity, IntoElement, Render, TestAppContext, Window, div, prelude::*,
};
use serde_json::json;

use crate::{
    places::{Deals, Folder, OFFER, Tab, for_the_tab, story, world},
    support::{World, open_page, way_out},
};

/// A window that draws a layer from before it.
struct Kept(Entity<AirshipLayer>);

impl Render for Kept {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// The app keeps the view while its window is closed, and shows it in the next one.
#[gpui::test]
fn a_story_in_a_view_that_outlived_its_window_stands_still(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", story())]).launch(cx);
    let first = app.add_folder(Tab::Open, Deals::new);
    let deals = first.read_with(&app.window, |folder, _| folder.content.clone());
    app.settle();
    drop(first);
    app.move_to_a_new_window(cx);
    let second = app.add_view(|_, cx| {
        cx.new(|_| Folder {
            content: deals,
            tab: Tab::Open,
        })
    });
    app.open_screen("deals");
    app.settle();
    app.until_seen(OFFER);
    app.until_events("in_app_page_view", 1);
    app.turn(&second, Tab::Left);
    app.wait(20);
    assert_eq!(app.count("in_app_page_view"), 1);
    assert_eq!(app.count("in_app_resolution"), 0);
}

/// Such a message has an exit motion only if its layout names one.
fn fading() -> serde_json::Value {
    let fade = json!({ "type": "fade", "duration_milliseconds": 1000 });
    let mut offer = for_the_tab("deals", way_out(json!({})));
    offer["message"]["display"]["layout"]["presentation"]["default_placement"]["transition"] =
        json!({ "in": fade, "out": fade });
    offer
}

fn leaves_while_its_window_closes(app_keeps_the_view: bool, cx: &mut TestAppContext) {
    let mut app = world([fading()]).launch(cx);
    let folder = app.add_folder(Tab::Open, Deals::new);
    let deals = folder.read_with(&app.window, |folder, _| folder.content.clone());
    let _kept = app_keeps_the_view.then_some(deals);
    drop(folder);
    app.open_screen("deals");
    app.click(OFFER);
    assert!(app.sees(OFFER), "it is on its way out");
    app.window.update(|window, _| window.remove_window());
    (app.page, app.window) = open_page(cx);
    app.until_events("in_app_resolution", 1);
    app.wait(3);
    assert_eq!(app.count("in_app_resolution"), 1);
}

#[gpui::test]
fn an_embedded_message_that_leaves_with_its_window_is_reported_once(cx: &mut TestAppContext) {
    leaves_while_its_window_closes(false, cx);
}

#[gpui::test]
fn an_embedded_message_that_leaves_in_a_kept_view_is_reported_once(cx: &mut TestAppContext) {
    leaves_while_its_window_closes(true, cx);
}

#[gpui::test]
fn quitting_sends_the_end_of_an_embedded_message_that_was_leaving(cx: &mut TestAppContext) {
    let mut app = world([fading()]).launch(cx);
    app.add_folder(Tab::Open, Deals::new);
    app.open_screen("deals");
    app.click(OFFER);
    let server = app.server.clone();
    cx.quit();
    assert_eq!(server.events_of_type("in_app_resolution").len(), 1);
}

/// The app opened its window although `init` failed, and tries again later.
#[gpui::test]
fn a_layer_from_before_the_start_shows_messages(cx: &mut TestAppContext) {
    let world = World::with_scene("deals", way_out(json!({})));
    let options = world
        .options()
        .before_start(|_, _| Err(Error::InvalidConfiguration("no consent yet".into())));
    assert!(cx.update(|cx| airship_gpui::init(options, cx)).is_err());
    let (page, window) = open_page(cx);
    let mut app = world.launch(cx);
    app.window.update(|window, _| window.remove_window());
    (app.page, app.window) = (page, window);
    app.window.update(|window, _| window.activate_window());
    app.open_screen("deals");
    app.settle();
    app.until_seen(OFFER);
}

/// Nobody sees the story while the app has no window.
#[gpui::test]
fn a_story_stands_still_between_two_windows(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", story())]).launch(cx);
    let first = app.add_folder(Tab::Open, Deals::new);
    let deals = first.read_with(&app.window, |folder, _| folder.content.clone());
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.until_events("in_app_page_view", 1);
    drop(first);
    app.window.update(|window, _| window.remove_window());
    app.wait(20);
    (app.page, app.window) = open_page(cx);
    let tab = Tab::Open;
    app.add_view(|_, cx| {
        cx.new(|_| Folder {
            content: deals,
            tab,
        })
    });
    app.until_seen(OFFER);
    assert_eq!(app.count("in_app_page_view"), 1);
    app.wait(12);
    app.until_events("in_app_page_view", 3);
    app.until_events("in_app_resolution", 1);
    assert_eq!(app.count("in_app_display"), 1);
}

/// The app keeps the view while it has no window, and a message comes meanwhile.
#[gpui::test]
fn a_view_without_a_window_shows_later_what_came(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", way_out(json!({})))]).launch(cx);
    let first = app.add_folder(Tab::Open, Deals::new);
    let deals = first.read_with(&app.window, |folder, _| folder.content.clone());
    drop(first);
    app.window.update(|window, _| window.remove_window());
    app.open_screen("deals");
    app.settle();
    (app.page, app.window) = open_page(cx);
    let tab = Tab::Open;
    app.add_view(|_, cx| {
        cx.new(|_| Folder {
            content: deals,
            tab,
        })
    });
    app.click(OFFER);
    app.until_gone(OFFER);
}

/// The app keeps the layer while its window is closed, and draws it in the next one.
#[gpui::test]
fn a_layer_that_outlived_its_window_shows_messages(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    let layer = app
        .page
        .read_with(&app.window, |page, _| page.layer.clone());
    app.window.update(|window, _| window.remove_window());
    let (_, window) = cx.add_window_view(|_, _| Kept(layer));
    window.update(|window, _| window.activate_window());
    app.window = window.clone();
    app.settle();
    app.open_screen("deals");
    app.click("see_deals");
    app.until_gone("see_deals");
}
