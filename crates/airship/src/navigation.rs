//! Where URLs go, and what else the SDK asks of the desktop.

use std::{fmt, sync::Arc};

use airship_core::{Error, Result};
use async_trait::async_trait;
use parking_lot::RwLock;
use url::Url;

/// Schemes the SDK may hand to the operating system. Others could start any program the user has
/// installed, so only a [`NavigationHandler`] gets to see them.
const EXTERNAL_SCHEMES: [&str; 5] = ["http", "https", "mailto", "tel", "sms"];

/// Lets the app open URLs in its own windows.
#[async_trait]
pub trait NavigationHandler: Send + Sync + 'static {
    /// Returns false to have the URL opened outside the app.
    ///
    /// `is_user_interaction` is false when nobody clicked, as with an automation's actions.
    async fn open_url(&self, url: &str, is_user_interaction: bool) -> bool;

    /// The address that a relative URL starts from when it is opened outside the app, as it starts
    /// from the page on the web. Without one, a relative URL cannot be opened there.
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
///         Err(format!("no page at {path}"))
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
    /// `navigate` gets the path, and fails when the router has no place for it. It runs on the
    /// SDK's runtime, not on the UI thread.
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
        match (self.navigate)(route).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, url, "the router refused a path, so the URL opens outside");
                false
            }
        }
    }

    fn base_url(&self) -> Option<&Url> {
        Some(&self.base)
    }
}

/// Opens URLs through the app's handler, or else through its host.
#[derive(Clone)]
pub(crate) struct Links(Arc<Inner>);

struct Inner {
    handler: RwLock<Option<Arc<dyn NavigationHandler>>>,
    host: Arc<dyn AppHost>,
}

impl Links {
    pub fn new(host: Arc<dyn AppHost>) -> Self {
        Self(Arc::new(Inner {
            handler: RwLock::default(),
            host,
        }))
    }

    pub fn set_handler(&self, handler: Option<Arc<dyn NavigationHandler>>) {
        *self.0.handler.write() = handler;
    }

    pub fn host(&self) -> &dyn AppHost {
        &*self.0.host
    }

    pub async fn open(&self, url: &str, is_user_interaction: bool) -> Result<()> {
        let handler = self.0.handler.read().clone();
        if let Some(handler) = &handler
            && handler.open_url(url, is_user_interaction).await
        {
            return Ok(());
        }
        let base = handler.as_ref().and_then(|handler| handler.base_url());
        let url = Url::options()
            .base_url(base)
            .parse(url)
            .map_err(|error| Error::InvalidValue(format!("cannot open {url:?}: {error}")))?;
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
    use super::*;

    fn route(base: &str, url: &str) -> Option<String> {
        let navigate = |_| async { Ok::<(), Error>(()) };
        RouterNavigation::new(Url::parse(base).expect("base url"), navigate).route(url)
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
