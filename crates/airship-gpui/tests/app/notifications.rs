//! How long notifications stay, where they are, and how somebody gets at them.

use std::{cell::Cell, rc::Rc, time::Duration};

use airship_gpui::{
    AirshipLayer, Feature, handle_notification_response,
    ui::{ToastAlign, ToastEdge},
};
use gpui::{
    AppContext, Bounds, Entity, FocusHandle, Focusable, IntoElement, Modifiers, ParentElement,
    Pixels, Point, Render, ScrollDelta, ScrollEvent, SharedString, Styled,
    SystemNotificationResponse, TestAppContext, WindowOptions, div, point, prelude::*, px,
};
use serde_json::{Value, json};

use crate::{
    places::story,
    support::{App, World, open_page, scene_on_screen, way_out},
};

pub const CARD: &str = "airship-notification-open";
const DISMISS: &str = "airship-notification-dismiss";

/// With a button that is `airship-notification-<id>` in the tests.
fn note(id: &str) -> Value {
    json!({
        "send_id": id,
        "body": "The 9:40 is boarding",
        "buttons": [{ "id": id, "label": "Pick a seat" }],
    })
}

pub fn lasting(id: &str) -> Value {
    let mut note = note(id);
    note["require_interaction"] = true.into();
    note
}

fn button_of(id: &str) -> &'static str {
    format!("airship-notification-{id}").leak()
}

/// A message that a click beside it closes.
fn world_with_message() -> World {
    let mut scene = scene_on_screen("deals", way_out(json!({})));
    let presentation = &mut scene["message"]["display"]["layout"]["presentation"];
    presentation["dismiss_on_touch_outside"] = true.into();
    let world = World::new();
    world.set_messages(json!([scene]));
    world
}

impl App {
    /// Lets time pass for the user, second by second.
    fn wait_seconds(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.window.executor().advance_clock(Duration::from_secs(1));
            self.window.run_until_parked();
        }
        self.settle();
    }

    pub fn show(&mut self, note: Value) {
        let id = note["send_id"].as_str().unwrap().to_owned();
        self.push(note);
        self.until_seen(button_of(&id));
        self.settle();
    }

    pub fn focused(&mut self) -> Option<FocusHandle> {
        self.window.update(|window, cx| {
            let focused = window.focused(cx);
            focused.filter(|focused| focused.is_rendered(window))
        })
    }

    fn own_button(&mut self) -> Option<FocusHandle> {
        let page = self.page.clone();
        Some(self.window.update(|_, cx| page.focus_handle(cx)))
    }

    fn viewport(&mut self) -> Bounds<Pixels> {
        let size = self.window.update(|window, _| window.viewport_size());
        Bounds::new(point(px(0.), px(0.)), size)
    }

    fn is_in_view(&mut self, selector: &'static str) -> bool {
        let viewport = self.viewport();
        let bounds = self.window.debug_bounds(selector);
        bounds.is_some_and(|it| viewport.contains(&it.center()))
    }

    fn point_at(&mut self, position: Point<Pixels>) {
        self.window
            .simulate_mouse_move(position, None, Modifiers::none());
    }

    fn close_window(&mut self) {
        self.window.update(|window, _| window.remove_window());
        self.window.run_until_parked();
    }

    /// The tag of the system notification that comes after `count` others.
    fn system_notification_after(&mut self, count: usize) -> SharedString {
        self.until("notification", |app| {
            let mut shown = app.window.shown_system_notifications().into_iter();
            shown.nth(count)
        })
        .tag
    }
}

