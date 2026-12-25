//! Loads the pictures of a message before it shows, as the web SDK does.

use std::{collections::HashMap, future::Future};

use airship::{Error, Result, layout::model::AirshipLayout};
use airship_ui::{ImageError, ImageLoader, LoadedImage};
use futures::{
    FutureExt,
    future::{BoxFuture, Shared, join_all},
};
use gpui::{App, BorrowAppContext};

use crate::{scene, sdk::Sdk};

/// What the pictures of earlier messages may take in memory.
const MOST_BYTES: usize = 64 * 1024 * 1024;

/// The pictures of messages, by address. Each is asked for once: one that several messages
/// share, and one that cannot be loaded, which the web SDK does not try again in a page either.
#[derive(Default)]
pub(crate) struct Pictures {
    known: HashMap<String, Known>,
    messages: u64,
}

struct Known {
    load: Shared<BoxFuture<'static, Loaded>>,
    /// The number of the latest message that wants it.
    wanted_by: u64,
}

#[derive(Clone)]
enum Loaded {
    Picture(LoadedImage),
    /// The web SDK would show the message, so it comes without this picture.
    NotDrawable,
    Lost(String),
}

impl Pictures {
    pub fn get(&self, url: &str) -> Option<LoadedImage> {
        match self.known.get(url)?.load.peek()? {
            Loaded::Picture(image) => Some(image.clone()),
            Loaded::NotDrawable | Loaded::Lost(_) => None,
        }
    }

    /// Forgets what was wanted longest ago, until the rest takes no more than `most` bytes.
    /// The latest message keeps all of its pictures.
    fn trim(&mut self, most: usize) {
        let mut pictures: Vec<_> = self
            .known
            .iter()
            .filter_map(|(url, known)| match known.load.peek()? {
                Loaded::Picture(image) => Some((known.wanted_by, url.clone(), image.bytes())),
                Loaded::NotDrawable | Loaded::Lost(_) => None,
            })
            .collect();
        pictures.sort_unstable();
        let mut taken: usize = pictures.iter().map(|(.., bytes)| bytes).sum();
        for (wanted_by, url, bytes) in pictures {
            if taken <= most || wanted_by == self.messages {
                return;
            }
            self.known.remove(&url);
            taken -= bytes;
        }
    }
}

/// Starts to load the pictures that `layout` opens with. The answer is an error if one of them
/// cannot be loaded.
pub(crate) fn load(
    layout: &AirshipLayout,
    cx: &mut App,
) -> impl Future<Output = Result<()>> + Send + use<> {
    let environment = layout.environment(scene::next_environment(cx));
    let wanted = layout.pictures(&environment);
    let executor = cx.background_executor().clone();
    let loads = cx.update_global(|sdk: &mut Sdk, _| {
        let (pictures, loader) = (&mut sdk.pictures, &sdk.images);
        pictures.messages += 1;
        let message = pictures.messages;
        let loads: Vec<_> = wanted
            .into_iter()
            .map(|url| {
                let known = pictures.known.entry(url.to_owned());
                let known = known.or_insert_with(|| Known {
                    load: executor
                        .spawn(fetch(url.to_owned(), loader))
                        .boxed()
                        .shared(),
                    wanted_by: message,
                });
                known.wanted_by = message;
                known.load.clone()
            })
            .collect();
        pictures.trim(MOST_BYTES);
        loads
    });
    async move {
        for loaded in join_all(loads).await {
            if let Loaded::Lost(reason) = loaded {
                return Err(Error::Network(reason));
            }
        }
        Ok(())
    }
}

fn fetch(url: String, loader: &ImageLoader) -> impl Future<Output = Loaded> + Send + use<> {
    let bytes = loader(url.clone());
    async move {
        let image = match bytes.await {
            Ok(bytes) => LoadedImage::decode(bytes).map_err(|error| (error.to_string(), error)),
            Err(error) => return lost(&url, format!("{error:#}")),
        };
        match image {
            Ok(image) => Loaded::Picture(image),
            Err((reason, ImageError::NotAnImage)) => lost(&url, reason),
            Err((reason, ImageError::NotDrawable(_))) => {
                tracing::warn!(
                    url = short(&url),
                    reason,
                    "a message shows without a picture"
                );
                Loaded::NotDrawable
            }
        }
    }
}

fn lost(url: &str, reason: String) -> Loaded {
    let url = short(url);
    tracing::warn!(
        url,
        reason,
        "a message does not show, because a picture is lost"
    );
    Loaded::Lost(format!("{url}: {reason}"))
}

/// Enough of an address to recognize it. A `data:` URL holds the whole picture.
fn short(url: &str) -> &str {
    let end = url.char_indices().nth(200).map_or(url.len(), |(at, _)| at);
    &url[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(loaded: Loaded, wanted_by: u64) -> Known {
        let load = async { loaded }.boxed().shared();
        load.clone().now_or_never();
        Known { load, wanted_by }
    }

    #[test]
    fn old_pictures_make_room_and_lost_ones_stay_known() {
        let red = include_bytes!("../../airship-ui/tests/fixtures/red.png");
        let red = LoadedImage::decode(red.to_vec()).unwrap();
        let bytes = red.bytes();
        let mut pictures = Pictures {
            messages: 4,
            ..Pictures::default()
        };
        for (url, loaded, wanted_by) in [
            ("lost", Loaded::Lost(String::new()), 1),
            ("old", Loaded::Picture(red.clone()), 2),
            ("new", Loaded::Picture(red.clone()), 3),
            ("newest", Loaded::Picture(red), 4),
        ] {
            pictures.known.insert(url.into(), known(loaded, wanted_by));
        }
        let left = |pictures: &Pictures| {
            let mut urls: Vec<_> = pictures.known.keys().cloned().collect();
            urls.sort();
            urls
        };
        pictures.trim(3 * bytes);
        assert_eq!(left(&pictures), ["lost", "new", "newest", "old"]);
        pictures.trim(2 * bytes);
        assert_eq!(left(&pictures), ["lost", "new", "newest"]);
        assert!(pictures.get("new").is_some());
        assert!(pictures.get("lost").is_none());
        pictures.trim(0);
        assert_eq!(left(&pictures), ["lost", "newest"]);
    }
}
