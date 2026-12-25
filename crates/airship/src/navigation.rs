//! Where URLs go, and what else the SDK asks of the desktop.

use std::{fmt, sync::Arc};

use airship_core::{Error, Result};
use async_trait::async_trait;
use parking_lot::RwLock;
use url::{ParseError, Url};

/// Schemes the SDK may hand to the operating system. Others could start any program the user has
/// installed, so only a [`NavigationHandler`] gets to see them.
const EXTERNAL_SCHEMES: [&str; 5] = ["http", "https", "mailto", "tel", "sms"];

/// Whether `url` leads to a web page and to nothing else: a full `http` or `https` address
/// without a user name or a password.
///
/// A login in an address may leak, or make it look as if it led to another host. The SDK opens
/// such an address all the same, as the Web SDK does. A host that wants less asks this first.
pub fn is_plain_web_link(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
    })
}

/// Lets the app open URLs in its own windows.
#[async_trait]
pub trait NavigationHandler: Send + Sync + 'static {
    /// Returns false to have the URL opened outside the app.
    ///
    /// A relative URL arrives whole once the app has told [`Airship::set_url`] where the user is.
    /// It arrives as it is without that, or if this handler has a [`base_url`](Self::base_url).
    ///
    /// `is_user_interaction` is false when nobody clicked, as with an automation's actions.
    ///
    /// [`Airship::set_url`]: crate::Airship::set_url
    async fn open_url(&self, url: &str, is_user_interaction: bool) -> bool;

    /// The address that a relative URL starts from when it is opened outside the app, in place of
    /// the one from [`Airship::set_url`](crate::Airship::set_url). Without either, a relative URL
    /// cannot be opened there.
    fn base_url(&self) -> Option<&Url> {
        None
    }
}

/// Actions that need the desktop. Called on the SDK's runtime, never on the UI thread.
#[async_trait]
pub trait AppHost: Send + Sync + 'static {
    /// Opens a web, mail, phone or message URL with the program the user chose for it.
    async fn open_url(&self, _url: &Url) -> Result<()> {
        Err(unsupported("opening URLs"))
    }

    /// Offers the text to other programs.
    async fn share_text(&self, _text: &str) -> Result<()> {
        Err(unsupported("sharing"))
    }

    /// Puts the text on the clipboard.
    async fn copy_text(&self, _text: &str) -> Result<()> {
        Err(unsupported("the clipboard"))
    }

    /// Shows the preference center with this id.
    async fn open_preference_center(&self, _id: &str) -> Result<()> {
        Err(unsupported("showing a preference center"))
    }
}

fn unsupported(what: &str) -> Error {
    Error::UnsupportedContext(format!("the app does not provide {what}"))
}

/// The host of an app that provides none.
pub(crate) struct NoHost;

impl AppHost for NoHost {}

/// Passes URLs below a base URL to the app's router, and leaves the others to the system.
///
/// The router gets the path relative to the base, with query and fragment: below
/// `https://example.com/app`, the URL `https://example.com/app/cart?id=1` becomes `/cart?id=1`.
///
/// The SDK waits for `navigate`. When it fails, the SDK opens the URL as it opens one outside
/// the base. This is what the Web SDK's `createRouterNavigationHandler` does, with the base URL
/// in place of the page's origin and `basePath`. Relative URLs start from the base.
///
/// ```
/// use airship::{NavigationHandler, RouterNavigation};
///
/// fn handler(base: url::Url) -> impl NavigationHandler {
///     RouterNavigation::new(base, |path: String| async move {
///         if path.starts_with("/cart") {
///             // Tell the window to show the page, and wait for its answer here.
///             return Ok(());
///         }
///         Err("no such page")
///     })
/// }
/// ```
pub struct RouterNavigation<F> {
    base: Url,
    navigate: F,
}

impl<F, R, E> RouterNavigation<F>
where
    F: Fn(String) -> R + Send + Sync + 'static,
    R: Future<Output = Result<(), E>> + Send,
    E: fmt::Display,
{
    /// `navigate` gets the path, and fails when the router has no place for it. The SDK logs the
    /// error, so leave out of it what the query holds. `navigate` runs on the SDK's runtime, not on
    /// the UI thread.
    pub fn new(base: Url, navigate: F) -> Self {
        Self { base, navigate }
    }

    fn route(&self, url: &str) -> Option<String> {
        let url = self.base.join(url).ok()?;
        if url.origin() != self.base.origin() {
            return None;
        }
        let path = url
            .path()
            .strip_prefix(self.base.path().trim_end_matches('/'))?;
        if !(path.is_empty() || path.starts_with('/')) {
            return None;
        }
        let mut route = format!("/{}", path.trim_start_matches('/'));
        for (mark, part) in [('?', url.query()), ('#', url.fragment())] {
            if let Some(part) = part {
                route.push(mark);
                route.push_str(part);
            }
        }
        Some(route)
    }
}

