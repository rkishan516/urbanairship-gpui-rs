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

/// The first font of the list that is `installed`, as in CSS. With none of them, a browser takes
/// its default font, which is the one of `serif`. An empty list names nothing, so the font of the
/// app stays.
pub(crate) fn first_installed(
    families: &[String],
    system: System,
    installed: impl Fn(&str) -> bool,
) -> Option<String> {
    let default = (!families.is_empty()).then_some("serif");
    let mut families = families.iter().map(String::as_str).chain(default);
    families.find_map(|family| {
        let mut names = [family]
            .into_iter()
            .chain(stand_ins(family, system).iter().copied());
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
/// `<input>` 20 letters, and take the widest glyph of the font for the last one. A letter that
/// is just short of a whole pixel counts as that pixel.
pub(crate) fn field_width(letter: Pixels, widest: Pixels) -> Pixels {
    (letter.max(letter.round()) * 19.).ceil() + widest.round()
}

/// The room for text and scroll bar in a `<textarea>` whose height is known but not its width.
pub(crate) fn area_width(letter: Pixels, bar: Pixels) -> Pixels {
    (letter.max(letter.round()) * 20.).ceil() + bar
}

/// How high the row of an `<input>` is, which is `line-height: normal`. All lengths are in
/// pixels of the screen, as browsers round each part of it to one of these.
pub(crate) fn row_height(family: &str, ascent: Pixels, descent: Pixels, size: Pixels) -> Pixels {
    ascent.abs().round() + descent.abs().round() + (size * line_gap(family)).round()
}

/// The room that a font wants between two rows, in parts of its size. GPUI does not tell it.
fn line_gap(family: &str) -> f32 {
    match family {
        "Arial" => 67. / 2048.,
        "Times New Roman" => 87. / 2048.,
        _ => 0.,
    }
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
        ] {
            let chosen = chosen(families, System::Windows, WINDOWS);
            assert_eq!(chosen.as_deref(), font, "{families:?}");
        }
    }

    /// Measured with Edge 159 on Windows 11, for labels, buttons and scores.
    #[test]
    fn families_that_are_all_missing_leave_it_to_the_browser_and_none_to_the_app() {
        for (system, installed, families, font) in [
            (System::Windows, WINDOWS, &[][..], None),
            (
                System::Windows,
                WINDOWS,
                &["geo", "casual"],
                Some("Times New Roman"),
            ),
            (System::Windows, &["Arial"], &["geo", "casual"], None),
            (System::MacOs, &["Times"], &["geo"], Some("Times")),
            (
                System::Linux,
                &["DejaVu Serif"],
                &["geo"],
                Some("DejaVu Serif"),
            ),
        ] {
            let chosen = chosen(families, system, installed);
            assert_eq!(chosen.as_deref(), font, "{families:?} on {system:?}");
        }
    }

    #[test]
    fn a_font_that_is_installed_wins_over_the_one_that_stands_in_for_it() {
        let installed = &["Arial", "Helvetica"];
        let chosen = chosen(&["Helvetica"], System::Windows, installed);
        assert_eq!(chosen.as_deref(), Some("Helvetica"));
    }

    /// Measured with Edge 159 on Windows 11, without the padding.
    #[test]
    fn a_row_is_as_high_as_the_letters_and_the_gap_of_the_font() {
        for (family, ascent, descent, size, height) in [
            ("Times New Roman", 1825., 443., 16., 18.),
            ("Arial", 1854., 434., 14., 16.),
            ("Segoe UI", 2210., 514., 14., 19.),
            ("Segoe UI", 2210., 514., 20., 27.),
            ("Georgia", 1878., 449., 14., 16.),
            ("Georgia", 1878., 449., 20., 22.),
            ("Courier New", 1705., 615., 20., 23.),
            ("Consolas", 1884., 514., 14., 17.),
            ("Consolas", 1884., 514., 20., 23.),
            ("Verdana", 2059., 430., 14., 17.),
            ("Verdana", 2059., 430., 20., 24.),
        ] {
            let [ascent, descent] = [ascent, descent].map(|it: f32| px(it / 2048. * size));
            let row = row_height(family, ascent, descent, px(size));
            assert_eq!(row, px(height), "{family}, {size} px");
        }
    }

    /// Measured with Edge 159 on Windows 11, without the padding. Without a size it is 16 px.
    #[test]
    fn a_field_has_room_for_nineteen_letters_and_the_widest_glyph() {
        for (font, letter, widest, room) in [
            ("Times New Roman", 8., 41.828, 194.),
            ("Arial", 8., 42.633, 195.),
            ("Segoe UI", 7.344, 41.148, 181.),
            ("Georgia", 8.078, 21.438, 175.),
            ("Verdana", 9.469, 33.32, 213.),
            ("Comic Sans MS", 9.445, 51.281, 231.),
            ("Courier New", 9.602, 11.906, 202.),
            ("Consolas", 8.797, 17.75, 189.),
            ("Consolas, 14 px", 7.697, 15.53, 168.),
            ("Verdana, 20 px", 11.836, 41.65, 270.),
        ] {
            assert_eq!(field_width(px(letter), px(widest)), px(room), "{font}");
        }
    }
}
