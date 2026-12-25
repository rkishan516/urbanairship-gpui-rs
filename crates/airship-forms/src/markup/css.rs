//! The CSS values that an inline style of a translated text plausibly holds.

use std::{collections::HashMap, sync::LazyLock};

use gpui::{Hsla, Rgba, hsla};

/// The colours that CSS knows by name, as red, green and blue in hexadecimal.
const NAMED: &str = "aliceblue=f0f8ff antiquewhite=faebd7 aqua=00ffff aquamarine=7fffd4 azure=f0ffff beige=f5f5dc \
    bisque=ffe4c4 black=000000 blanchedalmond=ffebcd blue=0000ff blueviolet=8a2be2 brown=a52a2a \
    burlywood=deb887 cadetblue=5f9ea0 chartreuse=7fff00 chocolate=d2691e coral=ff7f50 \
    cornflowerblue=6495ed cornsilk=fff8dc crimson=dc143c cyan=00ffff darkblue=00008b \
    darkcyan=008b8b darkgoldenrod=b8860b darkgray=a9a9a9 darkgreen=006400 darkgrey=a9a9a9 \
    darkkhaki=bdb76b darkmagenta=8b008b darkolivegreen=556b2f darkorange=ff8c00 \
    darkorchid=9932cc darkred=8b0000 darksalmon=e9967a darkseagreen=8fbc8f darkslateblue=483d8b \
    darkslategray=2f4f4f darkslategrey=2f4f4f darkturquoise=00ced1 darkviolet=9400d3 \
    deeppink=ff1493 deepskyblue=00bfff dimgray=696969 dimgrey=696969 dodgerblue=1e90ff \
    firebrick=b22222 floralwhite=fffaf0 forestgreen=228b22 fuchsia=ff00ff gainsboro=dcdcdc \
    ghostwhite=f8f8ff gold=ffd700 goldenrod=daa520 gray=808080 green=008000 greenyellow=adff2f \
    grey=808080 honeydew=f0fff0 hotpink=ff69b4 indianred=cd5c5c indigo=4b0082 ivory=fffff0 \
    khaki=f0e68c lavender=e6e6fa lavenderblush=fff0f5 lawngreen=7cfc00 lemonchiffon=fffacd \
    lightblue=add8e6 lightcoral=f08080 lightcyan=e0ffff lightgoldenrodyellow=fafad2 \
    lightgray=d3d3d3 lightgreen=90ee90 lightgrey=d3d3d3 lightpink=ffb6c1 lightsalmon=ffa07a \
    lightseagreen=20b2aa lightskyblue=87cefa lightslategray=778899 lightslategrey=778899 \
    lightsteelblue=b0c4de lightyellow=ffffe0 lime=00ff00 limegreen=32cd32 linen=faf0e6 \
    magenta=ff00ff maroon=800000 mediumaquamarine=66cdaa mediumblue=0000cd mediumorchid=ba55d3 \
    mediumpurple=9370db mediumseagreen=3cb371 mediumslateblue=7b68ee mediumspringgreen=00fa9a \
    mediumturquoise=48d1cc mediumvioletred=c71585 midnightblue=191970 mintcream=f5fffa \
    mistyrose=ffe4e1 moccasin=ffe4b5 navajowhite=ffdead navy=000080 oldlace=fdf5e6 olive=808000 \
    olivedrab=6b8e23 orange=ffa500 orangered=ff4500 orchid=da70d6 palegoldenrod=eee8aa \
    palegreen=98fb98 paleturquoise=afeeee palevioletred=db7093 papayawhip=ffefd5 \
    peachpuff=ffdab9 peru=cd853f pink=ffc0cb plum=dda0dd powderblue=b0e0e6 purple=800080 \
    rebeccapurple=663399 red=ff0000 rosybrown=bc8f8f royalblue=4169e1 saddlebrown=8b4513 \
    salmon=fa8072 sandybrown=f4a460 seagreen=2e8b57 seashell=fff5ee sienna=a0522d silver=c0c0c0 \
    skyblue=87ceeb slateblue=6a5acd slategray=708090 slategrey=708090 snow=fffafa \
    springgreen=00ff7f steelblue=4682b4 tan=d2b48c teal=008080 thistle=d8bfd8 tomato=ff6347 \
    turquoise=40e0d0 violet=ee82ee wheat=f5deb3 white=ffffff whitesmoke=f5f5f5 yellow=ffff00 \
    yellowgreen=9acd32";

static COLORS: LazyLock<HashMap<&'static str, u32>> = LazyLock::new(|| {
    let entries = NAMED.split(' ').filter_map(|entry| {
        let (name, hexadecimal) = entry.split_once('=')?;
        Some((name, u32::from_str_radix(hexadecimal, 16).ok()?))
    });
    entries.collect()
});

/// A font size as CSS gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Size {
    /// So many times the size around it.
    Times(f32),
    Pixels(f32),
}

