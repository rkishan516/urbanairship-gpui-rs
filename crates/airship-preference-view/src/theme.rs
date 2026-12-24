//! The default look follows the Airship Android SDK and, in part, the Airship iOS
//! SDK (both Apache-2.0).

use airship_ui::Scheme;
use gpui::{FontWeight, Hsla, Pixels, SharedString, Styled, px, rgb};

/// How a preference center looks. Start from the default and change what should differ.
#[derive(Clone, Debug, PartialEq)]
pub struct PreferenceCenterTheme {
    pub light: PreferenceCenterColors,
    pub dark: PreferenceCenterColors,
    /// Always use these colours. `None` follows the window.
    pub scheme: Option<Scheme>,
    pub fonts: PreferenceCenterFonts,
    pub spacing: PreferenceCenterSpacing,
}

impl Default for PreferenceCenterTheme {
    fn default() -> Self {
        Self {
            light: PreferenceCenterColors::light(),
            dark: PreferenceCenterColors::dark(),
            scheme: None,
            fonts: PreferenceCenterFonts::default(),
            spacing: PreferenceCenterSpacing::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreferenceCenterColors {
    /// Behind the sections.
    pub background: Hsla,
    /// Behind the items of a section.
    pub surface: Hsla,
    pub text: Hsla,
    pub secondary_text: Hsla,
    /// Section titles, buttons, focus outlines, and whatever is on.
    pub accent: Hsla,
    pub on_accent: Hsla,
    /// Lines between the items of a section.
    pub divider: Hsla,
    /// The outline of a switch or chip that is off.
    pub control: Hsla,
    /// Behind the label of a section break.
    pub break_background: Hsla,
    pub break_text: Hsla,
    /// Behind the message that a change was not saved.
    pub error: Hsla,
    pub on_error: Hsla,
}

impl PreferenceCenterColors {
    pub fn light() -> Self {
        Self {
            background: rgb(0xf3f3f3).into(),
            surface: rgb(0xffffff).into(),
            text: rgb(0x000000).into(),
            secondary_text: rgb(0x616161).into(),
            accent: rgb(0x004bff).into(),
            on_accent: rgb(0xffffff).into(),
            divider: rgb(0xdedede).into(),
            control: rgb(0x767676).into(),
            break_background: rgb(0x616161).into(),
            break_text: rgb(0xffffff).into(),
            error: rgb(0xb00020).into(),
            on_error: rgb(0xffffff).into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            background: rgb(0x000000).into(),
            surface: rgb(0x161616).into(),
            text: rgb(0xffffff).into(),
            secondary_text: rgb(0xbdbdbd).into(),
            accent: rgb(0x8aa8ff).into(),
            on_accent: rgb(0x0a1333).into(),
            divider: rgb(0x363636).into(),
            control: rgb(0x8d8c8d).into(),
            break_background: rgb(0xbdbdbd).into(),
            break_text: rgb(0x121212).into(),
            error: rgb(0xff9aa8).into(),
            on_error: rgb(0x2b0006).into(),
        }
    }
}

/// The size and weight of one kind of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontSpec {
    pub size: Pixels,
    pub line_height: Pixels,
    pub weight: FontWeight,
}

impl FontSpec {
    pub fn new(size: Pixels, line_height: Pixels, weight: FontWeight) -> Self {
        Self {
            size,
            line_height,
            weight,
        }
    }

    pub(crate) fn on<E: Styled>(self, element: E) -> E {
        element
            .text_size(self.size)
            .line_height(self.line_height)
            .font_weight(self.weight)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreferenceCenterFonts {
    /// `None` keeps the font of the element around the view.
    pub family: Option<SharedString>,
    pub title: FontSpec,
    pub section_title: FontSpec,
    pub item_title: FontSpec,
    /// Descriptions and messages.
    pub body: FontSpec,
    /// Chips, buttons and section breaks.
    pub label: FontSpec,
}

impl Default for PreferenceCenterFonts {
    fn default() -> Self {
        Self {
            family: None,
            title: FontSpec::new(px(24.), px(32.), FontWeight::BOLD),
            section_title: FontSpec::new(px(18.), px(24.), FontWeight::BOLD),
            item_title: FontSpec::new(px(16.), px(24.), FontWeight::SEMIBOLD),
            body: FontSpec::new(px(14.), px(20.), FontWeight::NORMAL),
            label: FontSpec::new(px(14.), px(20.), FontWeight::SEMIBOLD),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreferenceCenterSpacing {
    /// Around the whole center.
    pub page: Pixels,
    /// Between sections.
    pub section: Pixels,
    /// Left and right of an item, and between its parts.
    pub item_x: Pixels,
    /// Above and below an item.
    pub item_y: Pixels,
    /// Between chips.
    pub chip: Pixels,
    pub corner_radius: Pixels,
    /// The content stays this narrow in a wide window.
    pub max_width: Pixels,
    pub switch_height: Pixels,
    pub alert_icon: Pixels,
}

impl Default for PreferenceCenterSpacing {
    fn default() -> Self {
        Self {
            page: px(16.),
            section: px(16.),
            item_x: px(16.),
            item_y: px(12.),
            chip: px(8.),
            corner_radius: px(12.),
            max_width: px(720.),
            switch_height: px(24.),
            alert_icon: px(60.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Rgba;

    /// The contrast ratio of WCAG 2.
    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let luminance = |color: Hsla| {
            let color = Rgba::from(color);
            let linear = |c: f32| {
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_default_colours_are_readable_in_both_schemes() {
        for (scheme, c) in [
            ("light", PreferenceCenterColors::light()),
            ("dark", PreferenceCenterColors::dark()),
        ] {
            for (what, front, back, least) in [
                ("text on the page", c.text, c.background, 4.5),
                ("text on a section", c.text, c.surface, 4.5),
                (
                    "description on the page",
                    c.secondary_text,
                    c.background,
                    4.5,
                ),
                ("description in a section", c.secondary_text, c.surface, 4.5),
                ("section title", c.accent, c.surface, 4.5),
                ("button label", c.on_accent, c.accent, 4.5),
                ("section break", c.break_text, c.break_background, 4.5),
                ("message", c.on_error, c.error, 4.5),
                ("mistake in a dialog", c.error, c.surface, 4.5),
                ("control that is off", c.control, c.surface, 3.0),
                ("focus outline on the page", c.accent, c.background, 3.0),
            ] {
                let ratio = contrast(front, back);
                assert!(ratio >= least, "{scheme}: {what} is {ratio:.2}");
            }
        }
    }
}
