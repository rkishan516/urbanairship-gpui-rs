//! The requests of a run: which are under way, and which left for somewhere else than the mock
//! server.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use airship_core::{Error, HttpRequest, HttpResponse, Method, Result, Runtime, Transport};
use airship_gpui::ui::ImageLoader;
use async_trait::async_trait;
use futures::FutureExt;
use url::Url;

use crate::{inline_image::inline_image, pictures::Pictures, result::Fetched};

/// How long no request may have started for the run to count as idle.
const QUIET: Duration = Duration::from_millis(500);
const IMAGE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 5;

pub type Fetches = Arc<Mutex<Vec<Fetched>>>;

/// Counts the requests that are under way.
#[derive(Default)]
pub struct Activity {
    in_flight: AtomicUsize,
    last_start: Mutex<Option<Instant>>,
}

impl Activity {
    /// No request in flight, and none started for half a second.
    pub fn is_idle(&self) -> bool {
        let last_start = *self
            .last_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.in_flight.load(Ordering::SeqCst) == 0
            && last_start.is_none_or(|start| start.elapsed() >= QUIET)
    }

    fn begin(self: &Arc<Self>) -> InFlight {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        *self
            .last_start
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        InFlight(self.clone())
    }
}

/// One request under way. A request that is dropped half way ends here too.
struct InFlight(Arc<Activity>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Sends requests on, counts them, and writes down those that do not go to the mock server. An
/// address with a picture from disk is answered here. With a mock server nothing goes elsewhere,
/// a redirect neither.
pub struct Watched {
    pub inner: Arc<dyn Transport>,
    pub activity: Arc<Activity>,
    pub log: Fetches,
    /// The address of the mock server, which keeps its own record. No other server is asked then.
    pub mock: Option<Url>,
    pub pictures: Arc<Pictures>,
}

#[async_trait]
impl Transport for Watched {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        let _in_flight = self.activity.begin();
        let url = request.url.clone();
        let goes_to_the_mock = self.goes_to_the_mock(&url);
        let picture = self
            .pictures
            .get(&url)
            .filter(|_| request.method == Method::Get && !goes_to_the_mock);
        let from_file = picture.is_some();
        let response = match picture {
            Some(picture) => Ok(HttpResponse {
                status: 200,
                headers: Vec::new(),
                body: picture.to_vec(),
            }),
            None if self.mock.is_some() && !goes_to_the_mock => Err(Error::Network(format!(
                "blocked, because a run with --mock asks only the mock server: {url}"
            ))),
            None => self.inner.send(request).await,
        };
        if !goes_to_the_mock {
            let entry = match &response {
                Ok(response) => Fetched {
                    url,
                    ok: response.status < 400,
                    status: Some(response.status),
                    bytes: response.body.len(),
                    from_cache: false,
                    from_file,
                    error: None,
                },
                Err(error) => Fetched {
                    url,
                    ok: false,
                    status: None,
                    bytes: 0,
                    from_cache: false,
                    from_file,
                    error: Some(error.to_string()),
                },
            };
            push(&self.log, entry);
        }
        response
    }
}

impl Watched {
    fn goes_to_the_mock(&self, url: &str) -> bool {
        let (Some(mock), Ok(url)) = (&self.mock, Url::parse(url)) else {
            return false;
        };
        url.origin() == mock.origin()
    }
}

fn push(log: &Fetches, entry: Fetched) {
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(entry);
}

