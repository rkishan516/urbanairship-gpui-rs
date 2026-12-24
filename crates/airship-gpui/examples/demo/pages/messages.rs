use airship_gpui::{Airship, AirshipExt, CustomEvent, EmbeddedView, Result};
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div, px, text,
};

use crate::{
    backend::World,
    journal::{attempt, say},
    kit::{self, Palette},
};

struct Sample {
    name: &'static str,
    hint: &'static str,
    steps: &'static [Step],
}

#[derive(Clone, Copy)]
enum Step {
    Screen(&'static str),
    Event(&'static str),
}

/// What makes the messages on the mock server appear.
const SAMPLES: [Sample; 8] = [
    Sample {
        name: "Survey scene",
        hint: "Pages, a rating, inputs and validation. After the event trip_completed.",
        steps: &[Step::Event("trip_completed")],
    },
    Sample {
        name: "Banner scene",
        hint: "Slides in at an edge, at most twice a minute. On the screen deals.",
        steps: &[Step::Screen("deals")],
    },
    Sample {
        name: "Modal scene",
        hint: "Waits a second. On the screen checkout and then home.",
        steps: &[Step::Screen("checkout"), Step::Screen("home")],
    },
    Sample {
        name: "Older modal",
        hint: "The format from before scenes. After the event booking_confirmed.",
        steps: &[Step::Event("booking_confirmed")],
    },
    Sample {
        name: "Older banner",
        hint: "Leaves by itself. On the screen timetable.",
        steps: &[Step::Screen("timetable")],
    },
    Sample {
        name: "Deferred message",
        hint: "The server decides what to show. After the event points_redeemed.",
        steps: &[Step::Event("points_redeemed")],
    },
    Sample {
        name: "Actions without a message",
        hint: "Tags the channel, once. After three route_viewed events.",
        steps: &[
            Step::Event("route_viewed"),
            Step::Event("route_viewed"),
            Step::Event("route_viewed"),
        ],
    },
    Sample {
        name: "Two messages at once",
        hint: "The second waits until the first is closed.",
        steps: &[
            Step::Event("trip_completed"),
            Step::Event("booking_confirmed"),
        ],
    },
];

async fn walk(airship: Airship, steps: &'static [Step]) -> Result<()> {
    for step in steps {
        match step {
            Step::Screen(name) => airship.track_screen(name).await?,
            Step::Event(name) => {
                airship.analytics().track(CustomEvent::new(*name)).await?;
            }
        }
    }
    Ok(())
}

pub struct Messages {
    embedded: Entity<EmbeddedView>,
    is_mock: bool,
}

impl Messages {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let world = cx.global::<World>();
        let (id, is_mock) = (world.embedded_id.clone(), world.server.is_some());
        let embedded = cx.new(|cx| {
            EmbeddedView::new(id, window, cx).placeholder(|window, _| {
                let palette = Palette::of(window);
                div()
                    .p_6()
                    .rounded_md()
                    .border_1()
                    .border_dashed()
                    .border_color(palette.line)
                    .text_color(palette.muted)
                    .child(text!(
                        "No message here now. This is the app's own placeholder."
                    ))
            })
        });
        Self { embedded, is_mock }
    }

    fn sample(sample: &'static Sample, palette: Palette) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .w(px(210.))
                    .child(kit::button(sample.name, palette).on_click(move |_, _, cx| {
                        let airship = cx.airship().clone();
                        let outlook = if airship.in_app().is_paused() {
                            "waits until you stop holding messages back"
                        } else {
                            "on its way"
                        };
                        let done = format!("{}: {outlook}", sample.name);
                        attempt(done, walk(airship, sample.steps), cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(palette.muted)
                    .child(sample.hint),
            )
    }
}

impl Render for Messages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let is_paused = cx.airship().in_app().is_paused();
        let messages = if self.is_mock {
            let hint = "Each button does what a user would do to see the message.";
            kit::section("In-app messages", hint, palette)
                .children(SAMPLES.iter().map(|sample| Self::sample(sample, palette)))
        } else {
            let hint = "Trigger the messages of your project on the page Events and screens.";
            kit::section("In-app messages", hint, palette)
        };
        let hold = kit::switch("Hold messages back", is_paused, palette).on_change(cx.listener(
            |_, hold: &bool, _, cx| {
                let in_app = cx.airship().in_app().clone();
                if *hold {
                    in_app.pause();
                    say("Messages wait until you switch this off", cx);
                } else {
                    in_app.resume();
                    say("Messages show again", cx);
                }
                cx.notify();
            },
        ));
        let hint = "A place in the page that belongs to a message.";
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(kit::section("Embedded view", hint, palette).child(self.embedded.clone()))
            .child(messages.child(hold))
    }
}