#[gpui::test]
fn a_card_waits_for_the_first_window(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.close_window();
    app.push(note("early"));
    app.wait_seconds(9);
    (app.page, app.window) = open_page(cx);
    app.until_seen(CARD);
    app.wait_seconds(6);
    assert!(app.sees(CARD), "it had only six seconds");
    app.wait_seconds(3);
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn a_card_waits_while_the_user_is_in_another_app(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.window.deactivate_window();
    app.show(note("away"));
    app.wait_seconds(30);
    assert!(app.sees(CARD));
    app.window.update(|window, _| window.activate_window());
    app.wait_seconds(4);
    assert!(app.sees(CARD));
    app.wait_seconds(5);
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn time_goes_on_in_the_next_window(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(note("moving"));
    app.wait_seconds(4);
    app.close_window();
    app.wait_seconds(30);
    (app.page, app.window) = open_page(cx);
    app.until_seen(CARD);
    app.wait_seconds(9);
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn cards_stay_under_the_pointer(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(note("first"));
    app.show(note("second"));
    let on_it = app.until_seen(button_of("second")).center();
    app.point_at(on_it);
    app.wait_seconds(20);
    assert!(app.sees(button_of("first")) && app.sees(button_of("second")));
    app.point_at(point(px(5.), px(5.)));
    app.wait_seconds(9);
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn a_new_version_of_a_card_stays_under_the_pointer(cx: &mut TestAppContext) {
    let version = |id| {
        let mut note = note(id);
        note["tag"] = "gate".into();
        note
    };
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(version("first"));
    let on_it = app.until_seen(CARD).center();
    app.point_at(on_it);
    app.show(version("second"));
    assert!(!app.sees(button_of("first")));
    app.wait_seconds(20);
    assert!(app.sees(CARD));
    app.point_at(point(px(5.), px(5.)));
    app.wait_seconds(9);
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn a_card_leaves_if_the_pointer_left_it_unseen(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(note("boarding"));
    let on_it = app.until_seen(CARD).center();
    app.point_at(on_it);
    app.draw_layer(false);
    app.point_at(point(px(5.), px(5.)));
    app.draw_layer(true);
    assert!(app.sees(CARD));
    app.wait_seconds(9);
    assert!(!app.sees(CARD));
}

fn a_card_taller_than_the_window_can_go(edge: ToastEdge, cx: &mut TestAppContext) {
    let world = World::new();
    let options = world.options().notification_position(edge, ToastAlign::End);
    let mut app = world.launch_with(options, cx);
    app.opt_in();
    let long = |id| {
        let mut note = note(id);
        note["body"] = "The 9:40 is boarding. ".repeat(150).into();
        note
    };
    app.show(long("first"));
    assert!(app.until_seen(CARD).size.height > app.viewport().size.height);
    assert!(app.is_in_view(DISMISS));
    app.click(DISMISS);
    app.until_gone(CARD);

    app.point_at(point(px(5.), px(5.)));
    app.show(long("second"));
    app.wait_seconds(5);
    assert!(app.sees(CARD));
    app.wait_seconds(4);
    assert!(!app.sees(CARD));
}

#[gpui::test]
fn a_card_taller_than_the_window_can_go_from_the_top(cx: &mut TestAppContext) {
    a_card_taller_than_the_window_can_go(ToastEdge::Top, cx);
}

#[gpui::test]
fn a_card_taller_than_the_window_can_go_from_the_bottom(cx: &mut TestAppContext) {
    a_card_taller_than_the_window_can_go(ToastEdge::Bottom, cx);
}

#[gpui::test]
fn a_card_is_used_above_an_open_message(cx: &mut TestAppContext) {
    let mut app = world_with_message().launch(cx);
    app.opt_in();
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.show(lasting("boarding"));
    let in_message = app.focused();
    assert!(in_message.is_some());

    app.click(DISMISS);
    app.until_gone(CARD);
    app.settle();
    assert!(app.sees("see_deals"), "the click was not meant for it");
    assert_eq!(app.focused(), in_message, "it still has the keyboard");

    app.window
        .simulate_click(point(px(5.), px(5.)), Modifiers::none());
    app.until_gone("see_deals");
}

#[gpui::test]
fn the_keyboard_goes_from_a_message_to_the_cards_and_back(cx: &mut TestAppContext) {
    let mut app = world_with_message().launch(cx);
    app.opt_in();
    app.open_screen("deals");
    app.until_seen("see_deals");
    let in_message = app.focused();
    app.press("f6");
    assert_eq!(app.focused(), in_message, "there are no cards");

    app.show(note("first"));
    app.show(note("second"));
    app.press("f6");
    assert_ne!(app.focused(), in_message);
    app.wait_seconds(20);
    assert!(app.sees(button_of("first")), "somebody is reading them");
    app.press("escape");
    assert_eq!(app.focused(), in_message);
    assert!(app.sees("see_deals"));

    // The newest card has the focus first: its text, its way out, its button.
    app.press("f6");
    app.press("tab");
    app.press("tab");
    app.press("enter");
    app.until_gone(button_of("second"));
    app.press("enter");
    app.until_gone(button_of("first"));
    app.settle();
    assert_eq!(app.focused(), in_message);
    assert!(app.sees("see_deals"));
}

/// The card cuts what sticks out of it.
#[gpui::test]
fn the_ring_of_a_button_lies_inside_its_card(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(lasting("first"));
    app.press("f6");
    app.press("tab");
    app.press("tab");
    let button = app.window.debug_bounds(button_of("first")).unwrap();
    let lines = app.window.update(|window, _| {
        let (button, width) = (
            button.scale(window.scale_factor()),
            px(2.).scale(window.scale_factor()),
        );
        let quads = window.painted_quads();
        // A square border is painted as one strip for each side.
        let is_line = |quad: &&gpui::Quad| {
            let strip = quad.content_mask.bounds.size;
            quad.bounds == button && (strip.width == width || strip.height == width)
        };
        quads.iter().filter(is_line).count()
    });
    assert_eq!(lines, 4, "the ring ends at the edge of the button");
}

/// The message took the keyboard from a card that the user closes before it.
#[gpui::test]
fn the_keyboard_finds_the_page_when_its_card_went_before_the_message(cx: &mut TestAppContext) {
    let mut app = world_with_message().launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    app.press("f6");
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.click(DISMISS);
    app.until_gone(CARD);
    app.press("escape");
    app.until_gone("see_deals");
    app.settle();
    assert_eq!(app.focused(), app.own_button());
}

/// On the web a notification belongs to the system, where no page can take the keyboard from it.
#[gpui::test]
fn a_card_keeps_the_keyboard_from_a_story_in_the_page(cx: &mut TestAppContext) {
    let mut scene = scene_on_screen("deals", story());
    scene["message"]["display"]["layout"]["presentation"] = json!({
        "type": "embedded",
        "embedded_id": "home_hero",
        "default_placement": { "size": { "width": "100%", "height": 80 } },
    });
    let world = World::new();
    world.set_messages(json!([scene]));
    let mut app = world.launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    app.press("f6");
    let on_card = app.focused();

    app.open_screen("deals");
    app.until_events("in_app_page_view", 1);
    app.settle();
    assert_eq!(app.focused(), on_card, "the story opened");
    app.until_events("in_app_page_view", 2);
    app.settle();
    assert_eq!(app.focused(), on_card, "its page turned");
    app.press("escape");
    app.settle();
    assert_eq!(app.focused(), app.own_button());
}

#[gpui::test]
fn a_dialog_with_pages_takes_the_keyboard_from_a_card(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", story()).launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    app.press("f6");
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.settle();
    // From the page to its button.
    app.press("tab");
    app.press("enter");
    app.until_gone("see_deals");
    assert!(app.sees(CARD));
}

/// The last thing on the page that takes the keyboard.
struct Field(FocusHandle);

impl Focusable for Field {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.0.clone()
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().track_focus(&self.0).tab_index(0)
    }
}

#[gpui::test]
fn the_keyboard_stays_where_it_is_while_no_cards_are_drawn(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    let field = app.add_view(|_, cx| cx.new(|cx| Field(cx.focus_handle())));
    app.window.focus(&field);
    let in_field = app.focused();
    assert_ne!(in_field, app.own_button());
    app.draw_layer(false);
    app.press("f6");
    app.settle();
    assert_eq!(app.focused(), in_field);
}

#[gpui::test]
fn tab_goes_on_from_the_cards_to_the_page(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    app.press("f6");
    for _ in 0..3 {
        assert_ne!(app.focused(), app.own_button());
        app.press("tab");
    }
    assert_eq!(app.focused(), app.own_button());
}

#[gpui::test]
fn tab_goes_on_from_the_cards_to_an_open_message(cx: &mut TestAppContext) {
    let mut app = world_with_message().launch(cx);
    app.opt_in();
    app.open_screen("deals");
    app.until_seen("see_deals");
    app.show(lasting("boarding"));
    app.press("f6");
    for _ in 0..3 {
        app.press("tab");
    }
    assert!(app.sees(CARD));
    app.press("enter");
    app.until_gone("see_deals");
    assert!(app.sees(CARD));
}

#[gpui::test]
fn the_keyboard_keeps_a_place_when_the_last_card_goes(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(note("boarding"));
    // Back from the first button of the page is the last one of the card.
    app.press("shift-tab");
    assert_ne!(app.focused(), app.own_button());
    app.wait_seconds(9);
    assert!(app.sees(CARD), "somebody is on it");
    app.press("enter");
    app.until_gone(CARD);
    app.settle();
    assert_eq!(app.focused(), app.own_button());
}

#[gpui::test]
fn a_click_on_a_card_leaves_the_keyboard_where_it_was(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    app.click(DISMISS);
    app.until_gone(CARD);
    assert_eq!(app.focused(), app.own_button());
}

#[gpui::test]
fn many_cards_scroll_and_the_oldest_give_way(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    for index in 0..21 {
        app.push(lasting(&format!("n{index}")));
        app.until_seen(button_of(&format!("n{index}")));
    }
    app.settle();
    assert!(!app.sees(button_of("n0")));
    assert!(app.sees(button_of("n1")));
    assert!(app.is_in_view(button_of("n20")));
    assert!(!app.is_in_view(button_of("n1")));

    let position = app.until_seen(button_of("n20")).center();
    app.window.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(5000.))),
        ..Default::default()
    });
    app.settle();
    assert!(app.is_in_view(button_of("n1")));
}

