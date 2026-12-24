//! A well-behaved client, and the bodies it sends.

use airship_mock_server::MockServer;
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};

pub const AT: &str = "2026-01-02T03:04:05";
pub const EVENT_ID: &str = "0b9ff0f4-5c4b-4d0c-9d3a-6a1a4d3c1f10";
pub const ACCEPT: &str = "application/vnd.urbanairship+json; version=3;";

pub struct TestClient {
    pub server: MockServer,
    pub http: Client,
}

/// The status and the JSON body, null when there was none.
pub type Answer = (u16, Value);

impl TestClient {
    pub async fn start() -> Self {
        Self::with(MockServer::start().await.unwrap())
    }

    pub fn with(server: MockServer) -> Self {
        let http = Client::builder().no_proxy().build().unwrap();
        Self { server, http }
    }

    /// Without any headers.
    pub fn bare(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.server.url()))
    }

    /// With app credentials and the usual headers.
    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.bare(method, path)
            .header("X-UA-Appkey", self.server.app_key())
            .header("Accept", ACCEPT)
            .bearer_auth(self.server.token())
    }

    pub async fn post(&self, path: &str, body: Value) -> Answer {
        answer(self.request(Method::POST, path).json(&body)).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Answer {
        answer(self.request(Method::PUT, path).json(&body)).await
    }

    pub async fn get(&self, path: &str) -> Answer {
        answer(self.request(Method::GET, path)).await
    }

    pub async fn register(&self) -> String {
        let (status, body) = self
            .post("/api/web-channels", registration(json!({})))
            .await;
        assert_eq!(status, 201, "{body}");
        body["channel_id"].as_str().unwrap().into()
    }

    pub async fn identify(&self, channel_id: &str, action: Value) -> Identity {
        let body = json!({ "device_info": { "device_type": "web" }, "action": action });
        let request = self
            .request(Method::POST, "/api/contacts/identify/v2_web")
            .header("X-UA-Channel-ID", channel_id)
            .json(&body);
        let (status, body) = answer(request).await;
        assert_eq!(status, 200, "{body}");
        Identity {
            contact_id: body["contact"]["contact_id"].as_str().unwrap().into(),
            is_anonymous: body["contact"]["is_anonymous"].as_bool().unwrap(),
            token: body["token"].as_str().unwrap().into(),
            expires_in: body["token_expires_in"].as_u64().unwrap(),
        }
    }

    /// Analytics as a channel sends them.
    pub async fn report(&self, channel_id: &str, events: Value) -> Answer {
        let request = self
            .bare(Method::POST, "/warp9/")
            .bearer_auth(self.server.token())
            .header("X-UA-Appkey", self.server.app_key())
            .header("Accept", "application/json")
            .header("X-UA-Channel-ID", channel_id)
            .header("X-UA-Device-Family", "web")
            .header("X-UA-Sent-At", "1767323045.123")
            .json(&events);
        answer(request).await
    }

    pub fn assert_no_violations(&self) {
        assert_eq!(self.server.violations(), []);
    }
}

pub struct Identity {
    pub contact_id: String,
    pub is_anonymous: bool,
    pub token: String,
    pub expires_in: u64,
}

pub async fn answer(request: RequestBuilder) -> Answer {
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    let text = response.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or_default())
}

/// A channel registration, with `extra` merged into its `channel` object.
pub fn registration(extra: Value) -> Value {
    let mut channel = json!({
        "device_type": "web",
        "opt_in": false,
        "timezone": "Europe/Berlin",
        "locale_country": "DE",
        "locale_language": "de",
        "web": { "web_sdk_version": "2.25.2" }
    });
    for (name, value) in extra.as_object().unwrap() {
        channel[name] = value.clone();
    }
    json!({ "channel": channel })
}

/// An analytics event of `kind`, with `members` merged into its data.
pub fn event(kind: &str, channel_id: &str, members: Value) -> Value {
    let mut data = json!({
        "source": "urban-airship",
        "device": { "channel_id": channel_id },
        "locale": { "language": "de", "country": "DE" }
    });
    for (name, value) in members.as_object().unwrap() {
        data[name] = value.clone();
    }
    json!({ "event_id": EVENT_ID, "time": "1767323045.123", "type": kind, "data": data })
}