/// Loads the images of a scene file. With `cache`, an image that was loaded before comes from
/// that folder, so that a second run draws the same picture without the network. A run with
/// pictures from disk adds nothing to it, else a later run could take one of them for the image.
pub fn loader(
    runtime: Runtime,
    transport: Arc<dyn Transport>,
    cache: Option<PathBuf>,
    pictures: Arc<Pictures>,
    log: Fetches,
) -> ImageLoader {
    Arc::new(move |url: String| {
        if let Some(file) = inline_image(&url) {
            return async move { Ok(file?) }.boxed();
        }
        let (transport, pictures, log) = (transport.clone(), pictures.clone(), log.clone());
        let cache = cache.clone().filter(|_| pictures.get(&url).is_none());
        let image = runtime.run(async move {
            let Some(file) = cache.map(|folder| folder.join(file_name(&url))) else {
                return fetch(&*transport, &url).await;
            };
            if let Ok(bytes) = std::fs::read(&file) {
                push(
                    &log,
                    Fetched {
                        url,
                        ok: true,
                        status: None,
                        bytes: bytes.len(),
                        from_cache: true,
                        from_file: false,
                        error: None,
                    },
                );
                return Ok(bytes);
            }
            let bytes = fetch(&*transport, &url).await?;
            if pictures.is_empty() {
                keep(&file, &bytes);
            }
            Ok(bytes)
        });
        async move { Ok(image.await?) }.boxed()
    })
}

