//! The app around Airship: tabs that come and go, windows, and a look of its own.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use airship_core::seams::AppEvent;
use airship_gpui::{
    AirshipExt, AirshipLayer, EmbeddedView, EmbeddedViewEvent, Error, Feature, Options,
    layout::environment::{Breakpoints, LayoutDirection},
    open_preference_center,
    scene_view::HostStyle,
    ui::Scheme,
};
use futures::{FutureExt, StreamExt};
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription,
    TestAppContext, VisualTestContext, Window, div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::support::{App, Page, World, open_page, resolution_types, scene_on_screen, way_out};

pub const OFFER: &str = "see_deals";
const CLOSE_PREFERENCES: &str = "airship-preferences-close";
const TAB: &str = "deals_tab";

/// A message for the tab, whenever the user opens `screen`.
pub fn for_the_tab(screen: &str, view: Value) -> Value {
    let mut offer = scene_on_screen(screen, view);
    offer["message"]["display"]["layout"]["presentation"] = json!({
        "type": "embedded",
        "embedded_id": TAB,
        "default_placement": { "size": { "width": "100%", "height": 80 } },
    });
    offer
}

pub fn world(messages: impl IntoIterator<Item = Value>) -> World {
    let world = World::new();
    world.set_messages(messages.into_iter().collect());
    world
}

/// Three pages of three seconds. The first two count as seen, and the last closes the message.
pub fn story() -> Value {
    let page = |name: &str, behavior: &str| {
        let next = json!({ "identifier": "next", "delay": 3, "behaviors": [behavior] });
        json!({
            "identifier": name,
            "view": way_out(json!({})),
            "automated_actions": [next],
        })
    };
    let pages = [
        page("one", "pager_next"),
        page("two", "pager_next"),
        page("three", "dismiss"),
    ];
    json!({
        "type": "pager_controller",
        "identifier": "tour",
        "view": { "type": "pager", "items": pages },
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Open,
    /// The app leaves the view out.
    Left,
    /// The app renders the view, but nobody sees it.
    Hidden,
}

/// A part of the app that is not always open.
pub struct Folder<V> {
    pub content: Entity<V>,
    pub tab: Tab,
}

impl<V: Render> Render for Folder<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(90.))
            .when(self.tab == Tab::Hidden, |tab| tab.hidden())
            .children((self.tab != Tab::Left).then(|| self.content.clone()))
    }
}

/// A place for messages, and what the app hears of it.
pub struct Deals {
    messages: Entity<EmbeddedView>,
    heard: Vec<String>,
    _events: Subscription,
}

impl Deals {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let messages = cx.new(|cx| EmbeddedView::new(TAB, window, cx));
        Self {
            _events: cx.subscribe(&messages, |this, _, event, _| {
                this.heard.push(match event {
                    EmbeddedViewEvent::Shown(details) => details.name.clone(),
                    EmbeddedViewEvent::Emptied => "nothing".into(),
                });
            }),
            messages,
            heard: Vec::new(),
        }
    }
}

impl Render for Deals {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.messages.clone()
    }
}

/// An app that does not draw a layer.
struct Bare(Option<Entity<EmbeddedView>>);

impl Render for Bare {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.0.clone())
    }
}

impl App {
    pub fn add_folder<V: Render>(
        &mut self,
        tab: Tab,
        content: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) -> Entity<Folder<V>> {
        self.add_view(|window, cx| {
            let content = cx.new(|cx| content(window, cx));
            cx.new(|_| Folder { content, tab })
        })
    }

    pub fn turn<V: Render>(&mut self, folder: &Entity<Folder<V>>, tab: Tab) {
        folder.update(&mut self.window, |folder, cx| {
            folder.tab = tab;
            cx.notify();
        });
        self.settle();
    }

    fn has_message(&mut self, folder: &Entity<Folder<Deals>>) -> bool {
        self.window.update(|_, cx| {
            let deals = folder.read(cx).content.read(cx);
            deals.messages.read(cx).message().is_some()
        })
    }

    fn heard(&mut self, folder: &Entity<Folder<Deals>>) -> Vec<String> {
        self.window
            .update(|_, cx| folder.read(cx).content.read(cx).heard.clone())
    }

