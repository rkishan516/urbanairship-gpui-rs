//! Which font of a computer a family of a layout stands for, and what a browser
//! derives from the measures of a font.

use gpui::Pixels;

/// The systems whose browsers choose different fonts for the generic names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum System {
    Windows,
    MacOs,
    Linux,
}

impl System {
    pub const HERE: Self = if cfg!(target_os = "windows") {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::MacOs
    } else {
        Self::Linux
    };
}

/// The first font of the list that is `installed`, as in CSS.
pub(crate) fn first_installed(
    families: &[String],
    system: System,
    installed: impl Fn(&str) -> bool,
) -> Option<String> {
    families.iter().find_map(|family| {
        let names = [family.as_str()].into_iter();
        let mut names = names.chain(stand_ins(family, system).iter().copied());
        names.find(|name| installed(name)).map(str::to_owned)
    })
}

/// The fonts that a browser takes for a generic family, and for a font of
/// another system. Those of Windows are measured with Edge 159. Those of macOS
/// and Linux are Chromium's defaults as documents have them, and what fontconfig
/// commonly makes of these. Nobody measured them.
fn stand_ins(family: &str, system: System) -> &'static [&'static str] {
    use System::{Linux, MacOs, Windows};

    match (family.to_ascii_lowercase().as_str(), system) {
        ("system-ui", _) => &[".SystemUIFont"],

        ("serif" | "times", Windows) => &["Times New Roman"],
        ("sans-serif" | "helvetica", Windows) => &["Arial"],
        ("cursive", Windows) => &["Comic Sans MS"],
        ("fantasy", Windows) => &["Impact"],
        ("monospace", Windows) => &["Consolas"],
        ("math", Windows) => &["Cambria Math"],
        ("courier", Windows) => &["Courier New"],

        ("serif", MacOs) => &["Times"],
        ("sans-serif", MacOs) => &["Helvetica"],
        ("cursive", MacOs) => &["Apple Chancery"],
        ("fantasy", MacOs) => &["Papyrus"],
        ("monospace", MacOs) => &["Menlo"],

        ("serif" | "times" | "times new roman", Linux) => {
            &["Times New Roman", "Liberation Serif", "DejaVu Serif"]
        }
        ("sans-serif" | "helvetica" | "arial", Linux) => {
            &["Arial", "Liberation Sans", "DejaVu Sans"]
        }
        ("cursive", Linux) => &["Comic Sans MS"],
        ("fantasy", Linux) => &["Impact"],
        ("monospace", Linux) => &["DejaVu Sans Mono", "Liberation Mono"],
        ("courier" | "courier new", Linux) => &["Courier New", "Liberation Mono"],
        _ => &[],
    }
}

/// The room for text in a field that has no width of its own. Browsers give an
/// `<input>` 20 letters, and take the widest glyph of the font for the last one.
pub(crate) fn field_width(letter: Pixels, widest: Pixels) -> Pixels {
    (letter * 19.).ceil() + widest.round()
}

#[cfg(test)]
mod tests {
    use gpui::px;

    use super::*;

    const WINDOWS: &[&str] = &[
        ".SystemUIFont",
        "Arial",
        "Cambria Math",
        "Comic Sans MS",
        "Consolas",
        "Courier New",
        "Georgia",
        "Impact",
        "Segoe Script",
        "Segoe UI",
        "Times New Roman",
    ];

    fn chosen(families: &[&str], system: System, installed: &[&str]) -> Option<String> {
        let families: Vec<String> = families.iter().map(ToString::to_string).collect();
        first_installed(&families, system, |name| installed.contains(&name))
    }

    #[test]
    fn a_generic_family_is_the_font_that_the_browser_takes() {
        // Measured with Edge 159 on Windows 11.
        for (family, font) in [
            ("serif", "Times New Roman"),
            ("sans-serif", "Arial"),
            ("cursive", "Comic Sans MS"),
            ("fantasy", "Impact"),
            ("monospace", "Consolas"),
            ("math", "Cambria Math"),
            ("system-ui", ".SystemUIFont"),
            ("Sans-Serif", "Arial"),
            ("SERIF", "Times New Roman"),
            ("Helvetica", "Arial"),
            ("Times", "Times New Roman"),
            ("Courier", "Courier New"),
        ] {
            let chosen = chosen(&[family], System::Windows, WINDOWS);
            assert_eq!(chosen.as_deref(), Some(font), "{family}");
        }
        for (system, family, font) in [
            (System::MacOs, "serif", "Times"),
            (System::MacOs, "sans-serif", "Helvetica"),
            (System::MacOs, "cursive", "Apple Chancery"),
            (System::MacOs, "monospace", "Menlo"),
            (System::Linux, "serif", "Liberation Serif"),
            (System::Linux, "sans-serif", "Liberation Sans"),
            (System::Linux, "Arial", "Liberation Sans"),
            (System::Linux, "monospace", "DejaVu Sans Mono"),
        ] {
            let chosen = chosen(&[family], system, &[font]);
            assert_eq!(chosen.as_deref(), Some(font), "{family} on {system:?}");
        }
    }

    #[test]
    fn a_family_that_is_missing_leaves_it_to_the_next_one() {
        for (families, font) in [
            (&["No Such Font", "Courier New"][..], Some("Courier New")),
            (&["No Such Font", "sans-serif"], Some("Arial")),
            (&["ui-sans-serif", "Georgia"], Some("Georgia")),
            (&["Georgia", "serif"], Some("Georgia")),
            (&["No Such Font"], None),
            (&[], None),
        ] {
            let chosen = chosen(families, System::Windows, WINDOWS);
            assert_eq!(chosen.as_deref(), font, "{families:?}");
        }
    }

    #[test]
    fn a_font_that_is_installed_wins_over_the_one_that_stands_in_for_it() {
        let installed = &["Arial", "Helvetica"];
        let chosen = chosen(&["Helvetica"], System::Windows, installed);
        assert_eq!(chosen.as_deref(), Some("Helvetica"));
    }

    /// Measured with Edge 159 on Windows 11, at 16 px and without the padding.
    #[test]
    fn a_field_has_room_for_nineteen_letters_and_the_widest_glyph() {
        for (font, letter, widest, room) in [
            ("Times New Roman", 8., 41.828, 194.),
            ("Arial", 8., 42.633, 195.),
            ("Segoe UI", 7.344, 41.148, 181.),
            ("Georgia", 8.078, 21.438, 175.),
            ("Verdana", 9.469, 33.32, 213.),
            ("Comic Sans MS", 9.445, 51.281, 231.),
        ] {
            assert_eq!(field_width(px(letter), px(widest)), px(room), "{font}");
        }
    }
}
