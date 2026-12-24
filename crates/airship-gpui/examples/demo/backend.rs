//! The mock server, or the credentials from the environment.

use std::{env, error::Error, path::PathBuf, time::Duration};

use airship_gpui::{Config, Credential, Options, Site};
use airship_mock_server::{LoggedRequest, MockServer};
use futures::channel::mpsc::{self, UnboundedReceiver};
use gpui::Global;

pub struct Backend {
    pub options: Options,
    pub world: World,
    /// What the mock server hears.
    pub requests: UnboundedReceiver<LoggedRequest>,
}

/// What the pages need to know about the project they show.
pub struct World {
    /// `None` when the demo talks to Airship.
    pub server: Option<MockServer>,
    pub preference_center: String,
    pub embedded_id: String,
}

impl Global for World {}

impl Backend {
    pub fn from_environment() -> Result<Self, Box<dyn Error>> {
        match env::var("AIRSHIP_APP_KEY") {
            Ok(app_key) => Self::airship(app_key),
            Err(_) => Self::mock(),
        }
    }

    fn mock() -> Result<Self, Box<dyn Error>> {
        let (heard, requests) = mpsc::unbounded();
        let server = MockServer::builder().on_request(move |request| {
            // The receiver is gone only while the app quits.
            let _ = heard.unbounded_send(request.clone());
        });
        let server = futures::executor::block_on(server.start())?;
        let credential = Credential::Token(server.token().into());
        let config = Config::builder(server.app_key(), credential)
            .site(Site::Custom(server.url().parse()?))
            .vapid_public_key(server.vapid_public_key())
            .display_interval(Duration::ZERO)
            .build()?;
        Ok(Self {
            options: Options::new(config).push_server(server.push_url().parse()?),
            world: World {
                server: Some(server),
                preference_center: "tidewater_preferences".into(),
                embedded_id: "home_hero".into(),
            },
            requests,
        })
    }

    fn airship(app_key: String) -> Result<Self, Box<dyn Error>> {
        let token = env::var("AIRSHIP_TOKEN").map_err(|_| "AIRSHIP_TOKEN is not set")?;
        let storage = storage_dir(&app_key);
        let mut config = Config::builder(app_key, Credential::Token(token)).storage_dir(storage);
        if env::var("AIRSHIP_SITE").is_ok_and(|site| site.eq_ignore_ascii_case("eu")) {
            config = config.site(Site::Eu);
        }
        if let Ok(key) = env::var("AIRSHIP_VAPID_KEY") {
            config = config.vapid_public_key(key);
        }
        Ok(Self {
            options: Options::new(config.build()?),
            world: World {
                server: None,
                preference_center: env::var("AIRSHIP_PREFERENCE_CENTER").unwrap_or_default(),
                embedded_id: env::var("AIRSHIP_EMBEDDED_ID").unwrap_or_default(),
            },
            requests: mpsc::unbounded().1,
        })
    }
}

/// Keeps the channel between runs, as each new one may be billed.
fn storage_dir(app_key: &str) -> PathBuf {
    // FNV-1a. The hashes of the standard library can change with the version of Rust.
    let hash = app_key
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    env::temp_dir().join(format!("airship-gpui-demo-{hash:016x}"))
}
