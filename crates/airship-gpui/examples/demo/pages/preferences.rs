use airship_gpui::{
    AirshipExt, open_preference_center, preference_center, preference_view::PreferenceCenterView,
};
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::{
    backend::World,
    journal::tell,
    kit::{self, Palette},
};

pub struct Preferences {
    id: String,
    center: Entity<PreferenceCenterView>,
}

impl Preferences {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let id = cx.global::<World>().preference_center.clone();
        let center = preference_center(&id, window, cx);
        kit::follow(cx.airship().channel().opt_in_changes(), cx);
        Self { id, center }
    }
}

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let hint = "It can be a page of the app, as below, or open over the window as it does \
                    when a message or a push asks for it.";
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                kit::section("Preference center", hint, palette).child(kit::row().child(
                    kit::button("Open over the window", palette).on_click(cx.listener(
                        |page, _, _, cx| {
                            let opened = open_preference_center(&page.id, cx);
                            tell("The preference center is open", opened, cx);
                        },
                    )),
                )),
            )
            .child(self.center.clone())
    }
}
