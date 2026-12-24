use airship_gpui::{AirshipExt, Feature, Locale, Result};
use gpui::{Context, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::{
    journal::tell,
    kit::{self, Palette},
};

const LOCALES: [(&str, &str); 4] = [
    ("English (US)", "en-US"),
    ("French (France)", "fr-FR"),
    ("Danish (Denmark)", "da-DK"),
    ("Hindi (India)", "hi-IN"),
];

fn name(feature: Feature) -> &'static str {
    match feature {
        Feature::Push => "Push",
        Feature::InAppAutomation => "In-app messages",
        Feature::TagsAndAttributes => "Tags and attributes",
        Feature::Contacts => "Contacts",
        Feature::FeatureFlags => "Feature flags",
        Feature::Analytics => "Analytics",
    }
}

pub struct Settings;

impl Settings {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        kit::follow(cx.airship().privacy().changes(), cx);
        kit::follow(cx.airship().locale().changes(), cx);
        Self
    }

    fn change_locale(locale: Option<&str>, cx: &mut Context<Self>) {
        let manager = cx.airship().locale();
        let change = || -> Result<()> {
            match locale {
                Some(locale) => manager.set(locale.parse::<Locale>()?),
                None => manager.clear(),
            }
        };
        let changed = change();
        tell("The locale is part of the next requests", changed, cx);
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let airship = cx.airship();
        let collects = airship.is_data_collection_enabled();
        let enabled = airship.privacy().enabled();
        let locale = airship.locale().get().to_string();

        let features = Feature::ALL.map(|feature| {
            kit::switch(name(feature), enabled.contains(&feature), palette)
                .disabled(!collects)
                .on_change(cx.listener(move |_, wanted: &bool, _, cx| {
                    let privacy = cx.airship().privacy();
                    let (changed, state) = if *wanted {
                        (privacy.enable([feature]), "on")
                    } else {
                        (privacy.disable([feature]), "off")
                    };
                    tell(&format!("{} is {state}", name(feature)), changed, cx);
                    cx.notify();
                }))
        });
        let collection = kit::switch("Collect data", collects, palette).on_change(cx.listener(
            |_, wanted: &bool, _, cx| {
                let changed = cx.airship().set_data_collection_enabled(*wanted);
                let done = if *wanted {
                    "The SDK works again"
                } else {
                    "The SDK keeps still"
                };
                tell(done, changed, cx);
                cx.notify();
            },
        ));
        let hint = "What the SDK may do. Switching data collection off stops everything.";
        let privacy = kit::section("Privacy", hint, palette)
            .child(collection)
            .child(
                div()
                    .pl_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .border_l_2()
                    .border_color(palette.line)
                    .children(features),
            );

        let choices = LOCALES.map(|(name, tag)| {
            kit::button(name, palette)
                .on_click(cx.listener(move |_, _, _, cx| Self::change_locale(Some(tag), cx)))
        });
        let hint = "Decides the language of messages and preference centers.";
        let locales = kit::section("Locale", hint, palette)
            .child(kit::fact("Now", locale, palette))
            .child(
                kit::row().children(choices).child(
                    kit::button("Same as the system", palette)
                        .on_click(cx.listener(|_, _, _, cx| Self::change_locale(None, cx))),
                ),
            );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(privacy)
            .child(locales)
    }
}
