//! Which addresses a web view may load, and which pages may talk to the app.

use std::fmt;

use url::{Host, Url};

/// What an address is checked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Loading the address in a web view.
    OpenUrl,
    /// Giving the page at the address the `UAirship` object.
    JavascriptInterface,
}

/// A pattern that [`UrlAllowList`] cannot use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidPattern {
    pattern: String,
    reason: &'static str,
}

impl fmt::Display for InvalidPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the pattern {:?} {}", self.pattern, self.reason)
    }
}

impl std::error::Error for InvalidPattern {}

/// The addresses that web views may load, and those whose pages may use the JavaScript bridge.
///
/// A pattern is one of
///
/// - `*`, every address,
/// - `<scheme>://<host>`, `<scheme>://<host>:<port>` or `<scheme>://<host>/<path>`,
/// - `<scheme>:///<path>` or `<scheme>:/<path>`, for every host,
/// - `<scheme>:`, every address of the scheme.
///
/// In a scheme and in a path `*` stands for any run of characters. A host is a name, `*` for
/// every host, or `*.<domain>` for the domain and everything below it. A pattern without a port
/// allows every port. The path is compared as the browser sends it, percent-encoded and with its
/// `.` and `..` segments resolved. Scheme and host are compared without regard to case.
///
/// The default is what Airship's mobile SDKs start with: every address may be loaded, and pages
/// of Airship's own hosts may use the bridge. So naming an address there does not keep others
/// out. A list for that starts empty:
///
/// ```
/// use airship_webview::{Scope, UrlAllowList};
///
/// let ours = UrlAllowList::empty()
///     .allow("https://*.shop.example/*")?
///     .allow_open_url("https://player.vimeo.com/*")?;
/// assert!(!ours.is_allowed("https://other.example/", Scope::OpenUrl));
/// # Ok::<(), airship_webview::InvalidPattern>(())
/// ```
#[derive(Debug, Clone)]
pub struct UrlAllowList {
    entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
struct Entry {
    pattern: Pattern,
    /// `None` when the entry counts for every scope.
    scope: Option<Scope>,
}

impl Default for UrlAllowList {
    fn default() -> Self {
        let airship = ["urbanairship.com", "airship.com", "asnapieu.com"].map(|domain| Entry {
            pattern: Pattern::Parts {
                scheme: Glob("https".into()),
                host: HostPattern::DomainAndBelow(domain.into()),
                port: None,
                path: None,
            },
            scope: None,
        });
        let every_page = Entry {
            pattern: Pattern::Every,
            scope: Some(Scope::OpenUrl),
        };
        Self {
            entries: airship.into_iter().chain([every_page]).collect(),
        }
    }
}

impl UrlAllowList {
    /// A list that allows nothing.
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Allows the addresses of `pattern` to be loaded and their pages to use the bridge.
    pub fn allow(self, pattern: &str) -> Result<Self, InvalidPattern> {
        self.with(pattern, None)
    }

    /// Allows the addresses of `pattern` to be loaded.
    pub fn allow_open_url(self, pattern: &str) -> Result<Self, InvalidPattern> {
        self.with(pattern, Some(Scope::OpenUrl))
    }

    /// Allows the pages of `pattern` to use the bridge.
    pub fn allow_javascript_interface(self, pattern: &str) -> Result<Self, InvalidPattern> {
        self.with(pattern, Some(Scope::JavascriptInterface))
    }

    pub fn is_allowed(&self, url: &str, scope: Scope) -> bool {
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        self.entries
            .iter()
            .any(|entry| entry.scope.is_none_or(|it| it == scope) && entry.pattern.matches(&url))
    }