    /// The user looks on, or does something else.
    pub fn wait(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.window.executor().advance_clock(Duration::from_secs(1));
            self.window.run_until_parked();
        }
        self.settle();
    }

    pub fn count(&self, kind: &str) -> usize {
        self.server.events_of_type(kind).len()
    }

    pub fn move_to_a_new_window(&mut self, cx: &mut TestAppContext) {
        self.window.update(|window, _| window.remove_window());
        self.window.run_until_parked();
        (self.page, self.window) = open_page(cx);
        self.settle();
    }

    /// The server has a new definition, and the app comes back to the foreground.
    fn change_preferences(&mut self, name: &str, day: u8) {
        let date = format!("2026-01-{day:02}T09:00:00");
        let switch = json!({
            "id": name,
            "type": "channel_subscription",
            "subscription_id": name,
            "display": { "name": name },
        });
        let section = json!({ "id": "news", "type": "section", "items": [switch] });
        let form = json!({ "id": "changing", "display": { "name": name }, "sections": [section] });
        let entry = json!({
            "created": date, "last_updated": date, "form_id": "changing-form", "form": form,
        });
        self.server
            .set_remote_data_payload("preference_forms", json!({ "preference_forms": [entry] }));
        self.airship.background();
        self.clock.advance(Duration::from_secs(3600));
        self.airship.foreground();
    }
}

fn story_stands_still_in(closed: Tab, cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", story())]).launch(cx);
    let deals = app.add_folder(Tab::Open, Deals::new);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.until_events("in_app_page_view", 1);

    app.turn(&deals, closed);
    app.wait(20);
    assert_eq!(app.count("in_app_page_view"), 1);
    assert_eq!(app.count("in_app_resolution"), 0);

    app.turn(&deals, Tab::Open);
    assert!(app.sees(OFFER));
    app.wait(12);
    app.until_events("in_app_page_view", 3);
    app.until_events("in_app_resolution", 1);
    assert_eq!(app.count("in_app_display"), 1);
    app.assert_no_violations();
}

#[gpui::test]
fn a_story_stands_still_while_its_tab_is_away(cx: &mut TestAppContext) {
    story_stands_still_in(Tab::Left, cx);
}

#[gpui::test]
fn a_story_stands_still_while_its_tab_is_hidden(cx: &mut TestAppContext) {
    story_stands_still_in(Tab::Hidden, cx);
}

#[gpui::test]
fn a_message_counts_as_displayed_when_its_tab_opens(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", way_out(json!({})))]).launch(cx);
    let deals = app.add_folder(Tab::Hidden, Deals::new);
    app.open_screen("deals");
    app.until("message", |app| app.has_message(&deals).then_some(()));
    app.settle();
    assert_eq!(app.count("in_app_display"), 0);
    assert!(app.heard(&deals).is_empty());

    app.turn(&deals, Tab::Open);
    app.until_events("in_app_display", 1);
    assert_eq!(app.heard(&deals), ["deals"]);
}

#[gpui::test]
fn two_places_with_one_id_show_the_message(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", way_out(json!({})))]).launch(cx);
    let first = app.add_folder(Tab::Open, Deals::new);
    let second = app.add_folder(Tab::Open, Deals::new);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.until_events("in_app_display", 2);
    assert!(app.has_message(&first) && app.has_message(&second));

    app.turn(&first, Tab::Left);
    assert!(app.has_message(&first) && app.has_message(&second));
    app.click(OFFER);
    app.settle();
    let resolutions = app.until_events("in_app_resolution", 1);
    assert_eq!(resolution_types(&resolutions), ["user_dismissed"]);
    assert_eq!(app.count("in_app_display"), 2);
    for folder in [first, second] {
        assert_eq!(app.heard(&folder), ["deals", "nothing"]);
    }
}

#[gpui::test]
fn a_view_that_is_drawn_twice_goes_on_while_one_place_is_left(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", story())]).launch(cx);
    let first = app.add_folder(Tab::Open, Deals::new);
    let deals = first.read_with(&app.window, |folder, _| folder.content.clone());
    let second = app.add_view(|_, cx| {
        cx.new(|_| Folder {
            content: deals,
            tab: Tab::Open,
        })
    });
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.turn(&second, Tab::Left);
    app.until_events("in_app_page_view", 1);
    app.wait(4);
    app.until_events("in_app_page_view", 2);

    app.turn(&first, Tab::Left);
    app.wait(20);
    assert_eq!(app.count("in_app_page_view"), 2);
    assert_eq!(app.count("in_app_resolution"), 0);
}

