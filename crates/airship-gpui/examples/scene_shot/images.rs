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

use crate::result::Fetched;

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

/// Sends requests on, counts them, and writes down those that do not go to the mock server.
pub struct Watched {
    pub inner: Arc<dyn Transport>,
    pub activity: Arc<Activity>,
    pub log: Fetches,
    /// The address of the mock server, which keeps its own record.
    pub mock: Option<Url>,
}

#[async_trait]
impl Transport for Watched {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        let _in_flight = self.activity.begin();
        let url = request.url.clone();
        let response = self.inner.send(request).await;
        if !self.goes_to_the_mock(&url) {
            let entry = match &response {
                Ok(response) => Fetched {
                    url,
                    ok: response.status < 400,
                    status: Some(response.status),
                    bytes: response.body.len(),
                    from_cache: false,
                    error: None,
                },
                Err(error) => Fetched {
                    url,
                    ok: false,
                    status: None,
                    bytes: 0,
                    from_cache: false,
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
/// that folder, so that a second run draws the same picture without the network.
pub fn loader(
    runtime: Runtime,
    transport: Arc<dyn Transport>,
    cache: Option<PathBuf>,
    log: Fetches,
) -> ImageLoader {
    Arc::new(move |url: String| {
        let (transport, cache, log) = (transport.clone(), cache.clone(), log.clone());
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
                        error: None,
                    },
                );
                return Ok(bytes);
            }
            let bytes = fetch(&*transport, &url).await?;
            keep(&file, &bytes);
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
    fn requests_that_leave_for_elsewhere_are_written_down() {
        let canned = Canned::with(vec![
            answer(200, b"{}"),
            answer(200, b"image"),
            answer(404, b"gone"),
            Err(Error::Network("no route".into())),
        ]);
        let (transport, _activity, log) = watched(canned, Some("http://127.0.0.1:4010"));
        let runtime = Runtime::new().unwrap();

        futures::executor::block_on(runtime.run(async move {
            let _ = transport
                .send(get("http://127.0.0.1:4010/api/channels"))
                .await;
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
            ],
            "the request to the mock server is in its own record"
        );
        assert!(
            log[2]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("no route"))
        );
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
        let load = loader(Runtime::new().unwrap(), transport, None, log);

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
        let load = loader(Runtime::new().unwrap(), transport, Some(cache), log.clone());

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
        let load = loader(Runtime::new().unwrap(), transport, cache, log);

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
