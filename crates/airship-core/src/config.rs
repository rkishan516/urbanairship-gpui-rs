use std::{fmt, path::PathBuf, time::Duration};

use url::Url;

use crate::{
    error::{Error, Result},
    privacy::{Feature, FeatureSet},
};

/// The Airship data center that hosts the project.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Site {
    #[default]
    Us,
    Eu,
    /// One address that stands for every host of Airship. It is what `apiUrl` is to the Web SDK:
    /// the custom domain whose reverse proxy passes all of its traffic on to Airship. A mock
    /// server is one too. Airship's own paths follow the path of this address, if it has one.
    ///
    /// Airship's support has to commit the custom domain to the project. Without that step Airship
    /// can name another host in the URL of a deferred flag, a deferred message or an audience
    /// check. It is asked if it is one of Airship's own API hosts, see [`Site::trusts`].
    Custom(Url),
}

impl Site {
    pub fn api_url(&self) -> Url {
        match self {
            Self::Us => parse_static("https://aswpapius.com"),
            Self::Eu => parse_static("https://aswpapieu.com"),
            Self::Custom(url) => url.clone(),
        }
    }

    /// The URL for `address`: a path below [`api_url`](Self::api_url), or a whole URL, which stays
    /// as it is.
    pub fn resolve(&self, address: &str) -> Result<Url> {
        let base = self.api_url();
        let names_a_host = address.starts_with("//") || address.starts_with("/\\");
        let resolved = if address.starts_with('/') && !names_a_host {
            base.join(&format!("{}{address}", base.path().trim_end_matches('/')))
        } else {
            base.join(address)
        };
        resolved.map_err(|error| Error::InvalidValue(error.to_string()))
    }

    /// Whether `url` is at a host that may receive a request, and with it a credential and the
    /// user's ids: the host of this site, or over https one of Airship's own API hosts.
    ///
    /// A custom site without https is a server for tests. What it hands out does not lead to
    /// Airship.
    pub fn trusts(&self, url: &Url) -> bool {
        let own = self.api_url();
        let is_airships = || {
            let host = url.host_str().unwrap_or_default();
            url.scheme() == "https"
                && url.port().is_none()
                && API_DOMAINS.iter().any(|domain| {
                    host.strip_suffix(domain)
                        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
                })
        };
        own.origin() == url.origin() || (own.scheme() == "https" && is_airships())
    }

    fn check(&self) -> Result<()> {
        let Self::Custom(url) = self else {
            return Ok(());
        };
        let is_address = matches!(url.scheme(), "http" | "https")
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            // A path that is joined to it would name a host.
            && !url.path().starts_with("//");
        if is_address {
            return Ok(());
        }
        Err(Error::InvalidConfiguration(
            "a custom site is a protocol, a host and perhaps a path, like \
             https://airship.example.com"
                .into(),
        ))
    }
}

/// The domains of [`Site::Us`] and [`Site::Eu`].
const API_DOMAINS: [&str; 2] = ["aswpapius.com", "aswpapieu.com"];

fn parse_static(url: &'static str) -> Url {
    Url::parse(url).expect("static URL is valid")
}

#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    Token(String),
    Secret(String),
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Token(_) => "Token(..)",
            Self::Secret(_) => "Secret(..)",
        })
    }
}

/// Applied to pushes that leave the field out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotificationDefaults {
    pub title: Option<String>,
    pub icon: Option<String>,
    pub action_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub app_key: String,
    pub credential: Credential,
    pub site: Site,
    pub vapid_public_key: Option<String>,
    /// Matched against version audiences.
    pub app_version: String,
    /// Directory for SDK state. `None` keeps state in memory only.
    pub storage_dir: Option<PathBuf>,
    pub notification_defaults: NotificationDefaults,
    /// When true, every feature is off at the first start. Nothing about the user is collected,
    /// sent or stored until the app turns features on: all of them with
    /// `set_data_collection_enabled(true)`, or single ones through the privacy manager.
    /// The first start stores that everything is off, as the Web SDK does at the first visit. A
    /// user who never answered then stays off in a later version of the app without this option.
    /// It cannot be combined with a list of `enabled_features`. Both say what is on at the
    /// first start, and the Web SDK refuses to start when it is given both.
    pub data_collection_opt_in: bool,
    /// Features that are on before the user changes anything.
    pub enabled_features: FeatureSet,
    /// Keeps `Feature::Analytics` off for good. A call that would turn it on, alone or with other
    /// features, fails with `Error::AnalyticsDisabled` and changes nothing.
    /// `set_data_collection_enabled(true)` is such a call.
    pub disable_analytics: bool,
    pub in_app_automation_enabled: bool,
    pub start_in_paused_state: bool,
    pub display_interval: Duration,
    pub channel_registration_interval: Duration,
    pub named_user_ttl: Duration,
    pub subscription_list_ttl: Duration,
    pub subscription_list_stale_ttl: Duration,
    pub remote_data_refresh_interval: Duration,
    pub deferred_timeout: Duration,
    pub audience_check_ttl: Duration,
    pub feature_flag_deferred_ttl: Duration,
    pub request_timeout: Duration,
    /// When true, a custom event that is tracked while there is no channel waits for one and is
    /// sent then. When false, tracking it fails with `Error::MissingChannel`, as the Web SDK
    /// refuses a custom event while no channel is registered. An event waits in both cases while
    /// the SDK replaces a channel that the server lost.
    pub custom_events_wait_for_channel: bool,
}

