//! The colours of the demo for the ready-made views of the SDK.

use airship_gpui::{
    forms,
    preference_view::{PreferenceCenterColors, PreferenceCenterTheme},
};

use crate::kit::Palette;

pub fn forms() -> forms::Theme {
    let colors = |palette: Palette| forms::Palette {
        background: palette.panel,
        text: palette.text,
        muted: palette.muted,
        accent: palette.accent,
        on_accent: palette.on_accent,
        field: palette.page,
        border: palette.muted,
        error: palette.bad,
    };
    forms::Theme {
        light: colors(Palette::light()),
        dark: colors(Palette::dark()),
        ..forms::Theme::default()
    }
}

pub fn preference_center() -> PreferenceCenterTheme {
    let colors = |palette: Palette| PreferenceCenterColors {
        background: palette.page,
        surface: palette.panel,
        text: palette.text,
        secondary_text: palette.muted,
        accent: palette.accent,
        on_accent: palette.on_accent,
        divider: palette.line,
        control: palette.muted,
        break_background: palette.line,
        break_text: palette.text,
        error: palette.bad,
        on_error: palette.page,
    };
    PreferenceCenterTheme {
        light: colors(Palette::light()),
        dark: colors(Palette::dark()),
        ..PreferenceCenterTheme::default()
    }
}
