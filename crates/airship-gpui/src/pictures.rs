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
/// What the addresses of lost pictures may take. An inline picture is its own address.
const MOST_LOST_BYTES: usize = 4 * 1024 * 1024;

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

    /// Forgets what was wanted longest ago, until the pictures take no more than `most` bytes and
    /// the addresses of the lost ones no more than `most_lost`. The latest message keeps all of
    /// its own.
    fn trim(&mut self, most: usize, most_lost: usize) {
        let (mut pictures, mut lost) = (Vec::new(), Vec::new());
        for (url, known) in &self.known {
            let (group, bytes) = match known.load.peek() {
                Some(Loaded::Picture(image)) => (&mut pictures, image.bytes()),
                Some(Loaded::NotDrawable | Loaded::Lost(_)) => (&mut lost, 0),
                None => continue,
            };
            group.push((known.wanted_by, url.clone(), url.len() + bytes));
        }
        self.trim_group(pictures, most);
        self.trim_group(lost, most_lost);
    }

    fn trim_group(&mut self, mut group: Vec<(u64, String, usize)>, most: usize) {
        group.sort_unstable();
        let mut taken: usize = group.iter().map(|(.., bytes)| bytes).sum();
        for (wanted_by, url, bytes) in group {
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
        let loads = wanted.into_iter().map(|url| {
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
        });
        join_all(loads).shared()
    });
    let all_there = loads.clone();
    cx.spawn(async move |cx| {
        all_there.await;
        cx.update_global(|sdk: &mut Sdk, _| sdk.pictures.trim(MOST_BYTES, MOST_LOST_BYTES))
    })
    .detach();
    async move {
        for loaded in loads.await {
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
        let bytes = red.bytes() + "newest".len();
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
        pictures.trim(3 * bytes, MOST_LOST_BYTES);
        assert_eq!(left(&pictures), ["lost", "new", "newest", "old"]);
        pictures.trim(2 * bytes, MOST_LOST_BYTES);
        assert_eq!(left(&pictures), ["lost", "new", "newest"]);
        assert!(pictures.get("new").is_some());
        assert!(pictures.get("lost").is_none());
        pictures.trim(0, MOST_LOST_BYTES);
        assert_eq!(left(&pictures), ["lost", "newest"]);
    }

    /// The address of an inline picture is the whole picture.
    #[test]
    fn lost_pictures_with_long_addresses_are_forgotten_too() {
        let mut pictures = Pictures {
            messages: 3,
            ..Pictures::default()
        };
        for (letter, loaded, wanted_by) in [
            ("a", Loaded::Lost(String::new()), 1),
            ("b", Loaded::NotDrawable, 2),
            ("c", Loaded::Lost(String::new()), 3),
        ] {
            let url = letter.repeat(1000);
            pictures.known.insert(url, known(loaded, wanted_by));
        }
        let left = |pictures: &Pictures| {
            let mut letters: Vec<_> = pictures
                .known
                .keys()
                .map(|url| url[..1].to_owned())
                .collect();
            letters.sort();
            letters.concat()
        };
        pictures.trim(MOST_BYTES, 3000);
        assert_eq!(left(&pictures), "abc");
        pictures.trim(MOST_BYTES, 2999);
        assert_eq!(left(&pictures), "bc");
        pictures.trim(MOST_BYTES, 0);
        assert_eq!(left(&pictures), "c", "the latest message keeps its own");
    }
}