impl Config {
    pub fn builder(app_key: impl Into<String>, credential: Credential) -> ConfigBuilder {
        ConfigBuilder {
            config: Config {
                app_key: app_key.into(),
                credential,
                site: Site::Us,
                vapid_public_key: None,
                app_version: "0.0.0".to_owned(),
                storage_dir: None,
                notification_defaults: NotificationDefaults::default(),
                data_collection_opt_in: false,
                enabled_features: Feature::ALL.into_iter().collect(),
                disable_analytics: false,
                in_app_automation_enabled: true,
                start_in_paused_state: false,
                display_interval: Duration::ZERO,
                channel_registration_interval: Duration::from_secs(24 * 60 * 60),
                named_user_ttl: Duration::from_secs(30 * 24 * 60 * 60),
                subscription_list_ttl: Duration::from_secs(5 * 60),
                subscription_list_stale_ttl: Duration::from_secs(30),
                remote_data_refresh_interval: Duration::from_secs(5 * 60),
                deferred_timeout: Duration::from_secs(61),
                audience_check_ttl: Duration::from_secs(10 * 60),
                feature_flag_deferred_ttl: Duration::from_secs(10 * 60),
                request_timeout: Duration::from_secs(60),
                custom_events_wait_for_channel: false,
            },
            enabled_features_given: false,
        }
    }
}

macro_rules! setters {
    ($($(#[$doc:meta])* $name:ident: $ty:ty),* $(,)?) => {
        $($(#[$doc])* pub fn $name(mut self, value: $ty) -> Self {
            self.config.$name = value;
            self
        })*
    };
}

#[derive(Debug, Clone)]
pub struct ConfigBuilder {
    config: Config,
    enabled_features_given: bool,
}

impl ConfigBuilder {
    setters! {
        site: Site,
        notification_defaults: NotificationDefaults,
        data_collection_opt_in: bool,
        disable_analytics: bool,
        in_app_automation_enabled: bool,
        start_in_paused_state: bool,
        display_interval: Duration,
        channel_registration_interval: Duration,
        named_user_ttl: Duration,
        subscription_list_ttl: Duration,
        remote_data_refresh_interval: Duration,
        request_timeout: Duration,
        /// Lets a custom event that is tracked while there is no channel wait for one. Without
        /// it the event is refused with `Error::MissingChannel`, as on the web, unless the SDK is
        /// replacing a channel that the server lost.
        custom_events_wait_for_channel: bool,
    }

    pub fn vapid_public_key(mut self, key: impl Into<String>) -> Self {
        self.config.vapid_public_key = Some(key.into());
        self
    }

    pub fn app_version(mut self, version: impl Into<String>) -> Self {
        self.config.app_version = version.into();
        self
    }

    pub fn storage_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config.storage_dir = Some(dir.into());
        self
    }

    /// The features that are on before the user changes anything. `build` refuses a list
    /// together with `data_collection_opt_in(true)`, whatever the list holds.
    pub fn enabled_features(mut self, features: FeatureSet) -> Self {
        self.config.enabled_features = features;
        self.enabled_features_given = true;
        self
    }

    pub fn build(self) -> Result<Config> {
        if self.enabled_features_given && self.config.data_collection_opt_in {
            return Err(Error::InvalidConfiguration(
                "enabled_features and data_collection_opt_in cannot be set together".into(),
            ));
        }
        let config = self.config;
        config.site.check()?;
        if config.app_key.trim().is_empty() {
            return Err(Error::InvalidConfiguration("app key is empty".into()));
        }
        let (Credential::Token(credential) | Credential::Secret(credential)) = &config.credential;
        if credential.trim().is_empty() {
            return Err(Error::InvalidConfiguration("credential is empty".into()));
        }
        Ok(config)
    }
}
