//! The command line.

use std::path::PathBuf;

use url::{Host, Url};

pub const USAGE: &str = "\
usage: scene_shot (--scene FILE | --mock URL --flow FILE) --out DIR [options]

  --scene FILE        draw this scene file, without the SDK and without a server
  --mock URL          start the SDK against the mock server at URL, which is on this computer;
                      the flow triggers the scene
  --flow FILE         the steps to run (--scene alone: one shot \"open\" when the images are in)
  --out DIR           where the pictures, the trees and result.json go
  --viewport WxH      the size of the window in pixels at scale 1 (480x640)
  --background RGB    the colour behind the scene (#1f2329)
  --color-scheme NAME light or dark (light)
  --image-cache DIR   keep downloaded images here and use them again (--scene only)
  --styles-from FILE  with --mock: the scene file the mock serves, for the text styles in trees
  --hide-urls         write only the scheme of an address into result.json
  --uia-helper FILE   the script that reads the geometry (tools/scene-parity/uia_tree.ps1)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub source: Source,
    pub flow: Option<PathBuf>,
    pub out: PathBuf,
    pub viewport: Viewport,
    pub background: [u8; 3],
    pub color_scheme: Scheme,
    pub image_cache: Option<PathBuf>,
    pub styles_from: Option<PathBuf>,
    pub hide_urls: bool,
    pub uia_helper: Option<PathBuf>,
}

/// Where the scene comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A file, drawn directly.
    Scene(PathBuf),
    /// The mock server at this address, through the whole SDK.
    Mock(Url),
}

/// The size of the window and of every picture, in pixels at scale 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Viewport {
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Light,
    Dark,
}

impl Scheme {
    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

impl Args {
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut scene = None;
        let mut mock = None;
        let mut flow = None;
        let mut out = None;
        let mut viewport = Viewport { w: 480, h: 640 };
        let mut background = [0x1f, 0x23, 0x29];
        let mut color_scheme = Scheme::Light;
        let mut image_cache = None;
        let mut styles_from = None;
        let mut hide_urls = false;
        let mut uia_helper = None;

        let mut arguments = arguments.into_iter();
        while let Some(flag) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{flag} needs a value"))
            };
            match flag.as_str() {
                "--scene" => scene = Some(PathBuf::from(value()?)),
                "--mock" => mock = Some(mock_url(&value()?)?),
                "--flow" => flow = Some(PathBuf::from(value()?)),
                "--out" => out = Some(PathBuf::from(value()?)),
                "--viewport" => viewport = viewport_of(&value()?)?,
                "--background" => background = colour_of(&value()?)?,
                "--color-scheme" => color_scheme = scheme_of(&value()?)?,
                "--image-cache" => image_cache = Some(PathBuf::from(value()?)),
                "--styles-from" => styles_from = Some(PathBuf::from(value()?)),
                "--hide-urls" => hide_urls = true,
                "--uia-helper" => uia_helper = Some(PathBuf::from(value()?)),
                other => return Err(format!("{other} is not an option")),
            }
        }

        let source = match (scene, mock) {
            (Some(scene), None) => Source::Scene(scene),
            (None, Some(mock)) => Source::Mock(mock),
            (Some(_), Some(_)) => return Err("give --scene or --mock, not both".into()),
            (None, None) => return Err("give --scene FILE or --mock URL".into()),
        };
        match &source {
            Source::Scene(_) if styles_from.is_some() => {
                return Err(
                    "--styles-from goes with --mock; --scene reads the styles itself".into(),
                );
            }
            Source::Mock(_) if image_cache.is_some() => {
                return Err(
                    "--image-cache goes with --scene; with --mock the SDK loads images".into(),
                );
            }
            Source::Mock(_) if flow.is_none() => {
                return Err("--mock needs --flow FILE, which says what triggers the scene".into());
            }
            _ => {}
        }
        Ok(Self {
            source,
            flow,
            out: out.ok_or("--out DIR is needed")?,
            viewport,
            background,
            color_scheme,
            image_cache,
            styles_from,
            hide_urls,
            uia_helper,
        })
    }
}

/// The run sends the app key and the token of the flow to this address, so it has to be one
/// that does not leave the computer.
fn mock_url(text: &str) -> Result<Url, String> {
    let url = Url::parse(text)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or_else(|| {
            format!(
                "--mock {text} is not the address of a server, for example http://127.0.0.1:4010"
            )
        })?;
    let is_here = match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    };
    if is_here {
        Ok(url)
    } else {
        Err(format!(
            "--mock {text} is not a server on this computer. The run sends the app key and the \
             token of the flow there, so it takes localhost and loopback addresses only"
        ))
    }
}

fn viewport_of(text: &str) -> Result<Viewport, String> {
    let sides = text
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
    match sides {
        Some((w, h)) if w > 0 && h > 0 => Ok(Viewport { w, h }),
        _ => Err(format!(
            "--viewport {text} is not a size, for example 480x640"
        )),
    }
}

