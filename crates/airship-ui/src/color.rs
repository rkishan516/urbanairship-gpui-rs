use gpui::{Hsla, Rgba, WindowAppearance};

/// Parses `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`. The leading `#` is optional.
pub fn parse_hex(hex: &str) -> Option<Hsla> {
    let digits = hex.trim().trim_start_matches('#');
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Rgba::try_from(format!("#{digits}").as_str())
        .ok()
        .map(Hsla::from)
}

/// Parses a hex colour and multiplies its alpha by `alpha`, clamped to `0.0..=1.0`.
pub fn parse_hex_alpha(hex: &str, alpha: f32) -> Option<Hsla> {
    let alpha = if alpha.is_nan() {
        1.0
    } else {
        alpha.clamp(0.0, 1.0)
    };
    parse_hex(hex).map(|color| color.opacity(alpha))
}

/// Whether a window is drawn light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scheme {
    #[default]
    Light,
    Dark,
}

impl Scheme {
    /// The value for this scheme.
    pub fn pick<T>(self, light: T, dark: T) -> T {
        match self {
            Scheme::Light => light,
            Scheme::Dark => dark,
        }
    }
}

impl From<WindowAppearance> for Scheme {
    fn from(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Scheme::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Scheme::Dark,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::rgba;

    #[test]
    fn parses_every_length_with_or_without_the_hash() {
        assert_eq!(parse_hex("#f00"), Some(rgba(0xff0000ff).into()));
        assert_eq!(parse_hex("f008"), Some(rgba(0xff000088).into()));
        assert_eq!(parse_hex(" #00FF00 "), Some(rgba(0x00ff00ff).into()));
        assert_eq!(parse_hex("#0000ff80"), Some(rgba(0x0000ff80).into()));
    }

    #[test]
    fn rejects_anything_else() {
        for bad in ["", "#", "#12", "#12345", "red", "#ggg", "#ééé", "#+12"] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn alpha_multiplies_the_alpha_in_the_hex() {
        assert_eq!(parse_hex_alpha("#000", 0.5).map(|c| c.a), Some(0.5));
        assert_eq!(parse_hex_alpha("#00000000", 1.0).map(|c| c.a), Some(0.0));
        assert_eq!(parse_hex_alpha("#000", 7.0).map(|c| c.a), Some(1.0));
    }

    #[test]
    fn scheme_follows_the_window_appearance() {
        assert_eq!(Scheme::from(WindowAppearance::VibrantDark), Scheme::Dark);
        assert_eq!(Scheme::from(WindowAppearance::Light).pick(1, 2), 1);
    }
}
