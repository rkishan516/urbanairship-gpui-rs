use std::{fmt, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Serialize, de::DeserializeOwned};
use url::Url;

use crate::{
    config::{Config, Credential},
    error::{Error, Result},
    transport::{Headers, HttpRequest, HttpResponse, Method, Transport},
};

const ACCEPT_V3: &str = "application/vnd.urbanairship+json; version=3;";

/// Which credential a request carries.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    /// The app credential from [`Config`].
    App,
    /// A short-lived token issued for a contact.
    Bearer(String),
    /// No `Authorization` header. The app key is still sent.
    AppKeyOnly,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::App => "App",
            Self::Bearer(_) => "Bearer(..)",
            Self::AppKeyOnly => "AppKeyOnly",
        })
    }
}

#[derive(Clone)]
pub struct ApiRequest {
    method: Method,
    path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    auth: Auth,
    timeout: Option<Duration>,
}

impl fmt::Debug for ApiRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiRequest")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("query", &self.query)
            .field("headers", &Headers(&self.headers))
            .field("body_bytes", &self.body.as_ref().map(Vec::len))
            .field("auth", &self.auth)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl ApiRequest {
    /// `path` is relative to the API host, or an absolute URL that Airship supplied.
    pub fn new(method: Method, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            headers: Vec::new(),
            body: None,
            auth: Auth::App,
            timeout: None,
        }
    }

    pub fn get(path: impl Into<String>) -> Self {
        Self::new(Method::Get, path)
    }

    pub fn post(path: impl Into<String>) -> Self {
        Self::new(Method::Post, path)
    }

    pub fn put(path: impl Into<String>) -> Self {
        Self::new(Method::Put, path)
    }

    pub fn query(mut self, name: &str, value: impl ToString) -> Self {
        self.query.push((name.to_owned(), value.to_string()));
        self
    }

    /// Replaces any default header of the same name.
    pub fn header(mut self, name: &str, value: impl ToString) -> Self {
        self.headers
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
        self.headers.push((name.to_owned(), value.to_string()));
        self
    }

    pub fn auth(mut self, auth: Auth) -> Self {
        self.auth = auth;
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn json(mut self, body: &impl Serialize) -> Result<Self> {
        self.body = Some(serde_json::to_vec(body).map_err(|e| Error::InvalidValue(e.to_string()))?);
        Ok(self)
    }
}

/// Talks to the Airship device API.
#[derive(Clone)]
pub struct ApiClient {
    config: Arc<Config>,
    transport: Arc<dyn Transport>,
}

impl ApiClient {
    pub fn new(config: Arc<Config>, transport: Arc<dyn Transport>) -> Self {
        Self { config, transport }
    }

    /// Returns the response whatever its status is.
    pub async fn send(&self, request: ApiRequest) -> Result<HttpResponse> {
        self.transport.send(self.build(request)?).await
    }

    pub async fn send_ok(&self, request: ApiRequest) -> Result<HttpResponse> {
        self.send(request).await?.into_success()
    }

    pub async fn send_json<T: DeserializeOwned>(&self, request: ApiRequest) -> Result<T> {
        self.send_ok(request).await?.json()
    }

    fn build(&self, request: ApiRequest) -> Result<HttpRequest> {
        let mut url = self
            .config
            .site
            .api_url()
            .join(&request.path)
            .map_err(|e| Error::InvalidValue(e.to_string()))?;
        if request.auth == Auth::App && !self.config.site.trusts(&url) {
            return Err(Error::InvalidValue(format!(
                "refusing to send the app credential to {}",
                url.host_str().unwrap_or_default()
            )));
        }
        if !request.query.is_empty() {
            url.query_pairs_mut().extend_pairs(&request.query);
        }

        let mut headers = vec![("Accept".to_owned(), ACCEPT_V3.to_owned())];
        let app_key = || ("X-UA-Appkey".to_owned(), self.config.app_key.clone());
        match request.auth {
            Auth::App => match &self.config.credential {
                Credential::Token(token) => {
                    headers.push(app_key());
                    headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
                }
                Credential::Secret(secret) => {
                    let pair = STANDARD.encode(format!("{}:{secret}", self.config.app_key));
                    headers.push(("Authorization".to_owned(), format!("Basic {pair}")));
                }
            },
            Auth::Bearer(token) => {
                headers.push(app_key());
                headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
            }
            Auth::AppKeyOnly => headers.push(app_key()),
        }
        if request.body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        for (name, value) in request.headers {
            headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(&name));
            headers.push((name, value));
        }

        Ok(HttpRequest {
            method: request.method,
            url: url_string(url),
            headers,
            body: request.body,
            timeout: request.timeout.unwrap_or(self.config.request_timeout),
        })
    }
}

fn url_string(url: Url) -> String {
    url.into()
}
