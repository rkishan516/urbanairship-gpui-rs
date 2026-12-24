use airship_ui::Scheme;
use gpui::{Hsla, Pixels, SharedString, Window, px, rgb};

/// How the views of this crate look, in light and in dark windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub light: Palette,
    pub dark: Palette,
    /// Always use these colours. `None` follows the window.
    pub scheme: Option<Scheme>,
    /// Defaults to the font around the view.
    pub font_family: Option<SharedString>,
    pub corner_radius: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Hsla,
    pub text: Hsla,
    /// Placeholders and secondary text.
    pub muted: Hsla,
    /// Buttons, links and focus rings.
    pub accent: Hsla,
    /// Text on the accent colour.
    pub on_accent: Hsla,
    /// The background of input fields.
    pub field: Hsla,
    pub border: Hsla,
    pub error: Hsla,
}

impl Theme {
    pub(crate) fn palette(&self, window: &Window) -> Palette {
        self.scheme
            .unwrap_or_else(|| Scheme::from(window.appearance()))
            .pick(self.light, self.dark)
    }
}

impl Default for Theme {
    fn default() -> Self {
        let color = |hex| rgb(hex).into();
        Self {
            light: Palette {
                background: color(0xffffff),
                text: color(0x0f172a),
                muted: color(0x475569),
                accent: color(0x1d4ed8),
                on_accent: color(0xffffff),
                field: color(0xffffff),
                border: color(0x64748b),
                error: color(0xb91c1c),
            },
            dark: Palette {
                background: color(0x1e293b),
                text: color(0xf1f5f9),
                muted: color(0xcbd5e1),
                accent: color(0x93c5fd),
                on_accent: color(0x0f172a),
                field: color(0x0f172a),
                border: color(0x94a3b8),
                error: color(0xfca5a5),
            },
            scheme: None,
            font_family: None,
            corner_radius: px(8.),
        }
    }
}