/// A cache that cannot be written costs a download the next time, nothing else.
fn keep(file: &Path, bytes: &[u8]) {
    let Some(folder) = file.parent() else {
        return;
    };
    // Written beside its place first, so that another run never reads half an image.
    let partial = file.with_extension(format!("{}.part", std::process::id()));
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&partial, bytes))
        .and_then(|()| std::fs::rename(&partial, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
}

fn file_name(url: &str) -> String {
    // FNV-1a, 64 bits.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}.bin")
}

async fn fetch(transport: &dyn Transport, url: &str) -> Result<Vec<u8>> {
    let invalid = |url: &str| Error::InvalidValue(format!("{url} is not the address of an image"));
    let mut url: Url = url.parse().map_err(|_| invalid(url))?;
    for _ in 0..=MAX_REDIRECTS {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid(url.as_str()));
        }
        let request = HttpRequest {
            method: Method::Get,
            url: url.to_string(),
            headers: Vec::new(),
            body: None,
            timeout: IMAGE_TIMEOUT,
        };
        let response = transport.send(request).await?;
        let is_redirect = matches!(response.status, 301 | 302 | 303 | 307 | 308);
        let next = response
            .header("location")
            .filter(|_| is_redirect)
            .and_then(|location| url.join(location).ok());
        match next {
            Some(next) => url = next,
            None => return Ok(response.into_success()?.body),
        }
    }
    Err(Error::Network(format!("too many redirects from {url}")))
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::pictures::Picture;

    /// Answers with what the test queued, and remembers what was asked.
    #[derive(Default)]
    struct Canned {
        answers: Mutex<VecDeque<Result<HttpResponse>>>,
        asked: Mutex<Vec<String>>,
    }

    impl Canned {
        fn with(answers: Vec<Result<HttpResponse>>) -> Arc<Self> {
            Arc::new(Self {
                answers: Mutex::new(answers.into()),
                asked: Mutex::default(),
            })
        }
    }

    #[async_trait]
    impl Transport for Canned {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
            self.asked.lock().unwrap().push(request.url);
            self.answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(Error::Network("nothing queued".into())))
        }
    }

    fn answer(status: u16, body: &[u8]) -> Result<HttpResponse> {
        Ok(HttpResponse {
            status,
            headers: Vec::new(),
            body: body.to_vec(),
        })
    }

    fn watched(inner: Arc<Canned>, mock: Option<&str>) -> (Arc<Watched>, Arc<Activity>, Fetches) {
        let activity = Arc::new(Activity::default());
        let log = Fetches::default();
        let watched = Arc::new(Watched {
            inner,
            activity: activity.clone(),
            log: log.clone(),
            mock: mock.map(|url| Url::parse(url).unwrap()),
            pictures: Arc::default(),
        });
        (watched, activity, log)
    }

    fn get(url: &str) -> HttpRequest {
        HttpRequest {
            method: Method::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout: IMAGE_TIMEOUT,
        }
    }

    #[test]
    fn a_run_is_idle_when_no_request_started_for_half_a_second() {
        let activity = Arc::new(Activity::default());
        assert!(activity.is_idle(), "nothing was ever asked");

        let request = activity.begin();
        assert!(!activity.is_idle(), "a request is under way");
        drop(request);
        assert!(!activity.is_idle(), "it has only just ended");

        *activity.last_start.lock().unwrap() = Instant::now().checked_sub(QUIET);
        assert!(activity.is_idle());
    }

    #[test]
    fn a_run_with_a_mock_server_asks_nobody_else() {
        let mock = "http://127.0.0.1:4010";
        let moved = Ok(HttpResponse {
            status: 302,
            headers: vec![("Location".into(), "https://images.example/new.png".into())],
            body: Vec::new(),
        });
        let canned = Canned::with(vec![answer(200, b"image"), moved, answer(200, b"image")]);
        let (transport, _activity, log) = watched(canned.clone(), Some(mock));

        let outcomes = futures::executor::block_on(Runtime::new().unwrap().run(async move {
            let mut outcomes = Vec::new();
            for url in [
                format!("{mock}/images/a.png"),
                format!("{mock}/images/moved.png"),
                "https://images.example/a.png".into(),
                "http://127.0.0.1:4011/a.png".into(),
            ] {
                outcomes.push(fetch(&*transport, &url).await.map_err(|it| it.to_string()));
            }
            let mut post = get("https://images.example/events");
            post.method = Method::Post;
            outcomes.push(match transport.send(post).await {
                Ok(response) => Ok(response.body),
                Err(error) => Err(error.to_string()),
            });
            Ok(outcomes)
        }))
        .unwrap();

        assert_eq!(outcomes[0].as_deref(), Ok(&b"image"[..]));
        for outcome in &outcomes[1..] {
            let error = outcome.as_ref().unwrap_err();
            assert!(error.contains("asks only the mock server"), "{error}");
        }
        assert_eq!(
            *canned.asked.lock().unwrap(),
            [
                format!("{mock}/images/a.png"),
                format!("{mock}/images/moved.png")
            ]
        );
        let log = log.lock().unwrap();
        let blocked: Vec<_> = log.iter().map(|it| (it.url.as_str(), it.ok)).collect();
        assert_eq!(
            blocked,
            [
                ("https://images.example/new.png", false),
                ("https://images.example/a.png", false),
                ("http://127.0.0.1:4011/a.png", false),
                ("https://images.example/events", false),
            ]
        );
    }

    #[test]
    fn requests_of_a_run_without_a_mock_server_are_written_down() {
        let canned = Canned::with(vec![
            answer(200, b"image"),
            answer(404, b"gone"),
            Err(Error::Network("no route".into())),
        ]);
        let (transport, _activity, log) = watched(canned, None);
        let runtime = Runtime::new().unwrap();

        futures::executor::block_on(runtime.run(async move {
            let _ = transport.send(get("https://images.example/a.png")).await;
            let _ = transport.send(get("https://images.example/b.png")).await;
            let _ = transport.send(get("https://images.example/c.png")).await;
            Ok(())
        }))
        .unwrap();

        let log = log.lock().unwrap();
        let seen: Vec<_> = log
            .iter()
            .map(|it| (it.url.as_str(), it.ok, it.status, it.bytes))
            .collect();
        assert_eq!(
            seen,
            [
                ("https://images.example/a.png", true, Some(200), 5),
                ("https://images.example/b.png", false, Some(404), 4),
                ("https://images.example/c.png", false, None, 0),
            ]
        );
        assert!(
            log[2]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("no route"))
        );
    }

    #[test]
    fn a_picture_from_disk_answers_a_get_of_its_own_address_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.gif");
        std::fs::write(&file, b"GIF89a").unwrap();
        let mock = "http://127.0.0.1:4010";
        let own = "https://images.example/a";
        let given = [own.to_owned(), format!("{mock}/a")].map(|url| Picture {
            url: url.parse().unwrap(),
            file: file.clone(),
        });
        let canned = Canned::with(vec![answer(404, b"gone")]);
        let (transport, _activity, log) = watched(canned.clone(), Some(mock));
        let transport = Watched {
            inner: canned.clone(),
            activity: transport.activity.clone(),
            log: log.clone(),
            mock: transport.mock.clone(),
            pictures: Arc::new(Pictures::read(&given).unwrap()),
        };

        let bodies = futures::executor::block_on(Runtime::new().unwrap().run(async move {
            let mut post = get(own);
            post.method = Method::Post;
            let mut bodies = Vec::new();
            for request in [
                get(own),
                post,
                get("https://images.example/b"),
                get(&format!("{mock}/a")),
            ] {
                bodies.push(transport.send(request).await.ok().map(|it| it.body));
            }
            Ok(bodies)
        }));

        let bodies = bodies.unwrap();
        let bodies: Vec<_> = bodies.iter().map(Option::as_deref).collect();
        assert_eq!(bodies, [Some(&b"GIF89a"[..]), None, None, Some(b"gone")]);
        assert_eq!(*canned.asked.lock().unwrap(), [format!("{mock}/a")]);
        let from_file: Vec<_> = log.lock().unwrap().iter().map(|it| it.from_file).collect();
        assert_eq!(from_file, [true, false, false]);
    }

    #[test]
    fn an_image_is_followed_to_where_it_moved() {
        let moved = Ok(HttpResponse {
            status: 302,
            headers: vec![("Location".into(), "/new/a.png".into())],
            body: Vec::new(),
        });
        let canned = Canned::with(vec![moved, answer(200, b"image")]);
        let (transport, _activity, log) = watched(canned.clone(), None);
        let load = loader(
            Runtime::new().unwrap(),
            transport,
            None,
            Arc::default(),
            log,
        );

        let image = futures::executor::block_on(load("https://images.example/a.png".into()));

        assert_eq!(image.unwrap(), b"image");
        assert_eq!(
            *canned.asked.lock().unwrap(),
            [
                "https://images.example/a.png",
                "https://images.example/new/a.png"
            ]
        );
    }

    #[test]
    fn an_image_that_was_loaded_before_comes_from_the_cache() {
        let folder = tempfile::tempdir().unwrap();
        let cache = folder.path().join("images");
        let canned = Canned::with(vec![answer(200, b"image")]);
        let (transport, _activity, log) = watched(canned.clone(), None);
        let load = loader(
            Runtime::new().unwrap(),
            transport,
            Some(cache),
            Arc::default(),
            log.clone(),
        );

        let first = futures::executor::block_on(load("https://images.example/a.png".into()));
        let second = futures::executor::block_on(load("https://images.example/a.png".into()));

        assert_eq!(first.unwrap(), b"image");
        assert_eq!(
            second.unwrap(),
            b"image",
            "the second answer was never asked for"
        );
        assert_eq!(canned.asked.lock().unwrap().len(), 1);
        let from_cache: Vec<_> = log.lock().unwrap().iter().map(|it| it.from_cache).collect();
        assert_eq!(from_cache, [false, true]);
    }

    #[test]
    fn an_image_that_cannot_be_loaded_is_an_error_and_is_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        let canned = Canned::with(vec![answer(404, b"gone"), answer(200, b"image")]);
        let (transport, _activity, log) = watched(canned, None);
        let cache = Some(folder.path().to_owned());
        let load = loader(
            Runtime::new().unwrap(),
            transport,
            cache,
            Arc::default(),
            log,
        );

        let first = futures::executor::block_on(load("https://images.example/a.png".into()));
        assert!(first.is_err());
        let second = futures::executor::block_on(load("https://images.example/a.png".into()));
        assert_eq!(
            second.unwrap(),
            b"image",
            "the failure was not kept as the image"
        );

        let error = futures::executor::block_on(load("file:///c:/secret.png".into()));
        assert!(
            error
                .unwrap_err()
                .to_string()
                .contains("not the address of an image")
        );
    }
}
