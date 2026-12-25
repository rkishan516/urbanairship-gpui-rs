//! Pictures from disk that stand for the addresses in a scene.

use std::path::PathBuf;

use url::Url;

/// One `--picture`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub url: Url,
    pub file: PathBuf,
}

impl Picture {
    /// Splits `URL=FILE` at the last `=`, because an address may hold one.
    pub fn parse(text: &str) -> Option<Self> {
        let (url, file) = text.rsplit_once('=')?;
        let url = address(url)?;
        let is_picture = matches!(url.scheme(), "http" | "https") && !file.is_empty();
        is_picture.then(|| Self {
            url,
            file: file.into(),
        })
    }
}

/// What a server gets to see of an address: all but its fragment.
pub fn address(text: &str) -> Option<Url> {
    let mut url = Url::parse(text).ok()?;
    url.set_fragment(None);
    Some(url)
}

/// The pictures of a run, read before it starts.
#[derive(Default)]
pub struct Pictures(Vec<(Url, Vec<u8>)>);

impl Pictures {
    /// Refuses a file that a browser would show as a broken picture.
    pub fn read(pictures: &[Picture]) -> Result<Self, String> {
        let read = |picture: &Picture| {
            let file = picture.file.display();
            let bytes = std::fs::read(&picture.file)
                .map_err(|error| format!("{file} cannot be read: {error}"))?;
            if !is_picture(&bytes) {
                return Err(format!("{file} is no PNG, JPEG, GIF or WebP picture"));
            }
            Ok((picture.url.clone(), bytes))
        };
        pictures
            .iter()
            .map(read)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, url: &str) -> Option<&[u8]> {
        let url = address(url)?;
        let (_, bytes) = self.0.iter().find(|(given, _)| *given == url)?;
        Some(bytes)
    }
}

fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_may_hold_an_equals_sign_and_a_file_may_not() {
        let picture = Picture::parse("https://Pictures.example/a?b=c#top=C:/d e.png").unwrap();

        assert_eq!(picture.url.as_str(), "https://pictures.example/a?b=c");
        assert_eq!(picture.file, PathBuf::from("C:/d e.png"));
        for wrong in [
            "a.png",
            "=a.png",
            "https://pictures.example/a",
            "https://pictures.example/a=",
            "data:image/png=a.png",
        ] {
            assert_eq!(Picture::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_a_picture_is_read_and_only_its_own_address_gets_it() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.png");
        let given = [Picture {
            url: "https://pictures.example/a".parse().unwrap(),
            file: file.clone(),
        }];

        assert!(Pictures::read(&given).err().unwrap().contains("a.png"));
        std::fs::write(&file, "not found").unwrap();
        assert!(Pictures::read(&given).err().unwrap().contains("no PNG"));

        std::fs::write(&file, b"GIF89a and more").unwrap();
        let pictures = Pictures::read(&given).unwrap();
        for own in [
            "https://pictures.example/a",
            "https://pictures.example/a#top",
        ] {
            assert_eq!(pictures.get(own), Some(&b"GIF89a and more"[..]), "{own}");
        }
        for other in [
            "https://pictures.example/a?b",
            "http://pictures.example/a",
            "a",
        ] {
            assert_eq!(pictures.get(other), None, "{other}");
        }
    }
}
