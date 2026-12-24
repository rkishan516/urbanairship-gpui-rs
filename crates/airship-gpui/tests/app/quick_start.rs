//! The window of the quick start in the README, in which nothing has the keyboard at first.

use airship_gpui::{AirshipLayer, ui::FocusScope};
use gpui::{AppContext, Entity, IntoElement, Render, TestAppContext, div, prelude::*};

use crate::{
    notifications::{CARD, lasting},
    support::{App, World},
};

struct Shop {
    airship: Entity<AirshipLayer>,
}

impl Render for Shop {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .focus_scope()
            .size_full()
            .child("Your app")
            .child(self.airship.clone())
    }
}

fn shop_with_card(cx: &mut TestAppContext) -> App {
    let mut app = World::new().launch(cx);
    app.window.update(|window, _| window.remove_window());
    let (_, window) = cx.add_window_view(|window, cx| Shop {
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
    let mut app = shop_with_card(cx);
    for key in ["tab", "tab", "enter"] {
        app.press(key);
    }
    app.until_gone(CARD);
}

#[gpui::test]
fn f6_reaches_a_card_and_leaves_it(cx: &mut TestAppContext) {
    let mut app = shop_with_card(cx);
    app.press("f6");
    assert!(app.focused().is_some());
    app.press("f6");
    assert_eq!(app.focused(), None);
    for key in ["f6", "tab", "enter"] {
        app.press(key);
    }
    app.until_gone(CARD);
}