#[gpui::test]
fn the_next_message_follows_without_a_gap(cx: &mut TestAppContext) {
    let messages = ["deals", "news"].map(|screen| for_the_tab(screen, way_out(json!({}))));
    let mut app = world(messages).launch(cx);
    let deals = app.add_folder(Tab::Open, Deals::new);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.open_screen("news");
    app.settle();
    app.click(OFFER);
    app.settle();
    assert_eq!(app.heard(&deals), ["deals", "news"]);

    app.click(OFFER);
    app.settle();
    assert_eq!(app.heard(&deals), ["deals", "news", "nothing"]);
}

#[gpui::test]
fn switching_messages_off_is_no_decision_of_the_user(cx: &mut TestAppContext) {
    let mut app = world([for_the_tab("deals", way_out(json!({})))]).launch(cx);
    app.add_folder(Tab::Open, Deals::new);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.until_events("in_app_display", 1);
    let privacy = app.airship.privacy();
    privacy.disable([Feature::InAppAutomation]).unwrap();
    app.until_gone(OFFER);
    app.settle();
    assert_eq!(app.count("in_app_resolution"), 0);
}

#[gpui::test]
fn a_layer_that_is_not_drawn_does_not_hold_messages_back(cx: &mut TestAppContext) {
    let mut app = World::with_scene("deals", way_out(json!({}))).launch(cx);
    let _kept = app
        .window
        .update(|window, cx| cx.new(|cx| AirshipLayer::new(window, cx)));
    app.open_screen("deals");
    app.until_seen(OFFER);
}

#[gpui::test]
fn a_message_waits_for_the_app_to_draw_its_layer_again(cx: &mut TestAppContext) {
    let messages = [
        scene_on_screen("deals", story()),
        scene_on_screen("news", way_out(json!({}))),
    ];
    let mut app = world(messages).launch(cx);
    let folder = app.add_folder(Tab::Open, AirshipLayer::new);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.until_events("in_app_page_view", 1);

    app.turn(&folder, Tab::Left);
    assert!(!app.sees(OFFER));
    app.wait(20);
    assert_eq!(app.count("in_app_page_view"), 1);

    app.turn(&folder, Tab::Open);
    app.wait(12);
    app.until_events("in_app_resolution", 1);
    assert_eq!(app.count("in_app_page_view"), 3);
}

#[gpui::test]
fn a_preference_center_covers_the_message_that_opened_it(cx: &mut TestAppContext) {
    let mut button = way_out(json!({ "open_preference_center_action": "tidewater_preferences" }));
    button["button_click"] = json!([]);
    let mut app = World::with_scene("deals", button).launch(cx);
    app.open_screen("deals");
    app.click(OFFER);
    app.click(CLOSE_PREFERENCES);
    app.until_gone(CLOSE_PREFERENCES);
    assert!(app.sees(OFFER));

    app.click(OFFER);
    app.until_seen(CLOSE_PREFERENCES);
    app.settle();
    app.press("escape");
    app.until_gone(CLOSE_PREFERENCES);
    assert!(app.sees(OFFER), "escape is for what is on top");
}

#[gpui::test]
fn a_preference_center_needs_a_layer_that_the_app_draws(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.draw_layer(false);
    assert!(cx.update(|cx| open_preference_center("news", cx)).is_err());
    app.draw_layer(true);
    assert!(!app.sees(CLOSE_PREFERENCES));
    cx.update(|cx| open_preference_center("news", cx)).unwrap();
    app.until_seen(CLOSE_PREFERENCES);
}

#[gpui::test]
fn a_preference_center_opens_with_its_window(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.window.update(|window, _| window.remove_window());
    let (page, window) = cx.add_window_view(|window, cx| {
        let page = Page::new(window, cx);
        open_preference_center("news", cx).unwrap();
        page
    });
    (app.page, app.window) = (page, window.clone());
    app.until_seen(CLOSE_PREFERENCES);
}