/// The declarations of a `style` attribute as lower-case name and value.
pub(super) fn declarations(style: &str) -> impl Iterator<Item = (String, &str)> {
    style.split(';').filter_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        let value = value.trim();
        let value = match value.to_ascii_lowercase().rfind("!important") {
            Some(at) => value[..at].trim_end(),
            None => value,
        };
        Some((name.trim().to_ascii_lowercase(), value))
    })
}

/// `None` for what is no colour, and for `inherit` and `currentcolor`, which change nothing.
pub(super) fn color(value: &str) -> Option<Hsla> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(digits) = value.strip_prefix('#') {
        return hexadecimal(digits);
    }
    if value == "transparent" {
        return Some(gpui::transparent_black());
    }
    if let Some(rgb) = COLORS.get(value.as_str()) {
        return Some(gpui::rgb(*rgb).into());
    }
    let (function, arguments) = value.strip_suffix(')')?.split_once('(')?;
    let mut arguments = arguments
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|argument| !argument.is_empty());
    let (first, second, third) = (arguments.next()?, arguments.next()?, arguments.next()?);
    let alpha = match arguments.next() {
        Some(alpha) => part(alpha, 1.)?,
        None => 1.,
    };
    match function.trim() {
        "rgb" | "rgba" => Some(
            Rgba {
                r: part(first, 255.)?,
                g: part(second, 255.)?,
                b: part(third, 255.)?,
                a: alpha,
            }
            .into(),
        ),
        "hsl" | "hsla" => {
            let hue: f32 = first.trim_end_matches("deg").parse().ok()?;
            let percent = |text: &str| part(text.strip_suffix('%')?, 100.);
            let (saturation, lightness) = (percent(second)?, percent(third)?);
            Some(hsla(
                hue.rem_euclid(360.) / 360.,
                saturation,
                lightness,
                alpha,
            ))
        }
        _ => None,
    }
}

/// A number out of `whole`, or a percentage, as a share between zero and one.
fn part(text: &str, whole: f32) -> Option<f32> {
    let share = match text.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok()? / 100.,
        None => text.parse::<f32>().ok()? / whole,
    };
    Some(share.clamp(0., 1.))
}

fn hexadecimal(digits: &str) -> Option<Hsla> {
    let digits: Vec<u8> = digits
        .chars()
        .map(|digit| digit.to_digit(16).map(|digit| digit as u8))
        .collect::<Option<_>>()?;
    let short = |ix: usize| f32::from(digits[ix] * 17) / 255.;
    let long = |ix: usize| f32::from(digits[ix] * 16 + digits[ix + 1]) / 255.;
    let (r, g, b, a) = match digits.len() {
        3 => (short(0), short(1), short(2), 1.),
        4 => (short(0), short(1), short(2), short(3)),
        6 => (long(0), long(2), long(4), 1.),
        8 => (long(0), long(2), long(4), long(6)),
        _ => return None,
    };
    Some(Rgba { r, g, b, a }.into())
}

/// The colour of the `color` attribute of old HTML, which may lack the `#`.
pub(super) fn old_color(value: &str) -> Option<Hsla> {
    color(value).or_else(|| hexadecimal(value.trim()))
}

pub(super) fn font_size(value: &str) -> Option<Size> {
    let value = value.trim().to_ascii_lowercase();
    let keyword = match value.as_str() {
        "xx-small" => Size::Pixels(9.),
        "x-small" => Size::Pixels(10.),
        "small" => Size::Pixels(13.),
        "medium" => Size::Pixels(16.),
        "large" => Size::Pixels(18.),
        "x-large" => Size::Pixels(24.),
        "xx-large" => Size::Pixels(32.),
        "xxx-large" => Size::Pixels(48.),
        "smaller" => Size::Times(1. / 1.2),
        "larger" => Size::Times(1.2),
        _ => {
            let unit_at = value.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
            let number: f32 = value[..unit_at].parse().ok()?;
            let size = match &value[unit_at..] {
                "px" => Size::Pixels(number),
                "pt" => Size::Pixels(number * 4. / 3.),
                "rem" => Size::Pixels(number * 16.),
                "em" => Size::Times(number),
                "%" => Size::Times(number / 100.),
                _ => return None,
            };
            return (number > 0.).then_some(size);
        }
    };
    Some(keyword)
}

/// The size of the `size` attribute of old HTML: one to seven, or steps from three.
pub(super) fn old_font_size(value: &str) -> Option<Size> {
    let value = value.trim();
    let number: i32 = value.trim_start_matches('+').parse().ok()?;
    let is_step = value.starts_with(['+', '-']);
    let step = if is_step {
        number.saturating_add(3)
    } else {
        number
    };
    let pixels = [10., 13., 16., 18., 24., 32., 48.][(step.clamp(1, 7) - 1) as usize];
    Some(Size::Pixels(pixels))
}

/// The first family of a `font-family`. `Err` when that is the word for any monospaced
/// font, `None` when it is another word for a kind of font.
pub(super) fn font_family(value: &str) -> Option<Result<&str, Monospace>> {
    let first = value.split(',').next()?.trim();
    let first = first.trim_matches(['"', '\'']).trim();
    match first.to_ascii_lowercase().as_str() {
        "monospace" | "ui-monospace" => Some(Err(Monospace)),
        "" | "serif" | "sans-serif" | "system-ui" | "cursive" | "fantasy" | "inherit"
        | "initial" | "unset" | "ui-serif" | "ui-sans-serif" | "ui-rounded" | "math" => None,
        _ => Some(Ok(first)),
    }
}

