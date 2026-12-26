//! Which font of a computer a family of a layout stands for, and what a browser
//! derives from the measures of a font.

use gpui::{Font, FontWeight, Pixels, StyleRefinement, Styled};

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

/// The least weight that browsers call bold.
const BOLD: FontWeight = FontWeight::SEMIBOLD;

/// A font of this computer that a layout names.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedFont {
    pub family: String,
    /// The weight that is part of the name.
    pub weight: Option<f32>,
}

impl NamedFont {
    /// The text of a layout in this font. The weight in the name wins over the one of the text. For
    /// bold text a browser thickens the letters of a light or regular font. GPUI does not do that in
    /// a family with bold letters, so that text gets these, which are wider.
    pub fn on(self, style: StyleRefinement) -> StyleRefinement {
        let asked = style.text.font_weight.unwrap_or_default();
        let weight = self.weight.map(FontWeight);
        let weight = weight.filter(|_| !self.follows(asked));
        let style = style.font_family(self.family);
        match weight {
            Some(weight) => style.font_weight(weight),
            None => style,
        }
    }

    /// Whether text of this weight gets it, and not the one that is part of the name.
    pub fn follows(&self, weight: FontWeight) -> bool {
        let is_light = |own: f32| FontWeight(own) < BOLD;
        self.weight
            .is_none_or(|own| is_light(own) && weight >= BOLD)
    }
}

/// The first font of the list that is `installed`, as in CSS. With none of them, a browser takes
/// its default font, which is the one of `serif`. A list that is empty or no CSS says nothing, so
/// the font of the app stays.
pub(crate) fn first_installed(
    families: &[String],
    system: System,
    installed: impl Fn(&str) -> bool,
) -> Option<NamedFont> {
    let mut names = names(families)?;
    names.push(Name {
        text: "serif".to_owned(),
        is_quoted: false,
    });
    names.iter().find_map(|name| {
        let mut families = [name.text.as_str()]
            .into_iter()
            .chain(name.stand_ins(system).iter().copied());
        let family = families.find(|family| installed(family));
        let family = family.map(|family| NamedFont {
            family: family.to_owned(),
            weight: None,
        });
        family.or_else(|| by_last_word(&name.text).filter(|it| installed(&it.family)))
    })
}

/// One name in a list of fonts.
struct Name {
    text: String,
    is_quoted: bool,
}

impl Name {
    /// A generic family in quotes is the name of a font, but for one that Edge knows in this
    /// spelling only.
    fn stand_ins(&self, system: System) -> &'static [&'static str] {
        if self.is_quoted && self.text != "system-ui" && is_one_of(&self.text, GENERIC) {
            &[]
        } else {
            stand_ins(&self.text, system)
        }
    }
}

const GENERIC: &[&str] = &[
    "serif",
    "sans-serif",
    "cursive",
    "fantasy",
    "monospace",
    "system-ui",
    "math",
];

/// The words that CSS keeps for itself.
const RESERVED: &[&str] = &[
    "inherit",
    "initial",
    "unset",
    "revert",
    "revert-layer",
    "revert-rule",
    "default",
];

fn is_one_of(word: &str, words: &[&str]) -> bool {
    words.iter().any(|it| it.eq_ignore_ascii_case(word))
}

/// The names in a list, or none if a browser drops the list. The Web SDK writes each entry into a
/// style twice, as it is and in double quotes. So an entry that is no CSS costs the whole list, and
/// a semicolon ends it.
fn names(families: &[String]) -> Option<Vec<Name>> {
    let mut names = Vec::new();
    for (index, entry) in families.iter().enumerate() {
        let entry = match index {
            0 => entry.trim_start_matches(is_script_blank),
            _ => entry,
        };
        if read_entry(entry, &mut names)? == End::OfList {
            return Some(names);
        }
        if !fits_in_double_quotes(&families[index]) {
            return None;
        }
    }
    (!names.is_empty()).then_some(names)
}

#[derive(PartialEq)]
enum End {
    OfEntry,
    OfList,
}

fn read_entry(entry: &str, names: &mut Vec<Name>) -> Option<End> {
    let mut rest = entry;
    loop {
        rest = rest.trim_start_matches(is_blank);
        let (name, after) = match rest.strip_prefix('\'') {
            Some(quoted) => {
                let (text, after) = quoted.split_once('\'')?;
                if escapes_what_follows(text) {
                    return None;
                }
                let name = Name {
                    text: text.to_owned(),
                    is_quoted: true,
                };
                (name, after.trim_start_matches(is_blank))
            }
            None => {
                let end = rest.find([',', ';']).unwrap_or(rest.len());
                let (words, after) = rest.split_at(end);
                let name = Name {
                    text: unquoted(words)?,
                    is_quoted: false,
                };
                (name, after)
            }
        };
        names.push(name);
        if after.is_empty() {
            return Some(End::OfEntry);
        }
        if after.starts_with(';') {
            return Some(End::OfList);
        }
        rest = after.strip_prefix(',')?;
    }
}