    fn with(mut self, pattern: &str, scope: Option<Scope>) -> Result<Self, InvalidPattern> {
        let parsed = Pattern::parse(pattern).map_err(|reason| InvalidPattern {
            pattern: pattern.to_owned(),
            reason,
        })?;
        self.entries.push(Entry {
            pattern: parsed,
            scope,
        });
        Ok(self)
    }
}

#[derive(Debug, Clone)]
enum Pattern {
    Every,
    Parts {
        scheme: Glob,
        host: HostPattern,
        /// `None` for every port.
        port: Option<u16>,
        /// `None` for every path.
        path: Option<Glob>,
    },
}

impl Pattern {
    fn parse(pattern: &str) -> Result<Self, &'static str> {
        if pattern == "*" {
            return Ok(Self::Every);
        }
        if pattern.chars().any(char::is_whitespace) {
            return Err("has white space in it");
        }
        if pattern.contains(['?', '#']) {
            return Err("has a query or a fragment, which are not compared");
        }
        let (scheme, rest) = pattern.split_once(':').ok_or("has no scheme")?;
        if scheme.is_empty() {
            return Err("has no scheme");
        }
        if !scheme
            .chars()
            .all(|it| it.is_ascii_alphanumeric() || "+-.*".contains(it))
        {
            return Err("has a scheme that no address has");
        }
        let (authority, path) = match rest.strip_prefix("//") {
            Some(rest) => rest.split_at(rest.find('/').unwrap_or(rest.len())),
            None => ("", rest),
        };
        let (host, port) = Self::authority(authority)?;
        Ok(Self::Parts {
            scheme: Glob(scheme.to_ascii_lowercase()),
            host,
            port,
            path: (!matches!(path, "" | "/*")).then(|| Glob(path.to_owned())),
        })
    }

    fn authority(authority: &str) -> Result<(HostPattern, Option<u16>), &'static str> {
        if authority.contains('@') {
            return Err("names a user, which is not compared");
        }
        let (host, port) = match authority.rsplit_once(':') {
            // A colon before the closing bracket is part of an IPv6 address.
            Some((host, port)) if !port.contains(']') => (host, Some(port)),
            _ => (authority, None),
        };
        let port = port
            .map(|port| port.parse().map_err(|_| "has a port that is not a number"))
            .transpose()?;
        let host = match host {
            "" | "*" => HostPattern::Any,
            host => match host.strip_prefix("*.") {
                Some(domain) => HostPattern::DomainAndBelow(Self::host_name(domain)?),
                None => HostPattern::Exact(Self::host_name(host)?),
            },
        };
        Ok((host, port))
    }

    /// The host as an address that names it has it: lower case, international names in ASCII.
    fn host_name(host: &str) -> Result<String, &'static str> {
        if host.contains('*') {
            return Err("has a star inside its host name");
        }
        Host::parse(host)
            .map(|host| host.to_string())
            .map_err(|_| "has a host that no address has")
    }

    fn matches(&self, url: &Url) -> bool {
        match self {
            Self::Every => true,
            Self::Parts {
                scheme,
                host,
                port,
                path,
            } => {
                scheme.matches(url.scheme())
                    && host.matches(url.host_str())
                    && port.is_none_or(|port| url.port_or_known_default() == Some(port))
                    && path.as_ref().is_none_or(|path| path.matches(url.path()))
            }
        }
    }
}

#[derive(Debug, Clone)]
enum HostPattern {
    Any,
    Exact(String),
    DomainAndBelow(String),
}

impl HostPattern {
    fn matches(&self, host: Option<&str>) -> bool {
        match self {
            Self::Any => true,
            Self::Exact(name) => host == Some(name.as_str()),
            Self::DomainAndBelow(domain) => host.is_some_and(|host| {
                host.strip_suffix(domain.as_str())
                    .is_some_and(|below| below.is_empty() || below.ends_with('.'))
            }),
        }
    }
}

/// Text in which `*` stands for any run of characters.
#[derive(Debug, Clone)]
struct Glob(String);

impl Glob {
    fn matches(&self, text: &str) -> bool {
        let mut pieces = self.0.split('*');
        let first = pieces.next().unwrap_or_default();
        let Some(mut rest) = text.strip_prefix(first) else {
            return false;
        };
        let Some(last) = pieces.next_back() else {
            return rest.is_empty();
        };
        for piece in pieces {
            match rest.find(piece) {
                Some(at) => rest = &rest[at + piece.len()..],
                None => return false,
            }
        }
        rest.ends_with(last)
    }
}