/// Any font with letters of one width.
#[derive(Debug, PartialEq)]
pub(super) struct Monospace;

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(value: &str) -> Option<[u8; 4]> {
        let color = Rgba::from(color(value)?);
        Some([color.r, color.g, color.b, color.a].map(|part| (part * 255.).round() as u8))
    }

    #[test]
    fn reads_colours() {
        assert_eq!(rgba("#f00"), Some([255, 0, 0, 255]));
        assert_eq!(rgba("#0f08"), Some([0, 255, 0, 136]));
        assert_eq!(rgba(" #1D4ED8 "), Some([29, 78, 216, 255]));
        assert_eq!(rgba("#1d4ed880"), Some([29, 78, 216, 128]));
        assert_eq!(rgba("rgb(255, 0, 0)"), Some([255, 0, 0, 255]));
        assert_eq!(rgba("rgba(0,0,255,0.5)"), Some([0, 0, 255, 128]));
        assert_eq!(rgba("rgb(0 128 0 / 50%)"), Some([0, 128, 0, 128]));
        assert_eq!(rgba("rgb(100%, 0%, 50%)"), Some([255, 0, 128, 255]));
        assert_eq!(rgba("hsl(120, 100%, 50%)"), Some([0, 255, 0, 255]));
        assert_eq!(rgba("hsla(240deg 100% 50% / 0.5)"), Some([0, 0, 255, 128]));
        assert_eq!(rgba("RebeccaPurple"), Some([102, 51, 153, 255]));
        assert_eq!(rgba("transparent"), Some([0, 0, 0, 0]));
        for none in [
            "inherit",
            "currentcolor",
            "#12",
            "#ggg",
            "rgb(1,2)",
            "nocolour",
            "",
        ] {
            assert_eq!(rgba(none), None, "{none}");
        }
        assert_eq!(COLORS.len(), NAMED.split(' ').count());
    }

    #[test]
    fn reads_old_colours_without_the_hash() {
        let red = Some(Hsla::from(gpui::rgb(0xff0000)));
        assert_eq!(old_color("ff0000"), red);
        assert_eq!(old_color("#f00"), red);
        assert_eq!(old_color("red"), red);
    }

    #[test]
    fn reads_font_sizes() {
        assert_eq!(font_size("20px"), Some(Size::Pixels(20.)));
        assert_eq!(font_size("12pt"), Some(Size::Pixels(16.)));
        assert_eq!(font_size("1rem"), Some(Size::Pixels(16.)));
        assert_eq!(font_size("1.5em"), Some(Size::Times(1.5)));
        assert_eq!(font_size("150%"), Some(Size::Times(1.5)));
        assert_eq!(font_size("X-Large"), Some(Size::Pixels(24.)));
        assert_eq!(font_size("smaller"), Some(Size::Times(1. / 1.2)));
        assert_eq!(font_size("larger"), Some(Size::Times(1.2)));
        for none in ["12", "0px", "-2px", "big", "2vw", ""] {
            assert_eq!(font_size(none), None, "{none}");
        }
    }

    #[test]
    fn reads_old_font_sizes() {
        let pixels = |value| old_font_size(value);
        assert_eq!(pixels("1"), Some(Size::Pixels(10.)));
        assert_eq!(pixels("3"), Some(Size::Pixels(16.)));
        assert_eq!(pixels("5"), Some(Size::Pixels(24.)));
        assert_eq!(pixels("7"), Some(Size::Pixels(48.)));
        assert_eq!(pixels("0"), Some(Size::Pixels(10.)));
        assert_eq!(pixels("9"), Some(Size::Pixels(48.)));
        assert_eq!(pixels("+1"), Some(Size::Pixels(18.)));
        assert_eq!(pixels("-1"), Some(Size::Pixels(13.)));
        assert_eq!(pixels("+2"), Some(Size::Pixels(24.)));
        assert_eq!(pixels("+2147483647"), Some(Size::Pixels(48.)));
        assert_eq!(pixels("large"), None);
    }

    #[test]
    fn reads_the_first_font_family() {
        assert_eq!(
            font_family("'Courier New', monospace"),
            Some(Ok("Courier New"))
        );
        assert_eq!(font_family("Georgia"), Some(Ok("Georgia")));
        assert_eq!(font_family("monospace"), Some(Err(Monospace)));
        assert_eq!(font_family("sans-serif"), None);
    }

    #[test]
    fn reads_declarations() {
        let read: Vec<_> =
            declarations("Color: red; font-size:20px !important;;x; a : b ").collect();
        assert_eq!(
            read,
            [
                ("color".to_string(), "red"),
                ("font-size".to_string(), "20px"),
                ("a".to_string(), "b")
            ]
        );
    }
}