#[gpui::test]
fn a_new_definition_reaches_an_open_preference_center(cx: &mut TestAppContext) {
    let mut app = World::new().launch(cx);
    app.change_preferences("old", 5);
    cx.update(|cx| open_preference_center("changing", cx))
        .unwrap();
    app.until_seen("news/old");
    app.change_preferences("new", 6);
    app.until_seen("news/new");
    assert!(!app.sees("news/old"));
}

#[gpui::test]
fn a_cancelled_message_stays_away_when_its_window_closes(cx: &mut TestAppContext) {
    let mut button = way_out(json!({}));
    button["button_click"] = json!(["cancel"]);
    let mut banner = scene_on_screen("deals", button);
    banner["message"]["display"]["layout"]["presentation"] = json!({
        "type": "banner",
        "default_placement": {
            "size": { "width": 400, "height": 100 },
            "position": { "horizontal": "center", "vertical": "top" },
        },
    });
    let mut app = world([banner]).launch(cx);
    app.open_screen("deals");
    app.click(OFFER);
    assert!(app.sees(OFFER), "it is still on its way out");
    app.move_to_a_new_window(cx);
    app.open_screen("home");
    app.open_screen("deals");
    app.settle();
    assert!(!app.sees(OFFER));
    assert_eq!(app.count("in_app_display"), 1);
}

/// The user comes, leaves, and comes back.
fn visits_are_noticed(hero: Option<&'static str>, cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let world = World::new();
    let options = world.options();
    let airship = cx.update(|cx| airship_gpui::init(options, cx)).unwrap();
    let mut events = airship.core().app_events.subscribe();
    let (_, window) = cx.add_window_view(|window, cx| {
        Bare(hero.map(|id| cx.new(|cx| EmbeddedView::new(id, window, cx))))
    });
    let mut until = |expected: AppEvent, window: &mut VisualTestContext| {
        let start = Instant::now();
        while events.next().now_or_never().flatten().as_ref() != Some(&expected) {
            assert!(start.elapsed() < Duration::from_secs(20), "no {expected:?}");
            std::thread::sleep(Duration::from_millis(1));
            window.executor().advance_clock(Duration::from_millis(100));
        }
    };
    window.update(|window, _| window.activate_window());
    until(AppEvent::Foreground, window);
    window.deactivate_window();
    until(AppEvent::Background, window);
    window.update(|window, _| window.activate_window());
    until(AppEvent::Foreground, window);
}

#[gpui::test]
fn an_app_with_only_an_embedded_view_comes_to_the_foreground(cx: &mut TestAppContext) {
    visits_are_noticed(Some("home_hero"), cx);
}

#[gpui::test]
fn an_app_without_any_view_comes_to_the_foreground(cx: &mut TestAppContext) {
    visits_are_noticed(None, cx);
}

/// 300 wide in a dark app, 400 in a light one, and 500 if the window is large.
fn fitted() -> World {
    let placement = |width: u32| json!({ "size": { "width": width, "height": 100 } });
    let mut scene = scene_on_screen("deals", way_out(json!({})));
    scene["message"]["display"]["layout"]["presentation"] = json!({
        "type": "modal",
        "default_placement": placement(400),
        "placement_selectors": [
            { "dark_mode": true, "placement": placement(300) },
            { "window_size": "large", "placement": placement(500) },
        ],
    });
    world([scene])
}

#[gpui::test]
fn the_app_decides_between_light_and_dark(cx: &mut TestAppContext) {
    let world = fitted();
    let options = world.options().scheme(Scheme::Dark);
    let mut app = world.launch_with(options, cx);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    assert_eq!(app.until_seen(OFFER).size.width, px(300.));
}

/// Whether the first of two boxes in a row is on the left, in an app with the language `ar`.
fn arabic_starts_on_the_left(
    cx: &mut TestAppContext,
    adjust: impl FnOnce(Options) -> Options,
) -> bool {
    let size = json!({ "width": 100, "height": 50 });
    let row = json!({ "type": "linear_layout", "direction": "horizontal", "items": [
        { "size": size, "view": way_out(json!({})) },
        { "size": size, "view": { "type": "empty_view" } },
    ] });
    let world = world([scene_on_screen("deals", row)]);
    let options = adjust(world.options());
    let mut app = world.launch_with(options, cx);
    app.airship.locale().set("ar-EG".parse().unwrap()).unwrap();
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    let middle = app
        .window
        .update(|window, _| window.viewport_size().width / 2.);
    app.until_seen(OFFER).center().x < middle
}

