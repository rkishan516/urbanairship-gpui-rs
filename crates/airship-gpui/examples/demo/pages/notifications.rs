use std::time::Duration;

use airship_gpui::{
    AirshipExt,
    forms::{OptInPrompt, PromptOptions},
    opt_in_prompt,
    ui::TextInput,
};
use gpui::{AnyView, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px};
use serde_json::{Value, json};

use crate::{
    backend::World,
    journal::{attempt, complain, say},
    kit::{self, Palette},
    themes,
};

pub struct Notifications {
    alert: Entity<OptInPrompt>,
    bell: Entity<OptInPrompt>,
    title: Entity<TextInput>,
    body: Entity<TextInput>,
}

type Sample = (&'static str, fn() -> Value);

/// The pushes to try besides the one the user writes.
const SAMPLES: [Sample; 4] = [
    ("With buttons", || {
        json!({
            "title": "The 9:40 is late",
            "body": "It leaves at 10:25 instead.",
            "buttons": [
                { "id": "seat", "label": "Change my trip", "actions": { "open": {
                    "type": "url", "content": "https://example.com/trips",
                } } },
                { "id": "fine", "label": "I will wait" },
            ],
        })
    }),
    (
        "Boarding, replaced by the next",
        || json!({ "title": "Boarding soon", "body": "The 9:40, gate 2", "tag": "boarding" }),
    ),
    (
        "Boarding now",
        || json!({ "title": "Boarding now", "body": "The 9:40, gate 3", "tag": "boarding" }),
    ),
    ("Waits for an answer", || {
        json!({
            "title": "Your seat is free for two minutes",
            "body": "This card stays until you close it.",
            "require_interaction": true,
        })
    }),
];

impl Notifications {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        kit::follow(cx.airship().push().opt_in_changes(), cx);
        kit::follow(cx.airship().privacy().changes(), cx);
        let mut prompt = |mut options: PromptOptions| {
            options.theme = themes::forms();
            options.timing.appear_after = Duration::ZERO;
            options.timing.ask_again_after = Duration::ZERO;
            opt_in_prompt(options, cx)
        };
        Self {
            alert: prompt(PromptOptions::alert()),
            bell: prompt(PromptOptions::bell()),
            title: kit::input("Title", "Half price on Tuesdays", window, cx),
            body: kit::input("Text", "On all routes, until May", window, cx),
        }
    }

    pub fn prompts(&self) -> Vec<AnyView> {
        vec![self.alert.clone().into(), self.bell.clone().into()]
    }

    fn send(payload: Value, cx: &mut Context<Self>) {
        let Some(server) = cx.global::<World>().server.clone() else {
            return say("Send the push from the Airship dashboard", cx);
        };
        let Some(channel) = cx.airship().channel().id() else {
            return complain("There is no channel yet", cx);
        };
        cx.spawn(async move |_, cx| {
            let sent = server.send_push(channel.as_str(), payload).await;
            cx.update(|cx| match sent {
                Ok(()) => say("The push is on its way", cx),
                Err(error) => complain(error, cx),
            });
        })
        .detach();
    }

    fn ask(prompt: &Entity<OptInPrompt>, cx: &mut Context<Self>) {
        if cx.airship().push().is_opted_in() {
            return say(
                "Notifications are on already, so there is nothing to ask",
                cx,
            );
        }
        prompt.update(cx, |prompt, cx| prompt.prompt(cx));
    }

    fn turn(is_wanted: bool, cx: &mut Context<Self>) {
        let push = cx.airship().push().clone();
        if is_wanted {
            let register = async move { push.register().await };
            attempt("Notifications are on", register, cx);
        } else {
            let opt_out = async move { push.opt_out().await };
            attempt("Notifications are off", opt_out, cx);
        }
    }
}

impl Render for Notifications {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let push = cx.airship().push();
        let (is_supported, is_on) = (push.is_supported(), push.is_opted_in());
        let is_mock = cx.global::<World>().server.is_some();

        let hint = "The prompts only show while notifications are off.";
        let permission = kit::section("Permission", hint, palette)
            .child(
                kit::switch("Notifications", is_on, palette)
                    .disabled(!is_supported)
                    .on_change(cx.listener(|_, wanted: &bool, _, cx| Self::turn(*wanted, cx))),
            )
            .child(
                kit::row()
                    .child(
                        kit::button("Ask with an alert", palette)
                            .on_click(cx.listener(|page, _, _, cx| Self::ask(&page.alert, cx))),
                    )
                    .child(
                        kit::button("Ask with a bell", palette)
                            .on_click(cx.listener(|page, _, _, cx| Self::ask(&page.bell, cx))),
                    ),
            );

        let samples = SAMPLES.map(|(name, payload)| {
            kit::button(name, palette)
                .disabled(!is_on)
                .on_click(cx.listener(move |_, _, _, cx| Self::send(payload(), cx)))
        });
        let hint = "Sent by the mock server, encrypted as Web Push. Needs notifications to be on.";
        let send = is_mock.then(|| {
            kit::section("Send a push", hint, palette)
                .child(
                    kit::row()
                        .child(kit::field("Title", &self.title, window, cx).w(px(200.)))
                        .child(kit::field("Text", &self.body, window, cx).w(px(280.)))
                        .child(kit::primary("Send", palette).disabled(!is_on).on_click(
                            cx.listener(|page, _, _, cx| {
                                let payload = json!({
                                    "title": page.title.read(cx).text(),
                                    "body": page.body.read(cx).text(),
                                    "action": { "^u": "https://example.com/deals" },
                                });
                                Self::send(payload, cx);
                            }),
                        )),
                )
                .child(kit::row().children(samples))
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(permission)
            .children(send)
    }
}
