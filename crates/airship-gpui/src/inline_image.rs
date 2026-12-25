//! Pictures that a layout carries itself, in a `data:` address. The example `scene_shot` includes
//! this file.

use airship_core::{Error, Result};
use data_url::DataUrl;

/// The file inside a `data:` address, `None` for any other address.
pub(crate) fn inline_image(url: &str) -> Option<Result<Vec<u8>>> {
    let inline = DataUrl::process(url).ok()?;
    let refused = |why: &str| Error::InvalidValue(format!("an image inside a layout {why}"));
    let Ok((file, _)) = inline.decode_to_vec() else {
        return Some(Err(refused("is damaged")));
    };
    // A browser looks into the file for every other kind of picture, whatever its type says.
    if is_markup(&file) && !inline.mime_type().matches("image", "svg+xml") {
        return Some(Err(refused("is an SVG of another type than image/svg+xml")));
    }
    Some(Ok(file))
}

fn is_markup(file: &[u8]) -> bool {
    let file = file.strip_prefix(b"\xef\xbb\xbf").unwrap_or(file);
    file.trim_ascii_start().starts_with(b"<")
}

#[cfg(test)]
mod tests {
    use airship_ui::LoadedImage;
    use base64::{Engine, engine::general_purpose::STANDARD};

    use super::*;

    #[test]
    fn an_inline_picture_shows_where_a_browser_shows_it() {
        let png = STANDARD.encode(include_bytes!("../../airship-ui/tests/fixtures/red.png"));
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'></svg>";
        let svg_code = STANDARD.encode(svg);
        let text = STANDARD.encode("a line of text");
        let escaped = png
            .replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D");
        let cases = [
            (format!("data:image/png;base64,{png}"), true),
            (format!("DATA:image/png;base64,{png}"), true),
            (format!(" data:image/png;base64,{png}"), true),
            (format!("data:image/png;base64,{escaped}"), true),
            (
                format!("data:image/png;base64,{}", png.trim_end_matches('=')),
                true,
            ),
            (format!("data:image/jpeg;base64,{png}"), true),
            (format!("data:text/html;base64,{png}"), true),
            (format!("data:video/mp4;base64,{png}"), true),
            (format!("data:application/octet-stream;base64,{png}"), true),
            (format!("data:;base64,{png}"), true),
            (format!("data:image/svg+xml;base64,{svg_code}"), true),
            (format!("data:image/svg+xml,{svg}"), true),
            (format!("data:image/svg+xml;utf8,{svg}"), true),
            (format!("data:text/plain,{svg}"), false),
            (format!("data:application/xml,{svg}"), false),
            (format!("data:text/plain, {svg}"), false),
            (format!("data:image/png;base64,{text}"), false),
            ("data:image/png;base64,*".into(), false),
        ];
        for (url, shows) in cases {
            let file = inline_image(&url).expect(&url);
            let drawn = file.is_ok_and(|file| LoadedImage::decode(file).is_ok());
            assert_eq!(drawn, shows, "{url}");
        }
        assert!(inline_image("https://images.example/a.png").is_none());
    }
}
