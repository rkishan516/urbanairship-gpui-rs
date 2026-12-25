use std::time::{Duration, Instant};

use super::{
    super::frames::tests::{animated_webp, gif_with_large_frames, still_webp},
    *,
};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/red.png");

fn svg(content: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="8" height="4">{content}</svg>"#
    )
}

/// The colours of the first frame, blue first.
fn pixels(file: String) -> gpui::Result<Vec<[u8; 4]>> {
    let copies = decode(file.into_bytes())?.copies;
    let bytes = copies.largest().as_bytes(0).unwrap_or_default();
    Ok(bytes.as_chunks::<4>().0.to_vec())
}

fn shows_something(file: String) -> bool {
    pixels(file).is_ok_and(|pixels| pixels.iter().any(|pixel| pixel[3] > 0))
}

/// The file is refused, and soon.
#[track_caller]
fn assert_refused(content: &str) {
    let start = Instant::now();
    let result = pixels(svg(content));
    let took = start.elapsed();
    assert!(result.is_err(), "drawn in {took:?}");
    // Far below what drawing these would take, which is minutes at least.
    assert!(took < Duration::from_secs(20), "took {took:?}");
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let byte = |ix: usize| u32::from(three.get(ix).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for ix in 0..4 {
            let letter = char::from(LETTERS[(bits >> (18 - 6 * ix) & 63) as usize]);
            text.push(if ix <= three.len() { letter } else { '=' });
        }
    }
    text
}

fn data_url(kind: &str, bytes: &[u8]) -> String {
    format!("data:{kind};base64,{}", base64(bytes))
}