#[gpui::test]
fn only_cards_in_view_run_out_of_time(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.push(note("early"));
    app.until_seen(button_of("early"));
    for index in 0..12 {
        app.push(lasting(&format!("n{index}")));
        app.until_seen(button_of(&format!("n{index}")));
    }
    app.settle();
    assert!(!app.is_in_view(button_of("early")));
    app.wait_seconds(20);
    assert!(app.sees(button_of("early")));
}

#[gpui::test]
fn the_app_chooses_the_corner(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world
        .options()
        .notification_position(ToastEdge::Top, ToastAlign::Start);
    let mut app = world.launch_with(options, cx);
    app.opt_in();
    app.show(lasting("first"));
    app.show(lasting("second"));
    let viewport = app.viewport();
    let newest = app.until_seen(button_of("second"));
    let oldest = app.until_seen(button_of("first"));
    assert!(newest.right() < viewport.center().x);
    assert!(newest.bottom() < viewport.center().y);
    assert!(newest.top() < oldest.top(), "the newest is at the edge");
}

#[gpui::test]
fn cards_go_when_push_is_switched_off(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.opt_in();
    app.show(lasting("boarding"));
    app.airship.privacy().disable([Feature::Push]).unwrap();
    app.until_gone(CARD);
}

#[gpui::test]
fn system_notifications_go_when_push_is_switched_off(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world
        .options()
        .system_notifications("example.tidewater", "Tidewater");
    let mut app = world.launch_with(options, cx);
    app.opt_in();
    app.push(note("boarding"));
    let tag = app.system_notification_after(0);
    app.airship.privacy().disable([Feature::Push]).unwrap();
    app.until("removal", |app| {
        (app.window.dismissed_system_notifications() == [tag.clone()]).then_some(())
    });
}

