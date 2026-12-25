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
    /// One origin that stands for every host of Airship, with the paths as they are. It is what
    /// `apiUrl` is to the Web SDK: the custom domain whose reverse proxy passes all of its
    /// traffic on to Airship. A mock server is one too. [`ConfigBuilder::build`] refuses a URL
    /// with a path, because Airship does not support a proxy that only has part of a domain.
    ///
    /// Airship's support has to commit the custom domain to the project. Without that step Airship
    /// can name another host in the URL of a deferred flag, a deferred message or an audience
    /// check. No request goes there, because it would carry the app credential.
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

    /// Whether `url` is a host that may receive the app credential.
    pub fn trusts(&self, url: &Url) -> bool {
        self.api_url().origin() == url.origin()
    }

    /// A request path replaces the path of this URL, so a prefix would be dropped without a
    /// word and the requests would go to the root of the host.
    fn check(&self) -> Result<()> {
        let Self::Custom(url) = self else {
            return Ok(());
        };
        let origin = url.origin().ascii_serialization();
        let is_origin = url.as_str().strip_suffix('/') == Some(origin.as_str());
        if is_origin && matches!(url.scheme(), "http" | "https") {
            return Ok(());
        }
        Err(Error::InvalidConfiguration(
            "a custom site is a protocol and a host, like https://airship.example.com".into(),
        ))
    }
}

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