#[test]
fn a_file_outside_is_never_read() {
    let red = std::fs::read(FIXTURE).unwrap();
    let image = |href: &str| svg(&format!(r#"<image {href} width="8" height="4"/>"#));
    let embedded = data_url("image/png", &red);
    assert!(shows_something(image(&format!(r#"href="{embedded}""#))));

    let path = FIXTURE.replace('\\', "/");
    assert!(std::fs::exists(&path).unwrap());
    let encoded: String = path.bytes().map(|it| format!("&#{it};")).collect();
    for path in [&path, FIXTURE, &encoded, &format!("file:///{path}")] {
        for attribute in ["href", "xlink:href"] {
            let file = image(&format!(r#"{attribute}="{path}""#));
            assert!(!shows_something(file), "{attribute}={path}");
        }
        for (name, content) in [
            (
                "feImage",
                format!(
                    r#"<filter id="f"><feImage href="{path}"/></filter><rect filter="url(#f)" width="8" height="4"/>"#
                ),
            ),
            (
                "CSS",
                format!(
                    r#"<style>image {{ href: "{path}"; href: {path} }}</style><image width="8" height="4"/>"#
                ),
            ),
            (
                "another prefix",
                format!(
                    r#"<image xmlns:x="http://www.w3.org/1999/xlink" x:href="{path}" width="8" height="4"/>"#
                ),
            ),
            (
                "a pattern",
                format!(
                    r#"<pattern id="p" width="1" height="1"><image href="{path}" width="8" height="4"/></pattern><rect fill="url(#p)" width="8" height="4"/>"#
                ),
            ),
        ] {
            assert!(!shows_something(svg(&content)), "{name} with {path}");
        }
        let inner = image(&format!(r#"href="{path}""#));
        for kind in ["image/svg+xml", "image/png", "text/plain"] {
            let url = data_url(kind, inner.as_bytes());
            assert!(
                !shows_something(image(&format!(r#"href="{url}""#))),
                "{kind}"
            );
        }
    }
    let entity = format!(
        r#"<!DOCTYPE svg [<!ENTITY file "{path}">]>{}"#,
        image(r#"href="&file;""#)
    );
    assert!(!shows_something(entity));
    let outside = format!(
        r#"<!DOCTYPE svg [<!ENTITY file SYSTEM "file:///{path}">]>{}"#,
        svg("<text>&file;</text>")
    );
    assert!(!shows_something(outside));
}

#[test]
fn a_picture_is_drawn_with_twice_its_pixels() {
    let file = r##"
        <!DOCTYPE svg [<!ENTITY ns_svg "http://www.w3.org/2000/svg">]>
        <svg xmlns="&ns_svg;" viewBox="0 0 100 50" width="200" height="100">
            <style>.half { fill: url(#fade) } .cut { clip-path: url(#circle) }</style>
            <linearGradient id="stops"><stop stop-color="red"/><stop offset="1" stop-color="red"/></linearGradient>
            <linearGradient id="fade" href="#stops"/>
            <defs><circle id="shape" cx="25" cy="25" r="20"/></defs>
            <clipPath id="circle"><use href="#shape"/></clipPath>
            <g class="cut"><rect class="half" width="100" height="50" opacity="0.5"/></g>
        </svg>"##;
    let decoded = decode(file.trim().as_bytes().to_vec()).unwrap();
    assert_eq!(decoded.natural_size, size(px(200.), px(100.)));
    let picture = decoded.copies.largest();
    let pixels = picture.as_bytes(0).unwrap().as_chunks::<4>().0;
    assert_eq!(pixels.len(), 400 * 200);
    let at = |x: usize, y: usize| pixels[y * 400 + x];
    assert_eq!(at(2, 2), [0; 4], "outside the circle");
    assert_eq!(at(100, 100)[..3], [0, 0, 255], "red, with blue first");
    assert!(at(300, 100) == [0; 4]);
}

#[test]
fn a_large_picture_is_drawn_smaller() {
    for (width, height) in [(8192, 8192), (100_000, 10), (30_000, 30_000)] {
        let file = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><rect width="100%" height="100%"/></svg>"#
        );
        let decoded = decode(file.into_bytes()).unwrap();
        let natural = decoded.natural_size;
        assert_eq!(natural, size(px(width as f32), px(height as f32)));
        let bytes = decoded.copies.largest().as_bytes(0).unwrap();
        assert!(bytes.len() as u64 <= MAX_DECODED_BYTES);
        assert!(bytes.len() as f64 >= 4. * 8192. * f64::from(natural.height.min(px(1.))));
        assert!(bytes.iter().skip(3).step_by(4).any(|alpha| *alpha > 0));
    }
}

#[test]
fn embedded_images_share_the_limit() {
    let image = |side: u32, count: usize| {
        let mut png = Vec::new();
        image::GrayImage::from_pixel(side, side, image::Luma([200]))
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let url = data_url("image/png", &png);
        svg(&format!(r#"<image href="{url}" width="8" height="4"/>"#).repeat(count))
    };
    assert!(shows_something(image(500, 2)));
    assert!(!shows_something(image(6000, 1)));
}

#[test]
fn an_embedded_image_that_is_larger_than_it_says_is_left_out() {
    let image = |kind: &str, bytes: &[u8]| {
        let url = data_url(kind, bytes);
        svg(&format!(
            r##"<defs><image id="i" href="{url}" width="8" height="4"/></defs>{}"##,
            r##"<use href="#i"/>"##.repeat(500)
        ))
    };
    assert!(shows_something(image("image/webp", &still_webp(8, 8))));
    assert!(shows_something(image(
        "image/webp",
        &animated_webp(8, &[8, 100])
    )));
    let start = Instant::now();
    let large = [
        ("image/gif", gif_with_large_frames(1)),
        ("image/webp", still_webp(8, 4000)),
        ("image/webp", animated_webp(8, &[4000])),
    ];
    for (kind, bytes) in large {
        assert!(!shows_something(image(kind, &bytes)), "{kind}");
    }
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "took {took:?}");
}

#[test]
fn copies_of_copies_are_refused() {
    let levels = |line: &dyn Fn(usize) -> String| (1..12).map(line).collect::<String>();
    let ten = |it: &str| it.repeat(10);

    let uses = levels(&|ix| {
        let copies = ten(&format!(r##"<use href="#a{}"/>"##, ix - 1));
        format!(r#"<g id="a{ix}">{copies}</g>"#)
    });
    assert_refused(&format!(r#"<rect id="a0" width="1" height="1"/>{uses}"#));

    let markers = levels(&|ix| {
        let last = ix - 1;
        format!(
            r#"<marker id="a{ix}"><path style="marker: url( '#a{last}' )" d="M0 0L1 1L2 2L3 3L4 4L5 5"/></marker>"#
        )
    });
    let path = r#"<path marker-mid="url(#a11)" d="M0 0L1 1L2 2L3 3L4 4L5 5"/>"#;
    assert_refused(&format!(
        r#"<marker id="a0"><rect width="1" height="1"/></marker>{markers}{path}"#
    ));

    let patterns = levels(&|ix| {
        let last = ix - 1;
        let shapes = ten(r#"<rect width="1" height="1"/>"#);
        format!(
            r#"<style>.p{ix} {{ fill: url(#a{last}) }}</style><pattern id="a{ix}" width="1" height="1"><g class="p{ix}">{shapes}</g></pattern>"#
        )
    });
    assert_refused(&format!(
        r#"<pattern id="a0" width="1" height="1"/>{patterns}<rect fill="url(#a11)" width="1" height="1"/>"#
    ));

    // The paint comes from around the element that is copied.
    let inherited = levels(&|ix| {
        let last = ix - 1;
        let shapes = ten(&format!(r##"<use href="#s{last}"/>"##));
        format!(
            r#"<g fill="url(#a{last})"><g id="s{ix}">{}</g></g><pattern id="a{ix}" width="1" height="1">{shapes}</pattern>"#,
            ten(r#"<rect width="1" height="1"/>"#)
        )
    });
    assert_refused(&format!(
        r#"<rect id="s0"/><pattern id="a0" width="1" height="1"/>{inherited}<rect fill="url(#a11)"/>"#
    ));
}

#[test]
fn copies_that_only_css_asks_for_are_refused() {
    let shapes = |count| r#"<rect class="a" width="1" height="1"/>"#.repeat(count);
    let css = |rule: &str| format!("<style>#top .a {{ {rule} }}</style>");
    let tile = shapes(3000).replace("class", "id");
    let paint = format!(r#"<pattern id="p" width="1" height="1">{tile}</pattern>"#);
    assert_refused(&format!(
        r#"<g id="top">{}{paint}{}</g>"#,
        css("fill: url(#p)"),
        shapes(1000)
    ));
    let steps = "<feFlood/>".repeat(3000);
    assert_refused(&format!(
        r#"<g id="top">{}<filter id="p">{steps}</filter>{}</g>"#,
        css("filter: url(#p)"),
        shapes(1000)
    ));
    let line = "L1 1L2 2".repeat(1000);
    assert_refused(&format!(
        r#"<g id="top">{}<marker id="p">{tile}</marker><path class="a" d="M0 0{line}"/></g>"#,
        css("marker: url(#p)"),
    ));
}

/// `usvg` makes as many curves of an arc as its size asks for.
#[test]
fn arcs_of_endless_length_are_refused() {
    assert_refused(r#"<path d="M0 0A1e60 1e60 0 1 1 1e60 1"/>"#);
    assert_refused(r#"<path d="M0 0l0 1e40a1 1e-5 0 1 1 1e40 0"/>"#);
    let many = |shape: &str| shape.repeat(20);
    assert_refused(&many(r#"<circle r="1e38"/>"#));
    assert_refused(&many(r#"<rect rx="1e36in" width="1e38" height="1e38"/>"#));
    let circles = many(r#"<circle r="50%"/>"#);
    let view = r#"width="1e38" height="1e38""#;
    assert_refused(&format!("<svg {view}>{circles}</svg>"));
    let circles = many(r#"<circle r="1em"/>"#);
    let larger = r#"<g style="font-size: 2em">"#.repeat(120);
    let closed = "</g>".repeat(120);
    assert_refused(&format!("{larger}{circles}{closed}"));

    // Exports have numbers that are almost zero, and charts have many arcs.
    let slice = r#"<path d="M0,-100A100,100,0,0,1,6.12e-15,-100L0,0Z"/>"#;
    let dots = r#"<circle r="40%"/><rect rx=".2em" width="1" height="1"/>"#;
    assert!(shows_something(svg(&format!(
        r#"<g font-size="1.2em">{}{}</g>"#,
        slice.repeat(2000),
        dots.repeat(2000)
    ))));
    let texts = ["medium", "inherit", "1rem", "small"]
        .map(|size| format!(r#"<text font-size="{size}">a</text>"#).repeat(25));
    let boxes = r#"<rect rx="50%" width="1" height="1"/>"#.repeat(40);
    assert!(shows_something(svg(&format!("{}{boxes}", texts.concat()))));
}

#[test]
fn what_never_ends_is_refused() {
    assert_refused(r##"<g id="a"><use href="#a"/></g>"##);
    let open = "<g>".repeat(5000);
    let close = "</g>".repeat(5000);
    assert_refused(&format!("{open}{close}"));

    let entities = |count: usize, content: &str| {
        let long = "x".repeat(10_000);
        let more = "&long;".repeat(count);
        pixels(format!(
            r#"<!DOCTYPE svg [<!ENTITY long "{long}">]>{}"#,
            svg(&format!("<desc>{more}</desc>{content}"))
        ))
    };
    assert!(entities(10, "").is_ok());
    assert!(entities(100_000, "").is_err());

    let rules = |count| "g g g g g { fill: red }".repeat(count);
    let many = "<g/>".repeat(20_000);
    assert_refused(&format!("<style>{}</style>{many}", rules(2000)));
    // The parser alone would take hours for these.
    assert_refused(&format!("<style>{}</style>", rules(300_000)));
    assert_refused(&format!(r#"<g style="{}"/>"#, "a:1;".repeat(1_000_000)));
}

#[test]
fn a_document_type_that_takes_long_is_refused() {
    let typed = |declarations: &str, content: &str| {
        let start = Instant::now();
        let file = format!("<!DOCTYPE svg [{declarations}]>{}", svg(content));
        let result = pixels(file);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(20), "took {took:?}");
        result
    };
    let few = r##"<!-- " --><?a "?><!ENTITY red "#f00"><!ELEMENT a ANY>"##;
    assert!(typed(few, r#"<rect fill="&red;" width="8" height="4"/>"#).is_ok());

    let many: String = (0..50_000)
        .map(|ix| format!(r#"<!ENTITY a{ix} "a">"#))
        .collect();
    let used = "&a49999;".repeat(50_000);
    let used = format!("<desc>{used}</desc>");
    assert!(typed(&many, "").is_ok());
    assert!(typed(&many, &used).is_err());
    // A comment is no place to hide them.
    for hidden in ["<!--> \" -->", "<!-- ]> -->", "<?a ]> ?>", "<!-- ' -->"] {
        assert!(
            typed(&format!("{hidden}{many}"), &used).is_err(),
            "{hidden}"
        );
    }
    let second = format!("<!DOCTYPE a [{many}]>");
    assert!(typed(&format!("<!-- {second} -->"), "").is_err());

    let attributes: String = (0..60_000).map(|ix| format!(r#" a{ix}="""#)).collect();
    assert_refused(&format!("<g{attributes}/>"));
    let names: String = (0..30_000)
        .map(|ix| format!(r#"<g xmlns:a{ix}="{ix}"/>"#))
        .collect();
    assert_refused(&names);
}

#[test]
fn a_file_from_a_drawing_program_is_drawn() {
    let shapes: String = (0..3000)
        .map(|ix| format!(r#"<path class="cls-{}" style="opacity:.9;stroke:#1a1a1a" d="M{ix}.25 0h1.5v2.25z"/>"#, ix % 300))
        .collect();
    let rules: String = (0..300)
        .map(|ix| format!(".cls-{ix}{{fill:#{ix:03};stroke-width:1.5px;}}"))
        .collect();
    let font = format!(
        "@font-face{{font-family:Hand;src:url(data:font/woff2;base64,{})}}",
        base64(&[0xa5; 400_000])
    );
    assert!(shows_something(svg(&format!(
        "<style>{font}{rules}</style>{shapes}"
    ))));
}

#[test]
fn a_reference_that_is_not_followed_is_no_loop() {
    let shape = r#"<rect class="a" width="8" height="4"/>"#;
    let animated = |element: &str| {
        format!(r##"<rect id="top" width="8" height="4"><{element} href="#top"/></rect>"##)
    };
    let link = format!(r##"<a id="top" xlink:href="#top">{shape}</a>"##);
    let moved = r##"<animateMotion><mpath href="#top"/></animateMotion>"##;
    for content in [
        format!(r#"<g id="top"><style>#top .a {{ fill: red }}</style>{shape}</g>"#),
        format!(r#"<g id="top"><desc>url(#top) and #top</desc>{shape}</g>"#),
        link,
        animated("animate"),
        animated("animateMotion"),
        animated("animateTransform"),
        animated("set"),
        format!(r#"<g id="top">{shape}{moved}</g>"#),
    ] {
        assert!(shows_something(svg(&content)), "{content}");
    }
    // As Mermaid writes them.
    let chart = r##"<svg id="chart" xmlns="http://www.w3.org/2000/svg" width="80" height="40"><style>#chart{font-family:arial;fill:#333;}#chart .node rect{fill:#ECECFF;stroke:#9370DB;}</style><g class="node"><rect width="60" height="30"/></g></svg>"##;
    assert!(shows_something(chart.to_owned()));
}

#[test]
fn a_chart_with_a_marker_on_every_point_is_drawn() {
    let dot = r#"<marker id="dot" viewBox="0 0 10 10" refX="5" refY="5"><circle cx="5" cy="5" r="5" fill="red"/></marker>"#;
    let points: String = (0..4000)
        .map(|ix| format!("{}.123,{}.456 ", ix % 100, ix * 7 % 100))
        .collect();
    let ends = r#"marker-start="url(#dot)" marker-mid="url(#dot)" marker-end="url(#dot)""#;
    for line in [
        format!(r#"<polyline points="{points}" {ends}/>"#),
        format!(r#"<path d="M{points}" style="marker: url(#dot)"/>"#),
    ] {
        assert!(shows_something(svg(&format!("{dot}{line}"))));
    }
}

/// A picture of 16 million pixels. `SIDES` in it stands for its size.
fn huge(content: &str) -> gpui::Result<Vec<[u8; 4]>> {
    let sides = r#"width="4000" height="4000""#;
    let file = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {sides}>{content}</svg>"#);
    pixels(file.replace("SIDES", sides))
}

#[test]
fn effects_on_a_huge_picture_are_drawn_with_fewer_pixels() {
    let blur = r#"<filter id="f"><feGaussianBlur stdDeviation="5"/></filter><rect filter="url(#f)" SIDES/>"#;
    assert!(huge(blur).is_ok());
}

#[test]
fn layers_of_a_huge_picture_are_drawn_with_fewer_pixels() {
    let layers = r#"<g opacity="0.5"><rect SIDES/>"#.repeat(150);
    let closed = "</g>".repeat(150);
    let smaller = huge(&format!("{layers}{closed}")).unwrap();
    assert!(smaller.len() < 1000 * 1000);
}

#[test]
fn effects_that_take_too_much_are_refused() {
    let many = r#"<feMorphology operator="dilate" radius="2000"/>"#.repeat(20);
    let filter = format!(r#"<filter id="f">{many}</filter><rect filter="url(#f)" SIDES/>"#);
    assert!(huge(&filter).is_err());
    let tile = r#"<pattern id="p" patternUnits="userSpaceOnUse" width="1000000" height="1000000"><rect SIDES/></pattern><rect fill="url(#p)" SIDES/>"#;
    assert!(huge(tile).is_err());
    let dashes = r#"<path fill="none" stroke="red" stroke-width="4000" stroke-dasharray="0.01" d="M0 0L4000 4000"/>"#;
    assert!(huge(&dashes.repeat(100)).is_err());
}

#[test]
fn a_broken_file_is_an_error() {
    for file in ["<svg", "\u{1f}\u{8b}<svg", "<html><svg/></html>"] {
        assert!(decode(file.as_bytes().to_vec()).is_err(), "{file}");
    }
    let endless = svg("").replace(r#"width="8""#, r#"width="1e30""#);
    assert!(decode(endless.into_bytes()).is_err());
}