fn colour_of(text: &str) -> Result<[u8; 3], String> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let value = u32::from_str_radix(digits, 16).ok();
    match value {
        Some(value)
            if digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()) =>
        {
            let [_, red, green, blue] = value.to_be_bytes();
            Ok([red, green, blue])
        }
        _ => Err(format!(
            "--background {text} is not a colour, for example #1f2329"
        )),
    }
}

fn scheme_of(text: &str) -> Result<Scheme, String> {
    match text {
        "light" => Ok(Scheme::Light),
        "dark" => Ok(Scheme::Dark),
        _ => Err(format!("--color-scheme {text} is neither light nor dark")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Args, String> {
        Args::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn a_scene_file_and_an_output_directory_are_enough() {
        let args = parse(&["--scene", "modal.json", "--out", "runs/modal"]).unwrap();

        assert_eq!(args.source, Source::Scene("modal.json".into()));
        assert_eq!(args.out, PathBuf::from("runs/modal"));
        assert_eq!(args.viewport, Viewport { w: 480, h: 640 });
        assert_eq!(args.background, [0x1f, 0x23, 0x29]);
        assert_eq!(args.color_scheme, Scheme::Light);
        assert!(!args.hide_urls);
        assert_eq!(args.flow, None);
    }

    #[test]
    fn the_window_can_be_given_another_size_colour_and_scheme() {
        let args = parse(&[
            "--scene",
            "a.json",
            "--out",
            "o",
            "--viewport",
            "360x500",
            "--background",
            "#FFffff",
            "--color-scheme",
            "dark",
            "--hide-urls",
        ])
        .unwrap();

        assert_eq!(args.viewport, Viewport { w: 360, h: 500 });
        assert_eq!(args.background, [255, 255, 255]);
        assert_eq!(args.color_scheme, Scheme::Dark);
        assert!(args.hide_urls);
    }

    #[test]
    fn a_mock_run_needs_a_flow() {
        let error = parse(&["--mock", "http://127.0.0.1:4010", "--out", "o"]).unwrap_err();
        assert!(error.contains("--flow"), "{error}");

        let args = parse(&[
            "--mock",
            "http://127.0.0.1:4010",
            "--flow",
            "f.json",
            "--out",
            "o",
        ])
        .unwrap();
        let Source::Mock(url) = args.source else {
            panic!("not a mock run");
        };
        assert_eq!(url.as_str(), "http://127.0.0.1:4010/");
        assert_eq!(args.flow, Some("f.json".into()));
    }

    #[test]
    fn a_mock_server_elsewhere_than_on_this_computer_is_refused() {
        for address in [
            "https://example.com",
            "http://192.168.1.20:4010",
            "http://10.0.0.1",
        ] {
            let error = parse(&["--mock", address, "--flow", "f", "--out", "o"]).unwrap_err();
            assert!(error.contains("this computer"), "{address} gave {error}");
        }
        for address in [
            "http://127.0.0.1:4010",
            "http://localhost:4010",
            "http://[::1]:4010",
        ] {
            let args = parse(&["--mock", address, "--flow", "f", "--out", "o"]);
            assert!(args.is_ok(), "{address} gave {args:?}");
        }
    }

    #[test]
    fn one_source_is_needed_and_two_are_refused() {
        let error = parse(&["--out", "o"]).unwrap_err();
        assert!(
            error.contains("--scene") && error.contains("--mock"),
            "{error}"
        );

        let both = [
            "--scene",
            "a.json",
            "--mock",
            "http://127.0.0.1:1",
            "--flow",
            "f",
            "--out",
            "o",
        ];
        let error = parse(&both).unwrap_err();
        assert!(error.contains("not both"), "{error}");
    }

    #[test]
    fn what_cannot_be_read_is_named() {
        for (arguments, word) in [
            (
                vec!["--scene", "a", "--out", "o", "--viewport", "480"],
                "480",
            ),
            (
                vec!["--scene", "a", "--out", "o", "--viewport", "0x640"],
                "0x640",
            ),
            (
                vec!["--scene", "a", "--out", "o", "--background", "blue"],
                "blue",
            ),
            (
                vec!["--scene", "a", "--out", "o", "--color-scheme", "sepia"],
                "sepia",
            ),
            (vec!["--scene", "a", "--out", "o", "--fast"], "--fast"),
            (vec!["--scene", "a", "--out"], "--out"),
            (vec!["--scene", "a"], "--out"),
            (
                vec!["--mock", "localhost", "--flow", "f", "--out", "o"],
                "localhost",
            ),
        ] {
            let error = parse(&arguments).unwrap_err();
            assert!(error.contains(word), "{arguments:?} gave {error}");
        }
    }

    #[test]
    fn options_of_the_other_source_are_refused() {
        let cache = [
            "--mock",
            "http://127.0.0.1:1",
            "--flow",
            "f",
            "--out",
            "o",
            "--image-cache",
            "c",
        ];
        let error = parse(&cache).unwrap_err();
        assert!(error.contains("--image-cache"), "{error}");

        let styles = ["--scene", "a", "--out", "o", "--styles-from", "a"];
        let error = parse(&styles).unwrap_err();
        assert!(error.contains("--styles-from"), "{error}");
    }
}
