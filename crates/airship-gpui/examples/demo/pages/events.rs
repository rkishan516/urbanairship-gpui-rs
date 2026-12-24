use airship_gpui::{AirshipExt, CustomEvent, ui::TextInput};
use gpui::{Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::{
    journal::{attempt, complain},
    kit::{self, Palette},
};

pub struct Events {
    name: Entity<TextInput>,
    value: Entity<TextInput>,
    property: Entity<TextInput>,
    screen: Entity<TextInput>,
}

impl Events {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            name: kit::input("Event name", "ticket_bought", window, cx),
            value: kit::input("Value of the event", "42.50", window, cx),
            property: kit::input("Property route", "Skagen to Vlieland", window, cx),
            screen: kit::input("Screen", "timetable", window, cx),
        }
    }

    fn track(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().to_owned();
        let mut event = CustomEvent::new(name.clone())
            .property("route", self.property.read(cx).text().to_owned());
        let value = self.value.read(cx).text().trim();
        if !value.is_empty() {
            match value.parse() {
                Ok(value) => event = event.value(value),
                Err(_) => return complain("The value has to be a number, or empty", cx),
            }
        }
        let analytics = cx.airship().analytics().clone();
        let track = async move { analytics.track(event).await };
        attempt(format!("Tracked {name}"), track, cx);
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        let screen = self.screen.read(cx).text().to_owned();
        let airship = cx.airship().clone();
        let done = format!("The user is on the screen {screen}");
        self.change_screen(done, async move { airship.track_screen(&screen).await }, cx);
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        let airship = cx.airship().clone();
        let done = "The user left the screen".into();
        self.change_screen(done, async move { airship.clear_screen().await }, cx);
    }

    fn change_screen(
        &mut self,
        done: String,
        change: impl Future<Output = airship_gpui::Result<()>> + 'static,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity();
        let change = cx.spawn(async move |_, cx| {
            let result = change.await;
            page.update(cx, |_, cx| cx.notify());
            result
        });
        attempt(done, change, cx);
    }
}

impl Render for Events {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let hint = "What the user did. Reports go out in batches, a few seconds later.";
        let events = kit::section("Custom events", hint, palette)
            .child(
                kit::row()
                    .child(kit::field("Event name", &self.name, window, cx))
                    .child(kit::field("Value of the event", &self.value, window, cx))
                    .child(kit::field("Property route", &self.property, window, cx).w(px(200.))),
            )
            .child(
                kit::row().child(
                    kit::primary("Track the event", palette)
                        .on_click(cx.listener(|page, _, _, cx| page.track(cx))),
                ),
            );
        let current = cx.airship().analytics().current_screen();
        let current = current.unwrap_or_else(|| "No screen".into());
        let hint = "Where the user is. The time on it is reported when they leave.";
        let screens = kit::section("Screens", hint, palette)
            .child(kit::fact("Now on", current, palette))
            .child(
                kit::row()
                    .child(kit::field("Screen", &self.screen, window, cx))
                    .child(
                        kit::button("Open the screen", palette)
                            .on_click(cx.listener(|page, _, _, cx| page.open(cx))),
                    )
                    .child(
                        kit::button("Leave it", palette)
                            .on_click(cx.listener(|page, _, _, cx| page.leave(cx))),
                    ),
            );
        div().flex().flex_col().gap_4().child(events).child(screens)
    }
}