/// The window that an app opens for a click.
struct Main(Entity<AirshipLayer>);

impl Render for Main {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// An app that has closed its window, and how often it was asked for a new one.
fn windowless(world: World, cx: &mut TestAppContext) -> (App, Rc<Cell<usize>>) {
    let asked = Rc::new(Cell::new(0));
    let options = world
        .options()
        .system_notifications("example.tidewater", "Tidewater")
        .on_open_window({
            let asked = asked.clone();
            move |cx| {
                asked.set(asked.get() + 1);
                cx.open_window(WindowOptions::default(), |window, cx| {
                    window.activate_window();
                    let layer = cx.new(|cx| AirshipLayer::new(window, cx));
                    cx.new(|_| Main(layer))
                })
                .detach();
            }
        });
    let mut app = world.launch_with(options, cx);
    app.opt_in();
    app.close_window();
    (app, asked)
}

fn choose(tag: SharedString, action: Option<&'static str>, cx: &mut TestAppContext) {
    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag,
        action_id: action.map(Into::into),
    });
}

#[gpui::test]
fn a_click_opens_the_window_that_the_app_has_closed(cx: &mut TestAppContext) {
    let (mut app, asked) = windowless(World::new(), cx);
    let clicks = |app: &App| {
        let events = app.server.web_events();
        events
            .iter()
            .filter(|it| it["event_type"] == "click")
            .count()
    };
    app.push(note("boarding"));
    let tag = app.system_notification_after(0);
    choose(tag, None, cx);
    app.until("window", |_| (asked.get() == 1).then_some(()));
    app.until("click", |app| (clicks(app) == 1).then_some(()));
    let active = cx.update(|cx| cx.active_window());
    assert_eq!(active, cx.windows().first().copied());

    // The next one finds a window.
    app.push(note("leaving"));
    let tag = app.system_notification_after(1);
    choose(tag, None, cx);
    app.until("click", |app| (clicks(app) == 2).then_some(()));
    app.settle();
    assert_eq!(asked.get(), 1);
}