#[async_trait]
impl<F, R, E> NavigationHandler for RouterNavigation<F>
where
    F: Fn(String) -> R + Send + Sync + 'static,
    R: Future<Output = Result<(), E>> + Send,
    E: fmt::Display,
{
    async fn open_url(&self, url: &str, _is_user_interaction: bool) -> bool {
        let Some(route) = self.route(url) else {
            return false;
        };
        let path = without_query(&route).to_owned();
        match (self.navigate)(route).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, path, "the router refused a path, so the URL opens outside");
                false
            }
        }
    }

    fn base_url(&self) -> Option<&Url> {
        Some(&self.base)
    }
}

/// What may get into a log. A query or a fragment can hold a token.
fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or_default()
}

/// Opens URLs through the app's handler, or else through its host.
#[derive(Clone)]
pub(crate) struct Links(Arc<Inner>);

struct Inner {
    handler: RwLock<Option<Arc<dyn NavigationHandler>>>,
    page: RwLock<Option<Url>>,
    host: Arc<dyn AppHost>,
}

impl Links {
    pub fn new(host: Arc<dyn AppHost>) -> Self {
        Self(Arc::new(Inner {
            handler: RwLock::default(),
            page: RwLock::default(),
            host,
        }))
    }

    pub fn set_handler(&self, handler: Option<Arc<dyn NavigationHandler>>) {
        *self.0.handler.write() = handler;
    }

    /// Where the user is.
    pub fn set_page(&self, url: &Url) {
        *self.0.page.write() = Some(url.clone());
    }

    pub fn host(&self) -> &dyn AppHost {
        &*self.0.host
    }

    /// The whole URL for a relative one, if the app has said where the user is.
    fn join_to_page(&self, url: &str) -> Option<String> {
        if Url::parse(url) != Err(ParseError::RelativeUrlWithoutBase) {
            return None;
        }
        let page = self.0.page.read();
        page.as_ref()?.join(url).ok().map(String::from)
    }

    pub async fn open(&self, url: &str, is_user_interaction: bool) -> Result<()> {
        let handler = self.0.handler.read().clone();
        let base = handler.as_ref().and_then(|handler| handler.base_url());
        let whole = match base {
            Some(_) => None,
            None => self.join_to_page(url),
        };
        let url = whole.as_deref().unwrap_or(url);
        if let Some(handler) = &handler
            && handler.open_url(url, is_user_interaction).await
        {
            return Ok(());
        }
        let url = Url::options().base_url(base).parse(url).map_err(|error| {
            let url = without_query(url);
            Error::InvalidValue(format!("cannot open {url:?}: {error}"))
        })?;
        if !EXTERNAL_SCHEMES.contains(&url.scheme()) {
            return Err(Error::InvalidValue(format!(
                "a {}: URL needs a navigation handler",
                url.scheme()
            )));
        }
        self.0.host.open_url(&url).await
    }
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;
    use tracing::{Event, Metadata, Subscriber, field::Field, span};

    use super::*;

    /// Collects the fields of everything that is logged.
    struct Log(Arc<Mutex<String>>);

    impl Subscriber for Log {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }

