use airship_gpui::{AirshipExt, FeatureFlag, Result, ui::TextInput};
use gpui::{
    Context, Entity, FontWeight, IntoElement, ParentElement, Render, Styled, Window, div, text,
};

use crate::{
    backend::World,
    journal::{attempt, complain, say},
    kit::{self, Palette},
};

/// The flags on the mock server, and one that is not there.
const NAMES: [&str; 7] = [
    "quick_rebook",
    "fare_calendar",
    "loyalty_offer",
    "live_seat_map",
    "crew_tools",
    "regatta_2025",
    "no_such_flag",
];

pub struct Flags {
    name: Entity<TextInput>,
    flags: Vec<FeatureFlag>,
}

impl Flags {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            name: kit::input("Flag", NAMES[0], window, cx),
            flags: Vec::new(),
        }
    }

    fn look_up(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        let flags = cx.airship().feature_flags().clone();
        cx.spawn(async move |this, cx| {
            let found = names.iter().map(|name| flags.get(name));
            let found: Result<Vec<_>> = futures::future::try_join_all(found).await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(found) => {
                        this.flags = found;
                        say("These are the flags for this user", cx);
                    }
                    Err(error) => complain(error, cx),
                }
                cx.notify();
            })
        })
        .detach();
    }

    fn flag(flag: &FeatureFlag, palette: Palette) -> impl IntoElement {
        let (state, color) = match (flag.exists, flag.eligible) {
            (false, _) => ("Does not exist", palette.muted),
            (true, true) => ("On", palette.good),
            (true, false) => ("Off", palette.bad),
        };
        let interaction = flag.exists.then(|| {
            let flag = flag.clone();
            let label = format!("Report use of {}", flag.name);
            kit::button(label, palette).on_click(move |_, _, cx| {
                let (flags, flag) = (cx.airship().feature_flags().clone(), flag.clone());
                let done = format!("Reported the use of {}", flag.name);
                attempt(
                    done,
                    async move { flags.track_interaction(&flag).await },
                    cx,
                );
            })
        });
        let state = format!("{}: {state}", flag.name);
        let data = flag.data.as_ref();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(palette.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color)
                            .child(text!(id = flag.name.clone(), state)),
                    )
                    .children(interaction),
            )
            .children(data.map(|data| kit::code(format!("{data:#}"), palette)))
    }
}

impl Render for Flags {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let is_mock = cx.global::<World>().server.is_some();
        let all = is_mock.then(|| {
            kit::primary("Look up all", palette).on_click(cx.listener(|page, _, _, cx| {
                page.look_up(NAMES.map(str::to_owned).to_vec(), cx);
            }))
        });
        let hint = "Turn features on for some users. The channel or the contact decides which.";
        kit::section("Feature flags", hint, palette)
            .child(
                kit::row()
                    .child(kit::field("Flag", &self.name, window, cx))
                    .child(
                        kit::button("Look up this one", palette).on_click(cx.listener(
                            |page, _, _, cx| {
                                let name = page.name.read(cx).text().to_owned();
                                page.look_up(vec![name], cx);
                            },
                        )),
                    )
                    .children(all),
            )
            .children(self.flags.iter().map(|flag| Self::flag(flag, palette)))
    }
}