#[gpui::test]
fn the_language_decides_where_a_message_starts(cx: &mut TestAppContext) {
    assert!(!arabic_starts_on_the_left(cx, |options| options));
}

#[gpui::test]
fn the_app_can_decide_where_a_message_starts(cx: &mut TestAppContext) {
    let left_to_right = LayoutDirection::LeftToRight;
    assert!(arabic_starts_on_the_left(cx, |options| {
        options.layout_direction(left_to_right)
    }));
}

#[gpui::test]
fn a_message_keeps_the_colours_it_opened_with(cx: &mut TestAppContext) {
    let world = fitted();
    let is_dark = Rc::new(Cell::new(false));
    let theme = is_dark.clone();
    let options = world.options().host_style(move |_, _| HostStyle {
        scheme: Some(if theme.get() {
            Scheme::Dark
        } else {
            Scheme::Light
        }),
        ..HostStyle::default()
    });
    let mut app = world.launch_with(options, cx);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    is_dark.set(true);
    app.window.update(|_, cx| cx.refresh_windows());
    app.settle();
    assert_eq!(app.until_seen(OFFER).size.width, px(500.));

    app.click(OFFER);
    app.until_gone(OFFER);
    app.until_it_can_show_again();
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    assert_eq!(app.until_seen(OFFER).size.width, px(300.));
}

#[gpui::test]
fn the_app_is_asked_how_its_messages_look(cx: &mut TestAppContext) {
    let world = fitted();
    let questions = Rc::new(Cell::new(0));
    let count = questions.clone();
    let options = world.options().host_style(move |_, _| {
        count.set(count.get() + 1);
        HostStyle::default()
    });
    let mut app = world.launch_with(options, cx);
    app.open_screen("deals");
    app.until_seen(OFFER);
    assert!(questions.get() > 0);
}

#[gpui::test]
fn the_app_decides_what_a_large_window_is(cx: &mut TestAppContext) {
    let world = fitted();
    // The window of the test is 1920 wide, which is large in the web SDK.
    let breakpoints = Breakpoints {
        medium: 1024.,
        large: 1921.,
    };
    let options = world.options().display_breakpoints(breakpoints);
    let mut app = world.launch_with(options, cx);
    app.open_screen("deals");
    app.until_seen(OFFER);
    app.settle();
    assert_eq!(app.until_seen(OFFER).size.width, px(400.));
}

#[gpui::test]
fn airship_does_not_start_if_the_app_could_not_prepare(cx: &mut TestAppContext) {
    let world = World::new();
    let options = world.options().before_start(|airship, _| {
        airship.privacy().disable([Feature::Analytics])?;
        Err(Error::InvalidConfiguration("no consent yet".into()))
    });
    assert!(cx.update(|cx| airship_gpui::init(options, cx)).is_err());
    assert!(cx.update(|cx| cx.try_airship().is_none()));
    let (_, mut window) = open_page(cx);
    window.simulate_keystrokes("f6");
    assert!(cx.update(|cx| open_preference_center("news", cx)).is_err());
    window.update(|window, _| window.remove_window());
    world.launch(cx);
}

/// Whether a dialog with only a text has the focus ring around it when it opens.
fn opens_with_ring(before: fn(&mut App), cx: &mut TestAppContext) -> bool {
    let text = json!({ "type": "label", "text": "Hello", "text_appearance": { "font_size": 16 } });
    let mut app = World::with_scene("deals", text).launch(cx);
    before(&mut app);
    app.open_screen("deals");
    let panel = app.until_seen("panel");
    app.settle();
    app.window.update(|window, _| {
        let panel = panel.scale(window.scale_factor());
        let quads = window.painted_quads();
        let is_line = |it: &gpui::Quad| {
            it.border_widths.top.as_f32() > 0. && it.bounds.origin.x < panel.origin.x
        };
        quads.iter().any(is_line)
    })
}

#[gpui::test]
fn a_message_opens_with_a_ring_before_anybody_has_used_the_window(cx: &mut TestAppContext) {
    assert!(opens_with_ring(|_| (), cx));
}

#[gpui::test]
fn a_message_opens_without_a_ring_after_a_click(cx: &mut TestAppContext) {
    assert!(!opens_with_ring(|app| app.click("own-button"), cx));
}
