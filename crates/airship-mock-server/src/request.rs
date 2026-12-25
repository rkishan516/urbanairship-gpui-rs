//! One incoming request, and the checks that do not depend on its body's schema.

use crate::endpoint::{Auth, Endpoint};
use crate::reply::Rejection;
use crate::schema::{is_epoch_seconds, validate};
use crate::state::State;
use crate::time::parse_http_date;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

/// The app credentials the server accepts.
#[derive(Clone, Debug)]
pub struct Credentials {
    pub app_key: String,
    pub token: String,
    pub secret: String,
}

pub struct Request {
    pub method: String,
    /// The path and the query as the client sent them.
    pub target: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    /// Names are lowercase.
    pub headers: Vec<(String, String)>,
    pub raw_body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    fn query_value(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body as it goes into the log.
    pub fn body_for_log(&self) -> Value {
        if self.raw_body.is_empty() {
            return Value::Null;
        }
        serde_json::from_slice(&self.raw_body)
            .unwrap_or_else(|_| String::from_utf8_lossy(&self.raw_body).into())
    }

    /// Checks the whole request against `endpoint` and returns its body, null for a GET.
    pub fn check(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        state: &State,
    ) -> Result<Value, Rejection> {
        match endpoint.auth() {
            Auth::App => self.check_app_auth(credentials)?,
            Auth::Contact(id) => state.check_contact_token(self.bearer()?, id)?,
        }
        if let Endpoint::AppRemoteData(app_key) = endpoint
            && *app_key != credentials.app_key
        {
            let reason = format!("unknown app key \"{app_key}\" in the path");
            return Err(Rejection::violation(404, reason));
        }
        self.check_accept(endpoint)?;

        let mut reasons = self.header_problems(endpoint, credentials, state);
        reasons.extend(self.query_problems(endpoint));
        if !reasons.is_empty() {
            return Err(Rejection::violations(400, reasons));
        }
        self.check_body(endpoint)
    }

    fn bearer(&self) -> Result<&str, Rejection> {
        self.header("authorization")
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(|| Rejection::violation(401, "missing \"Authorization: Bearer\" header"))
    }

    fn check_app_auth(&self, credentials: &Credentials) -> Result<(), Rejection> {
        let Credentials {
            app_key,
            token,
            secret,
        } = credentials;
        if let Some(basic) = self
            .header("authorization")
            .and_then(|value| value.strip_prefix("Basic "))
        {
            if basic != STANDARD.encode(format!("{app_key}:{secret}")) {
                return Err(Rejection::violation(401, "wrong app key or secret"));
            }
            return Ok(());
        }
        if self.bearer()? != token {
            return Err(Rejection::violation(
                401,
                "the bearer token is not the app token",
            ));
        }
        if self.header("x-ua-appkey").is_none() {
            return Err(Rejection::violation(
                401,
                "bearer auth needs an X-UA-Appkey header",
            ));
        }
        Ok(())
    }

    fn check_accept(&self, endpoint: &Endpoint) -> Result<(), Rejection> {
        let parts = |value: &str| {
            value
                .split(';')
                .map(|part| part.trim().to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
        };
        let expected = endpoint.accept();
        let sent = self.header("accept").unwrap_or_default();
        if parts(sent) != parts(expected) {
            let reason = format!("expected \"Accept: {expected}\", got \"{sent}\"");
            return Err(Rejection::violation(406, reason));
        }
        Ok(())
    }

    fn header_problems(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        state: &State,
    ) -> Vec<String> {
        let mut problems = Vec::new();
        for name in endpoint.required_headers() {
            if self.header(name).is_none() {
                problems.push(format!("missing header {name}"));
            }
        }
        for (index, (name, _)) in self.headers.iter().enumerate() {
            if self.headers[..index].iter().any(|(seen, _)| seen == name) {
                problems.push(format!("header {name} is sent twice"));
            }
        }
        let known_id = |known: bool| known || state.adopt_unknown_ids;
        for (name, value) in &self.headers {
            let Some(suffix) = name.strip_prefix("x-ua-") else {
                continue;
            };
            let problem = match suffix {
                "appkey" if *value != credentials.app_key => "is not this app's key",
                "channel-id" if !known_id(state.channels.contains_key(value)) => {
                    "names an unknown channel"
                }
                "contact-id"
                    if !known_id(
                        state.contacts.contains_key(value)
                            || matches!(endpoint, Endpoint::Analytics)
                                && state.local_contact_ids.contains(value),
                    ) =>
                {
                    "names an unknown contact"
                }
                "device-family" if value != "web" => "must be \"web\"",
                "sent-at" if !is_epoch_seconds(value) => "must look like \"1767323045.123\"",
                "appkey" | "channel-id" | "contact-id" | "device-family" | "sent-at" => continue,
                _ => "is not a header this API knows",
            };
            problems.push(format!("header {name}: \"{value}\" {problem}"));
        }
        if let Some(date) = self.header("if-modified-since") {
            if !endpoint.is_remote_data() {
                problems.push("if-modified-since only applies to remote data".into());
            } else if parse_http_date(date).is_none() {
                problems.push(format!("if-modified-since: \"{date}\" is not an HTTP date"));
            }
        }
        problems
    }

    fn query_problems(&self, endpoint: &Endpoint) -> Vec<String> {
        let mut problems = Vec::new();
        let allowed: &[&str] = if endpoint.is_remote_data() {
            &["sdk_version", "random_value", "language", "country"]
        } else {
            &[]
        };
        for (name, _) in &self.query {
            if !allowed.contains(&name.as_str()) {
                problems.push(format!("unknown query parameter \"{name}\""));
            }
        }
        if endpoint.is_remote_data() {
            if self.query_value("sdk_version").is_none_or(str::is_empty) {
                problems.push("missing query parameter \"sdk_version\"".into());
            }
            let random = self.query_value("random_value").unwrap_or_default();
            if random.parse::<u64>().is_err() {
                problems.push("query parameter \"random_value\" must be an integer".into());
            }
            if self.query_value("language").is_some() != self.query_value("country").is_some() {
                problems.push("\"language\" and \"country\" are only sent together".into());
            }
        }
        problems
    }

    fn check_body(&self, endpoint: &Endpoint) -> Result<Value, Rejection> {
        let Some(check) = endpoint.check_body() else {
            return if self.raw_body.is_empty() {
                Ok(Value::Null)
            } else {
                Err(Rejection::violation(400, "a GET takes no body"))
            };
        };
        let content_type = self.header("content-type").unwrap_or_default();
        let media_type = content_type.split(';').next().unwrap_or_default().trim();
        if !media_type.eq_ignore_ascii_case("application/json") {
            let reason = format!("expected Content-Type application/json, got \"{content_type}\"");
            return Err(Rejection::violation(415, reason));
        }
        let body = serde_json::from_slice(&self.raw_body)
            .map_err(|error| Rejection::violation(400, format!("body is not JSON: {error}")))?;
        let problems = validate(&body, check);
        if problems.is_empty() {
            Ok(body)
        } else {
            Err(Rejection::violations(400, problems))
        }
    }
}