/// Whether the text is one string of CSS between double quotes.
fn fits_in_double_quotes(text: &str) -> bool {
    !text.contains(['"', '\n', '\r', '\x0c']) && !escapes_what_follows(text)
}

fn escapes_what_follows(text: &str) -> bool {
    let backslashes = text.len() - text.trim_end_matches('\\').len();
    !backslashes.is_multiple_of(2)
}

/// A name without quotes, which is words with one blank between them.
fn unquoted(name: &str) -> Option<String> {
    let words: Vec<&str> = name.split(is_blank).filter(|it| !it.is_empty()).collect();
    let is_name = match words.as_slice() {
        [] => false,
        [word] => !is_one_of(word, RESERVED),
        [first, ..] => !is_one_of(first, GENERIC),
    };
    (is_name && words.iter().all(|word| is_identifier(word))).then(|| words.join(" "))
}

/// The blanks of CSS. One that does not break is a letter there.
fn is_blank(letter: char) -> bool {
    matches!(letter, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

/// The blanks of JavaScript. The Web SDK loses them at the start of the list.
fn is_script_blank(letter: char) -> bool {
    letter == '\u{feff}' || (letter.is_whitespace() && letter != '\u{85}')
}

fn is_identifier(word: &str) -> bool {
    let is_start =
        |it: char| it.is_ascii_alphabetic() || matches!(it, '_' | '\\') || !it.is_ascii();
    let start = word.strip_prefix('-').unwrap_or(word);
    (start.starts_with(is_start) || word.starts_with("--"))
        && word
            .chars()
            .all(|it| is_start(it) || it.is_ascii_digit() || it == '-')
}

/// What a name says that is no family itself, such as "Segoe UI Light". A browser on Windows
/// knows these last words, and no name with "Bold", "Italic" or "Semilight". Measured with Edge
/// 159. Nobody measured it on macOS and Linux.
fn by_last_word(name: &str) -> Option<NamedFont> {
    let (family, word) = name.rsplit_once(' ')?;
    let weight = match word.to_ascii_lowercase().as_str() {
        "thin" => Some(100.),
        "extralight" | "ultralight" => Some(200.),
        "light" => Some(300.),
        "regular" => Some(400.),
        "medium" => Some(500.),
        "demibold" | "semibold" => Some(600.),
        "extrabold" | "ultrabold" => Some(800.),
        "black" | "heavy" => Some(900.),
        // GPUI has no widths, so the letters stay as wide as those of the family.
        "ultracondensed" | "extracondensed" | "condensed" | "semicondensed" | "narrow"
        | "semiexpanded" | "expanded" | "extraexpanded" | "ultraexpanded" => None,
        _ => return None,
    };
    Some(NamedFont {
        family: family.to_owned(),
        weight,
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
pub(crate) fn row_height(font: &Font, ascent: Pixels, descent: Pixels, size: Pixels) -> Pixels {
    ascent.abs().round() + descent.abs().round() + (size * line_gap(font)).round()
}

/// The room that a font wants between two rows, in parts of its size. GPUI does not tell it.
/// Measured with Edge 159 for all fonts of Windows 11. Those that are missing here want none.
fn line_gap(font: &Font) -> f32 {
    let is_light = font.weight <= FontWeight::LIGHT;
    let is_bold = font.weight >= BOLD;
    match font.family.to_ascii_lowercase().as_str() {
        // From this weight on it is Arial Black, which has none.
        "arial" if font.weight >= FontWeight::EXTRA_BOLD => 0.,
        "arial" => 67. / 2048.,
        "times new roman" => 87. / 2048.,
        "bahnschrift" => 0.2,
        "cambria math" => 0.172,
        "ebrima" => 0.028,
        "gabriola" => 0.7,
        "microsoft yahei" if is_light => 0.053,
        "microsoft yahei light" => 0.053,
        "microsoft yi baiti" => 0.026,
        "mingliu-extb" | "mingliu_hkscs-extb" | "mingliu_mscs-extb" | "pmingliu-extb" => 0.199,
        "mongolian baiti" => 0.09,
        "nirmala text" => 0.862,
        "simsun" | "nsimsun" => 0.141,
        "segoe print" => 0.022,
        "segoe script" if is_bold => 0.022,
        "yu gothic" | "yu gothic light" | "yu gothic medium" => 0.315,
        family if family.starts_with("bahnschrift ") => 0.2,
        family if family.starts_with("sitka ") => 0.25,
        _ => 0.,
    }
}

#[cfg(test)]
mod tests {
    use gpui::{font, px};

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
        named(&families, system, installed).map(|font| font.family)
    }

    fn named(families: &[String], system: System, installed: &[&str]) -> Option<NamedFont> {
        first_installed(families, system, |name| installed.contains(&name))
    }

    /// Measured with Edge 159 on Windows 11.
    #[test]
    fn the_last_word_of_a_name_is_a_weight_or_a_width_of_the_family() {
        let segoe = |weight| ("Segoe UI", Some(weight));
        for (name, (family, weight)) in [
            ("Segoe UI Thin", segoe(100.)),
            ("Segoe UI ExtraLight", segoe(200.)),
            ("Segoe UI Ultralight", segoe(200.)),
            ("Segoe UI Light", segoe(300.)),
            ("Segoe UI LIGHT", segoe(300.)),
            ("Segoe UI Regular", segoe(400.)),
            ("Segoe UI Medium", segoe(500.)),
            ("Segoe UI Demibold", segoe(600.)),
            ("Segoe UI Semibold", segoe(600.)),
            ("Segoe UI Extrabold", segoe(800.)),
            ("Segoe UI Ultrabold", segoe(800.)),
            ("Segoe UI Heavy", segoe(900.)),
            ("Arial Black", ("Arial", Some(900.))),
            ("Arial Narrow", ("Arial", None)),
            ("Arial Condensed", ("Arial", None)),
            ("Arial Expanded", ("Arial", None)),
            ("Segoe UI", ("Segoe UI", None)),
            ("Segoe UI Semilight", ("Times New Roman", None)),
            ("Segoe UI Bold", ("Times New Roman", None)),
            ("Segoe UI Italic", ("Times New Roman", None)),
            ("Segoe UI Light Italic", ("Times New Roman", None)),
            ("Segoe UI Regular Light", ("Times New Roman", None)),
            ("SegoeUI-Light", ("Times New Roman", None)),
            ("Segoe UILight", ("Times New Roman", None)),
            ("Helvetica Light", ("Times New Roman", None)),
            ("Light", ("Times New Roman", None)),
        ] {
            let found = named(&[name.to_owned()], System::Windows, WINDOWS).expect(name);
            assert_eq!(
                (found.family.as_str(), found.weight),
                (family, weight),
                "{name}"
            );
        }
    }

    /// Measured with Edge 159, but for the bold text in a light font.
    #[test]
    fn the_weight_in_a_name_wins_over_the_one_of_the_text() {
        for (name, text, wanted) in [
            (Some(300.), 400., 300.),
            (Some(400.), 300., 400.),
            (Some(600.), 700., 600.),
            (Some(900.), 400., 900.),
            (Some(900.), 700., 900.),
            (Some(300.), 700., 700.),
            (Some(400.), 600., 600.),
            (None, 700., 700.),
        ] {
            let font = NamedFont {
                family: "Tide".to_owned(),
                weight: name,
            };
            let style = font.on(StyleRefinement::default().font_weight(FontWeight(text)));
            let weight = style.text.font_weight;
            assert_eq!(weight, Some(FontWeight(wanted)), "{name:?}, {text}");
        }
    }

    #[test]
    fn a_family_wins_over_what_its_last_word_says() {
        let installed = &["Tide", "Tide Light"];
        let found = named(&["Tide Light".to_owned()], System::Windows, installed);
        let found = found.map(|it| (it.family, it.weight));
        assert_eq!(found, Some(("Tide Light".to_owned(), None)));
    }

    /// Measured with the Web SDK 2.25.2 in Edge 159, on a page with a font of its own.
    #[test]
    fn a_list_is_read_as_css_reads_it() {
        for (families, font) in [
            (&["Georgia, serif"][..], "Georgia"),
            (&["No Such, Courier New"], "Courier New"),
            (&["'Georgia'"], "Georgia"),
            (&[" Georgia "], "Georgia"),
            (&["Courier  New"], "Courier New"),
            (&["\tGeorgia"], "Georgia"),
            (&["_No", "Georgia"], "Georgia"),
            (&["-apple-system", "Georgia"], "Georgia"),
            (&["Georgia;"], "Georgia"),
            (&["Georgia;", "Courier New"], "Georgia"),
            (&["'No, Georgia'"], "Times New Roman"),
            (&["'No, Georgia'", "Courier New"], "Courier New"),
            (&["'Courier  New'"], "Times New Roman"),
            (&["' Georgia '"], "Times New Roman"),
            (&["'sans-serif'"], "Times New Roman"),
            (&["'serif'", "Georgia"], "Georgia"),
            (&["Segoe UI\u{a0}Black"], "Times New Roman"),
            (&["'system-ui'", "Courier New"], ".SystemUIFont"),
            (&["'SYSTEM-UI'", "Courier New"], "Courier New"),
            (&["No Such, 'Georgia'"], "Georgia"),
            (&["'Georgia' , serif"], "Georgia"),
            (&["--Font", "Georgia"], "Georgia"),
            (&["\u{a0}Georgia"], "Georgia"),
            (&["\u{b}Georgia"], "Georgia"),
            (&["\u{feff}Georgia"], "Georgia"),
            (&["\u{a0}'Georgia'"], "Georgia"),
            (
                &["No Such", "\u{3000}Georgia", "Courier New"],
                "Courier New",
            ),
            (&["\u{85}Georgia", "Courier New"], "Courier New"),
            (&["No\\\\", "Georgia"], "Georgia"),
        ] {
            let chosen = chosen(families, System::Windows, WINDOWS);
            assert_eq!(chosen.as_deref(), Some(font), "{families:?}");
        }
    }

    /// Measured with the Web SDK 2.25.2 in Edge 159, on a page with a font of its own.
    #[test]
    fn a_list_that_is_no_css_leaves_the_font_of_the_app() {
        for families in [
            &["\"Georgia\""][..],
            &["\"Georgia\"", "Courier New"],
            &[""],
            &["", "Georgia"],
            &["Georgia", ""],
            &["Georgia,"],
            &[" , Georgia"],
            &["'Georgia"],
            &["Georgia'"],
            &["1 Font"],
            &["Font 1", "Georgia"],
            &["Source Sans 3", "Arial"],
            &["Font #1", "Georgia"],
            &["No (Such)", "Georgia"],
            &["Arial/Black", "Georgia"],
            &["A&B", "Georgia"],
            &["Segoe UI Black."],
            &["Georgia !important"],
            &["sans-serif light"],
            &["sans-serif black"],
            &["system-ui light", "Georgia"],
            &["inherit"],
            &["Georgia", "inherit"],
            &["initial", "Georgia"],
            &["revert-rule"],
            &["Georgia\n"],
            &["\nGeorgia"],
            &["\rGeorgia"],
            &["\u{c}Georgia"],
            &["'Georgia\\'"],
            &["'Georgia\\'", "Courier New"],
            &["'No\\'", "Georgia"],
            &["Courier\nNew"],
            &["'No \"Such\"'", "Georgia"],
            &["Georgia\\"],
            &["'Georgia", "Courier New'"],
        ] {
            let chosen = chosen(families, System::Windows, WINDOWS);
            assert_eq!(chosen, None, "{families:?}");
        }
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
        for (name, weight, ascent, descent, size, height) in [
            ("Times New Roman", 400., 1825., 443., 16., 18.),
            ("Arial", 400., 1854., 434., 14., 16.),
            ("arial", 400., 1854., 434., 14., 16.),
            ("Arial", 700., 1854., 434., 14., 16.),
            ("Arial", 900., 2254., 634., 20., 28.),
            ("Segoe UI", 400., 2210., 514., 14., 19.),
            ("Segoe UI", 400., 2210., 514., 20., 27.),
            ("Georgia", 400., 1878., 449., 14., 16.),
            ("Georgia", 400., 1878., 449., 20., 22.),
            ("Courier New", 400., 1705., 615., 20., 23.),
            ("Consolas", 400., 1884., 514., 14., 17.),
            ("Consolas", 400., 1884., 514., 20., 23.),
            ("Verdana", 400., 2059., 430., 14., 17.),
            ("Verdana", 400., 2059., 430., 20., 24.),
            ("Yu Gothic Medium", 400., 2028., 608., 16., 26.),
            ("Yu Gothic", 400., 2017., 619., 20., 32.),
            ("Nirmala Text", 400., 1589., 459., 14., 26.),
            ("Sitka Text", 600., 1550., 498., 20., 25.),
            ("Bahnschrift", 300., 1626., 422., 20., 24.),
            ("Gabriola", 400., 1401., 647., 16., 27.),
            ("Microsoft YaHei", 300., 2081., 537., 20., 26.),
            ("Segoe Script", 700., 2230., 1014., 20., 32.),
        ] {
            let [ascent, descent] = [ascent, descent].map(|it: f32| px(it / 2048. * size));
            let mut wanted = font(name);
            wanted.weight = FontWeight(weight);
            let row = row_height(&wanted, ascent, descent, px(size));
            assert_eq!(row, px(height), "{name} {weight}, {size} px");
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
