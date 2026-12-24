use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use airship_core::{
    ApiRequest, CoreContext, Error, HttpResponse, PARITY_VERSION, Result,
    seams::{ContactInfo, Identity},
};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use url::Url;

/// What [`Config::app_version`](airship_core::Config) holds when the host never set it.
const UNSET_APP_VERSION: &str = "0.0.0";

#[derive(Debug, Clone, PartialEq)]
pub struct DeferredRequest {
    pub url: String,
    pub contact: Option<ContactInfo>,
    /// Sent as `trigger` for automations.
    pub trigger: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeferredOutcome {
    Resolved(Value),
    /// The content is out of date. Refresh remote data and start again.
    OutOfDate,
    NotFound,
    /// Try again, after the given delay if there is one.
    Retry(Option<Duration>),
    TimedOut,
}

/// Asks the server for content that depends on who is asking.
#[derive(Clone)]
pub struct DeferredResolver {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    routes: Arc<Mutex<Routes>>,
}

/// What earlier answers said about deferred URLs. Lives as long as the resolver.
#[derive(Default)]
struct Routes {
    moved: HashMap<Url, Url>,
    outdated: HashSet<Url>,
}

impl DeferredResolver {
    pub fn new(core: CoreContext, identity: Arc<dyn Identity>) -> Self {
        Self {
            core,
            identity,
            routes: Arc::default(),
        }
    }

    /// An `Err` from the server is permanent for this request: the server refused it, or a URL is
    /// not one the app credential may be sent to. Everything else worth trying again is a
    /// [`DeferredOutcome`]. An error of the [`Identity`] is passed on as it is.
    pub async fn resolve(&self, request: DeferredRequest) -> Result<DeferredOutcome> {
        let resolver = self.clone();
        self.core
            .runtime
            .run(async move { resolver.resolve_inner(request).await })
            .await
    }

    async fn resolve_inner(&self, request: DeferredRequest) -> Result<DeferredOutcome> {
        let original = self
            .core
            .config
            .site
            .api_url()
            .join(&request.url)
            .map_err(|error| Error::InvalidValue(error.to_string()))?;
        let mut url = {
            let routes = self.routes.lock();
            let url = routes.moved.get(&original).unwrap_or(&original).clone();
            if routes.outdated.contains(&url) {
                return Ok(DeferredOutcome::OutOfDate);
            }
            url
        };
        let body = self.body(request).await?;

        let mut may_follow = true;
        loop {
            let response = match self.post(&url, &body).await {
                Ok(response) => response,
                Err(Error::Network(_) | Error::Timeout) => return Ok(DeferredOutcome::TimedOut),
                Err(error) => return Err(error),
            };
            let retry_after = retry_after(&response, self.core.clock.now_ms());
            match response.status {
                200..=299 => {
                    return Ok(match response.json::<Value>() {
                        Ok(Value::Null) | Err(_) => DeferredOutcome::Retry(None),
                        Ok(value) => DeferredOutcome::Resolved(value),
                    });
                }
                404 => return Ok(DeferredOutcome::NotFound),
                409 => {
                    self.routes.lock().outdated.insert(url);
                    return Ok(DeferredOutcome::OutOfDate);
                }
                429 => {
                    self.remember_move(&original, &url, &response)?;
                    return Ok(DeferredOutcome::Retry(retry_after));
                }
                307 => {
                    let target = self.remember_move(&original, &url, &response)?;
                    match target {
                        Some(target) if may_follow && retry_after.is_none_or(|d| d.is_zero()) => {
                            may_follow = false;
                            url = target;
                        }
                        _ => return Ok(DeferredOutcome::Retry(retry_after)),
                    }
                }
                status @ 400..=499 => {
                    return Err(Error::Http {
                        status,
                        body: String::from_utf8_lossy(&response.body).into_owned(),
                    });
                }
                _ => return Ok(DeferredOutcome::Retry(retry_after)),
            }
        }
    }

    async fn post(&self, url: &Url, body: &Value) -> Result<HttpResponse> {
        let request = ApiRequest::post(url.as_str())
            .timeout(self.core.config.deferred_timeout)
            .json(body)?;
        self.core.api.send(request).await
    }

    /// Later requests for `original` go to the response's `Location`.
    ///
    /// The body names the user and the request carries the app credential, so a server cannot send
    /// either to another origin.
    fn remember_move(
        &self,
        original: &Url,
        current: &Url,
        response: &HttpResponse,
    ) -> Result<Option<Url>> {
        let Some(location) = response.header("Location") else {
            return Ok(None);
        };
        let target = current
            .join(location)
            .map_err(|error| Error::InvalidResponse(format!("bad redirect: {error}")))?;
        if !self.core.config.site.trusts(&target) {
            return Err(Error::InvalidResponse(format!(
                "refusing a redirect to {}",
                target.host_str().unwrap_or_default()
            )));
        }
        let mut routes = self.routes.lock();
        routes.moved.insert(original.clone(), target.clone());
        Ok(Some(target))
    }

    async fn body(&self, request: DeferredRequest) -> Result<Value> {
        let channel_id = self.identity.channel_id().await?;
        let contact = match request.contact {
            Some(contact) => contact,
            None => self.identity.contact().await?,
        };

        let mut state = Map::new();
        state.insert(
            "notification_opt_in".into(),
            self.identity.is_push_opted_in().into(),
        );
        let app_version = &self.core.config.app_version;
        if app_version != UNSET_APP_VERSION {
            state.insert("app_version".into(), app_version.as_str().into());
        }
        state.insert("sdk_version".into(), PARITY_VERSION.into());
        // Flags are resolved without a locale, automations with one.
        if request.trigger.is_some() {
            let locale = self.core.locale.get();
            state.insert("locale_language".into(), locale.language().into());
            if let Some(country) = locale.country() {
                state.insert("locale_country".into(), country.into());
            }
        }

        let overrides = self.identity.audience_overrides();
        let mut body = Map::new();
        if !overrides.tags.is_empty() {
            body.insert("tag_overrides".into(), overrides.tags.into());
        }
        if !overrides.attributes.is_empty() {
            body.insert("attribute_overrides".into(), overrides.attributes.into());
        }
        body.insert("platform".into(), "web".into());
        body.insert("channel_id".into(), json!(channel_id.as_str()));
        body.insert("contact_id".into(), json!(contact.contact_id.as_str()));
        body.insert("state_overrides".into(), state.into());
        if let Some(trigger) = request.trigger {
            body.insert("trigger".into(), trigger);
        }
        Ok(body.into())
    }
}

/// Seconds, or an ISO 8601 date.
fn retry_after(response: &HttpResponse, now_ms: i64) -> Option<Duration> {
    let value = response.header("Retry-After")?.trim();
    if let Ok(seconds) = value.parse() {
        return Some(Duration::from_secs(seconds));
    }
    let until = airship_core::clock::parse_iso8601(value)?;
    Some(Duration::from_millis(
        u64::try_from(until.saturating_sub(now_ms)).unwrap_or(0),
    ))
}
