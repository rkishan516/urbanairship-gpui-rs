//! The window of the quick start in the README, in which nothing has the keyboard at first.

use airship_gpui::{AirshipLayer, ui::FocusScope};
use gpui::{
    AppContext, Entity, Global, IntoElement, KeyBinding, Render, TestAppContext, actions, div,
    prelude::*,
};

use crate::{
    notifications::{CARD, lasting},
    support::{App, World},
};

actions!(shop, [OwnTab]);

/// How often the app got its own key.
#[derive(Default)]
struct OwnTabs(usize);

impl Global for OwnTabs {}

struct Shop {
    is_scope: bool,
    airship: Entity<AirshipLayer>,
}

impl Render for Shop {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .when(self.is_scope, FocusScope::focus_scope)
            .size_full()
            .child("Your app")
            .child(self.airship.clone())
    }
}

fn shop_with_card(is_scope: bool, cx: &mut TestAppContext) -> App {
    let mut app = World::new().launch(cx);
    app.window.update(|window, _| window.remove_window());
    let (_, window) = cx.add_window_view(|window, cx| Shop {
        is_scope,
        airship: cx.new(|cx| AirshipLayer::new(window, cx)),
    });
    window.update(|window, _| window.activate_window());
    app.window = window.clone();
    app.opt_in();
    app.show(lasting("boarding"));
    assert_eq!(app.focused(), None);
    app
}

/// The first stop is the text of the card, and the second closes it.
#[gpui::test]
fn tab_reaches_a_card(cx: &mut TestAppContext) {
    let mut app = shop_with_card(true, cx);
    for key in ["tab", "tab", "enter"] {
        app.press(key);
    }
    app.until_gone(CARD);
}

#[gpui::test]
fn f6_reaches_a_card_and_leaves_it(cx: &mut TestAppContext) {
    let mut app = shop_with_card(true, cx);
    app.press("f6");
    assert!(app.focused().is_some());
    app.press("f6");
    assert_eq!(app.focused(), None);
    for key in ["f6", "tab", "enter"] {
        app.press(key);
    }
    app.until_gone(CARD);
}

#[gpui::test]
fn a_card_leaves_tab_to_an_app_that_handles_it(cx: &mut TestAppContext) {
    let mut app = shop_with_card(false, cx);
    app.window.update(|_, cx| {
        cx.bind_keys(["tab", "shift-tab"].map(|key| KeyBinding::new(key, OwnTab, None)));
        cx.on_action(|_: &OwnTab, cx| cx.default_global::<OwnTabs>().0 += 1);
    });
    app.press("tab");
    app.press("shift-tab");
    assert_eq!(app.focused(), None);
    assert_eq!(app.window.read_global(|tabs: &OwnTabs, _| tabs.0), 2);
    for key in ["f6", "tab", "enter"] {
        app.press(key);
    }
    app.until_gone(CARD);
}