        fn event(&self, event: &Event<'_>) {
            event.record(&mut |field: &Field, value: &dyn fmt::Debug| {
                self.0.lock().push_str(&format!("{field}={value:?} "));
            });
        }

        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }

        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
        fn enter(&self, _: &span::Id) {}
        fn exit(&self, _: &span::Id) {}
    }

    fn route(base: &str, url: &str) -> Option<String> {
        let navigate = |_| async { Ok::<(), Error>(()) };
        RouterNavigation::new(Url::parse(base).expect("base url"), navigate).route(url)
    }

    #[test]
    fn only_a_web_address_without_a_login_is_a_plain_web_link() {
        for (url, expected) in [
            ("https://ferry.example/cart?id=1#top", true),
            ("http://ferry.example", true),
            ("HTTPS://ferry.example/", true),
            ("https://ferry.example/@ada", true),
            ("https://ada@ferry.example/", false),
            ("https://ada:secret@ferry.example/", false),
            ("https://:secret@ferry.example/", false),
            ("https://ferry.example@other.example/", false),
            ("mailto:ada@ferry.example", false),
            ("javascript:alert(1)", false),
            ("file:///C:/ferry.txt", false),
            ("ferry://cart", false),
            ("ferry.example/cart", false),
            ("//ferry.example/cart", false),
            ("/cart", false),
            ("https://", false),
            ("", false),
        ] {
            assert_eq!(is_plain_web_link(url), expected, "{url}");
        }
    }

    #[test]
    fn a_router_gets_the_part_below_its_base() {
        let base = "https://ferry.example/app/";
        for (url, expected) in [
            (
                "https://ferry.example/app/cart?id=1#top",
                Some("/cart?id=1#top"),
            ),
            ("https://ferry.example/app", Some("/")),
            ("/app/cart", Some("/cart")),
            ("https://ferry.example/apple", None),
            ("https://ferry.example/", None),
            ("https://other.example/app/cart", None),
            ("ferry://app/cart", None),
        ] {
            assert_eq!(route(base, url).as_deref(), expected, "{url}");
        }
        assert_eq!(
            route("https://ferry.example", "https://ferry.example/cart").as_deref(),
            Some("/cart")
        );
    }

    #[tokio::test]
    async fn neither_the_log_nor_an_error_names_the_query_of_a_url() {
        let log = Arc::default();
        let _logging = tracing::subscriber::set_default(Log(Arc::clone(&log)));
        let base = Url::parse("https://ferry.example/app").expect("base url");
        let router = RouterNavigation::new(base, |_| async { Err::<(), _>("no such page") });
        let url = "https://ferry.example/app/orders/17?token=abc#pay";
        assert!(!router.open_url(url, true).await);

        let links = Links::new(Arc::new(NoHost));
        let opened = links.open("/orders/17?token=abc#pay", true).await;
        let error = opened.expect_err("nothing says where the path starts");
        for text in [log.lock().clone(), error.to_string()] {
            assert!(text.contains("/orders/17"), "{text}");
            assert!(!text.contains("token") && !text.contains("pay"), "{text}");
        }
    }

    /// Notes where a URL went: into the app, or outside.
    #[derive(Default)]
    struct Places(Mutex<Vec<String>>);

    #[async_trait]
    impl AppHost for Places {
        async fn open_url(&self, url: &Url) -> Result<()> {
            self.0.lock().push(format!("outside {url}"));
            Ok(())
        }
    }

    /// An app that takes what is not a web page.
    struct App(Arc<Places>);

    #[async_trait]
    impl NavigationHandler for App {
        async fn open_url(&self, url: &str, _is_user_interaction: bool) -> bool {
            self.0.0.lock().push(format!("app {url}"));
            !url.starts_with("https:")
        }
    }

    #[tokio::test]
    async fn a_relative_url_starts_from_the_address_the_app_has_set() {
        let places = Arc::new(Places::default());
        let links = Links::new(places.clone());
        links.set_handler(Some(Arc::new(App(places.clone()))));
        let went = async |url: &str| {
            links.open(url, true).await.expect("someone takes it");
            std::mem::take(&mut *places.0.lock())
        };
        assert_eq!(went("deals?id=1").await, ["app deals?id=1"]);

        links.set_page(&Url::parse("https://ferry.example/app/home#top").expect("page"));
        for (url, whole) in [
            ("deals?id=1", "https://ferry.example/app/deals?id=1"),
            ("/deals", "https://ferry.example/deals"),
            ("//other.example/x", "https://other.example/x"),
            ("https://other.example", "https://other.example"),
        ] {
            let outside = Url::parse(whole).expect("a whole URL");
            let expected = [format!("app {whole}"), format!("outside {outside}")];
            assert_eq!(went(url).await, expected, "{url}");
        }
        assert_eq!(went("ferry:cart").await, ["app ferry:cart"]);

        links.set_handler(None);
        assert_eq!(
            went("/deals").await,
            ["outside https://ferry.example/deals"]
        );

        let base = Url::parse("https://ferry.example/app").expect("base url");
        let router = RouterNavigation::new(base, |_| async { Err::<(), _>("no such page") });
        links.set_handler(Some(Arc::new(router)));
        links.set_page(&Url::parse("https://elsewhere.example/").expect("page"));
        assert_eq!(
            went("/deals").await,
            ["outside https://ferry.example/deals"]
        );
    }

    #[tokio::test]
    async fn a_scheme_that_may_start_a_program_is_not_opened() {
        let links = Links::new(Arc::new(NoHost));
        for url in [
            "file:///C:/a.exe",
            "ms-settings:privacy",
            "javascript:1",
            "x",
        ] {
            let outcome = links.open(url, true).await;
            assert!(matches!(outcome, Err(Error::InvalidValue(_))), "{url}");
        }
    }
}