#[gpui::test]
fn clicks_in_a_row_open_one_window(cx: &mut TestAppContext) {
    let (mut app, asked) = windowless(World::new(), cx);
    app.push(note("boarding"));
    let first = app.system_notification_after(0);
    app.push(note("leaving"));
    let second = app.system_notification_after(1);
    let click = |tag| SystemNotificationResponse {
        tag,
        action_id: None,
    };
    cx.update(|cx| {
        handle_notification_response(&click(first), cx);
        handle_notification_response(&click(second), cx);
    });
    app.until("clicks", |app| {
        let events = app.server.web_events();
        let clicks = events.iter().filter(|it| it["event_type"] == "click");
        (clicks.count() == 2).then_some(())
    });
    assert_eq!(asked.get(), 1);
}

#[gpui::test]
fn a_click_that_opens_a_url_needs_no_window(cx: &mut TestAppContext) {
    let (mut app, asked) = windowless(World::new(), cx);
    let mut note = note("deal");
    note["action"] = json!({ "^u": "https://tidewater.example/deals" });
    app.push(note);
    let tag = app.system_notification_after(0);
    choose(tag, None, cx);
    app.until("URL", |app| app.window.opened_url());
    assert_eq!(asked.get(), 0);
}

#[gpui::test]
fn a_notification_from_an_earlier_run_opens_the_window(cx: &mut TestAppContext) {
    let (mut app, asked) = windowless(World::new(), cx);
    choose("airship:long-ago".into(), None, cx);
    app.settle();
    assert_eq!(asked.get(), 1);
}
