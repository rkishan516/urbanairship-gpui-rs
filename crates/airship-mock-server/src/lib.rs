//! A local stand-in for the Airship device API.
//!
//! It keeps real state, so what a client registers can be read back, and it refuses every request
//! that differs from what the web SDK would send. Each refusal is answered with a 4xx that says
//! why and is kept in [`MockServer::violations`], which a client test asserts to be empty.
//!
//! ```
//! # tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(async {
//! use airship_mock_server::MockServer;
//!
//! let server = MockServer::start().await.unwrap();
//! server.fail_next("/api/web-channels", 1, 503);
//! // Point a client at server.url(), then:
//! assert_eq!(server.violations(), []);
//! # });
//! ```

mod audience;
mod autopush;
mod backend;
mod endpoint;
mod fixtures;
mod images;
mod log;
mod recording;
mod remote_data;
mod reply;
mod request;
mod scene;
mod schema;
mod script;
mod server;
mod state;
mod time;
mod webpush;

pub use audience::{AssociatedChannel, Attributes, Tags};
pub use log::{LoggedRequest, Violation};
pub use scene::{DEFAULT_SCENE_EVENT, NotAScene};
pub use server::PushError;
pub use state::{Channel, Contact, RestrictedChannel, RestrictedKind};

use backend::{Backend, Observer};
use parking_lot::Mutex;
use recording::{Recording, RecordingFile};
use request::Credentials;
use script::Action;
use serde_json::Value;
use state::State;
use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::runtime::{Builder, Handle};
use tokio::sync::{oneshot, watch};

/// A running server. Clones share it, and it stops when the last one is dropped.
///
/// It runs on a thread of its own, so it works under any async executor, or none.
#[derive(Clone)]
pub struct MockServer {
    running: Arc<Running>,
}

struct Running {
    backend: Arc<Backend>,
    http: reqwest::Client,
    runtime: Handle,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            // The thread only returns early by panicking, and the panic is already on stderr.
            let _ = thread.join();
        }
    }
}

/// Options for a server that differs from [`MockServer::start`].
pub struct MockServerBuilder {
    port: u16,
    credentials: Credentials,
    adopt_unknown_ids: bool,
    observer: Option<Observer>,
    recording: Option<RecordingFile>,
}

impl MockServerBuilder {
    /// The port on 127.0.0.1. The default, 0, picks a free one.
    pub fn port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    pub fn app_key(mut self, app_key: impl Into<String>) -> Self {
        self.credentials.app_key = app_key.into();
        self
    }

    /// The app token of bearer auth.
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.credentials.token = token.into();
        self
    }

    /// The app secret of basic auth.
    pub fn secret(mut self, secret: impl Into<String>) -> Self {
        self.credentials.secret = secret.into();
        self
    }

    /// Accepts channel and contact ids it never issued, for clients whose storage is older than
    /// this server. Off by default, because in a test an unknown id is a bug.
    pub fn adopt_unknown_ids(mut self, adopt: bool) -> Self {
        self.adopt_unknown_ids = adopt;
        self
    }

    /// Calls `observer` for every request as it is answered, on the server's thread.
    pub fn on_request(mut self, observer: impl Fn(&LoggedRequest) + Send + Sync + 'static) -> Self {
        self.observer = Some(Box::new(observer));
        self
    }

    /// Writes every request and its answer to `path`, one JSON line each, in the recording
    /// format of the parity tools. The file is created now, and a file that is there is emptied.
    /// The app token and the value of every `Authorization` header are left out of it.
    pub fn record_to(mut self, path: impl AsRef<Path>) -> io::Result<Self> {
        self.recording = Some(RecordingFile::create(path.as_ref())?);
        Ok(self)
    }

    pub async fn start(self) -> io::Result<MockServer> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, self.port))?;
        listener.set_nonblocking(true)?;
        let base_url = format!("http://{}", listener.local_addr()?);
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(io::Error::other)?;
        let recording = self.recording;
        let backend = Arc::new(Backend {
            state: Mutex::new(State::new(&base_url, self.adopt_unknown_ids)),
            base_url,
            recording: recording.map(|file| Recording::new(file, &self.credentials.token)),
            credentials: self.credentials,
            vapid: webpush::Vapid::fixed(),
            logged: watch::Sender::new(0),
            observer: self.observer,
        });

        let runtime = Builder::new_current_thread().enable_all().build()?;
        let handle = runtime.handle().clone();
        let router = server::router(backend.clone(), http.clone());
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("airship-mock-server".into())
            .spawn(move || {
                runtime.block_on(async {
                    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
                        return;
                    };
                    tokio::select! {
                        _ = stopped => {}
                        _ = axum::serve(listener, router) => {}
                    }
                });
            })?;
        Ok(MockServer {
            running: Arc::new(Running {
                backend,
                http,
                runtime: handle,
                stop: Some(stop),
                thread: Some(thread),
            }),
        })
    }
}

/// Starting it, and what a client needs to know to connect.
impl MockServer {
    /// Starts on a free port of 127.0.0.1 with the default credentials and remote data.
    pub async fn start() -> io::Result<Self> {
        Self::builder().start().await
    }

    pub fn builder() -> MockServerBuilder {
        MockServerBuilder {
            port: 0,
            credentials: Credentials {
                app_key: "mockAppKey000000000000".into(),
                token: "mock-app-token".into(),
                secret: "mock-app-secret".into(),
            },
            adopt_unknown_ids: false,
            observer: None,
            recording: None,
        }
    }

    /// Without a trailing slash, like `http://127.0.0.1:49152`.
    pub fn url(&self) -> &str {
        &self.backend().base_url
    }

    /// The autopush WebSocket.
    pub fn push_url(&self) -> String {
        format!("{}/_autopush", self.url().replacen("http", "ws", 1))
    }

    pub fn app_key(&self) -> &str {
        &self.backend().credentials.app_key
    }

    pub fn token(&self) -> &str {
        &self.backend().credentials.token
    }

    pub fn secret(&self) -> &str {
        &self.backend().credentials.secret
    }

    /// The key pushes are signed with, in unpadded base64url. The same in every run.
    pub fn vapid_public_key(&self) -> String {
        self.backend().vapid.public_key()
    }

    fn backend(&self) -> &Backend {
        &self.running.backend
    }

    fn read<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.backend().state.lock())
    }

    fn write<T>(&self, write: impl FnOnce(&mut State) -> T) -> T {
        write(&mut self.backend().state.lock())
    }
}

/// What clients have done so far.
impl MockServer {
    pub fn channel(&self, id: &str) -> Option<Channel> {
        self.read(|state| state.channels.get(id).cloned())
    }

    pub fn channels(&self) -> Vec<Channel> {
        self.read(|state| state.channels.values().cloned().collect())
    }

    pub fn contact(&self, id: &str) -> Option<Contact> {
        self.read(|state| state.contacts.get(id).cloned())
    }

    pub fn contacts(&self) -> Vec<Contact> {
        self.read(|state| state.contacts.values().cloned().collect())
    }

    /// Named user id to contact id.
    pub fn named_users(&self) -> BTreeMap<String, String> {
        self.read(State::named_users)
    }

    pub fn restricted_channels(&self) -> Vec<RestrictedChannel> {
        self.read(|state| state.restricted.values().cloned().collect())
    }

    /// Analytics events in arrival order, as sent to `/warp9/`.
    pub fn events(&self) -> Vec<Value> {
        self.read(|state| state.events.clone())
    }

    pub fn events_of_type(&self, kind: &str) -> Vec<Value> {
        let mut events = self.events();
        events.retain(|event| event["type"] == kind);
        events
    }

    /// Notification clicks and sessions, as sent to `/api/web-events`.
    pub fn web_events(&self) -> Vec<Value> {
        self.read(|state| state.web_events.clone())
    }

    /// The entries of every accepted `usage` array.
    pub fn metered_usage(&self) -> Vec<Value> {
        self.read(|state| state.metered_usage.clone())
    }

    /// Every request, accepted or not, except the server's own `/_mock/` controls.
    pub fn requests(&self) -> Vec<LoggedRequest> {
        self.read(|state| state.requests.clone())
    }

    /// `path` may use `*` for one whole segment.
    pub fn requests_to(&self, path: &str) -> Vec<LoggedRequest> {
        let mut requests = self.requests();
        requests.retain(|request| script::matches(path, &request.path));
        requests
    }

    /// Resolves once at least `count` requests to `path` have been answered. It has no time limit.
    pub async fn wait_for_requests(&self, path: &str, count: usize) -> Vec<LoggedRequest> {
        let mut logged = self.backend().logged.subscribe();
        loop {
            logged.borrow_and_update();
            let requests = self.requests_to(path);
            // The sender lives as long as this handle, so waiting cannot fail.
            if requests.len() >= count || logged.changed().await.is_err() {
                return requests;
            }
        }
    }

    /// Everything clients got wrong, oldest first.
    pub fn violations(&self) -> Vec<Violation> {
        self.read(|state| state.violations.clone())
    }

    pub fn clear_violations(&self) {
        self.write(|state| state.violations.clear());
    }
}

/// Making the server misbehave or answer differently.
///
/// A `path` may use `*` for one whole segment. Scripts apply only to valid requests, so a scripted
/// failure never hides a protocol violation.
impl MockServer {
    /// Answers the next `times` requests to `path` with `status`, without doing their work.
    pub fn fail_next(&self, path: &str, times: usize, status: u16) {
        self.write(|state| state.scripts.add(path, times, Action::fail(status)));
    }

    /// Like [`Self::fail_next`] with a body, for answers a client has to survive.
    pub fn respond_next(&self, path: &str, times: usize, status: u16, body: Value) {
        self.write(|state| {
            state
                .scripts
                .add(path, times, Action::Respond { status, body });
        });
    }

    /// Does the work of the next `times` requests at once, but holds the answers back.
    pub fn delay_next(&self, path: &str, times: usize, delay: Duration) {
        self.write(|state| state.scripts.add(path, times, Action::Delay(delay)));
    }

    /// Forgets all scripted answers and delays that have not been used.
    pub fn clear_scripts(&self) {
        self.write(|state| state.scripts.clear());
    }

    /// Replaces all app payloads. Each is `{"type", "timestamp", "data"}` and served as given.
    pub fn set_remote_data(&self, payloads: Vec<Value>) {
        self.write(|state| state.app_remote_data.replace(payloads));
    }

    /// Replaces the `data` of one app payload type, such as `feature_flags`.
    pub fn set_remote_data_payload(&self, kind: &str, data: Value) {
        self.write(|state| state.app_remote_data.replace_payload(kind, data));
    }

    /// Makes `scene` the only in-app automation of the app. It is shown each time the custom
    /// event `event` is tracked: no audience condition, no delay and no limit hold it back.
    /// `scene` is a message (`display_type` and `display`) or a layout (`presentation` and
    /// `view`), or an object that holds one of them as `in_app_message.message` or as `layout`.
    pub fn set_only_scene(&self, scene: Value, event: &str) -> Result<(), NotAScene> {
        let data = scene::only(scene, event)?;
        self.set_remote_data_payload("in_app_messages", data);
        Ok(())
    }

    /// Replaces the payloads served to one contact.
    pub fn set_contact_remote_data(&self, contact_id: &str, payloads: Vec<Value>) {
        self.write(|state| state.contact_remote_data_mut(contact_id).replace(payloads));
    }

    /// Sets the answer for a deferred flag and returns the URL to put in its payload.
    pub fn set_deferred_flag(&self, name: &str, response: Value) -> String {
        self.set_deferred(format!("/deferred/flags/{name}"), response)
    }

    /// Sets the answer for a deferred automation and returns the URL to put in its payload.
    pub fn set_deferred_automation(&self, name: &str, response: Value) -> String {
        self.set_deferred(format!("/deferred/automations/{name}"), response)
    }

    fn set_deferred(&self, path: String, response: Value) -> String {
        let url = format!("{}{path}", self.url());
        self.write(|state| state.deferred.insert(path, response));
        url
    }

    /// Sets the answer of the additional audience check, `{"allowed", "cache_seconds"}`.
    pub fn set_audience_check(&self, response: Value) {
        self.write(|state| state.audience_check = response);
    }

    /// The lifetime of contact tokens issued from now on. The default is an hour.
    pub fn set_contact_token_ttl(&self, ttl: Duration) {
        self.write(|state| state.contact_token_ttl = ttl);
    }

    /// Makes every contact token issued so far answer 401, as time would.
    pub fn expire_contact_tokens(&self) {
        self.write(State::expire_contact_tokens);
    }

    /// Adds a channel that a client can claim to have registered earlier.
    pub fn add_channel(&self, id: &str) {
        self.write(|state| state.add_channel(id));
    }

    /// Adds a contact, anonymous when `named_user_id` is `None`.
    pub fn add_contact(&self, id: &str, named_user_id: Option<&str>) {
        self.write(|state| state.add_contact(id, named_user_id.map(Into::into)));
    }

    /// Encrypts `payload` for a subscribed channel and posts it to its push endpoint.
    ///
    /// `channel_id` is filled in, and so is `send_id` when it is missing.
    pub async fn send_push(&self, channel_id: &str, payload: Value) -> Result<(), PushError> {
        let running = self.running.clone();
        let channel_id = channel_id.to_owned();
        let (backend, http) = (running.backend.clone(), running.http.clone());
        self.running
            .runtime
            .spawn(async move { server::send_push(&backend, &http, &channel_id, payload).await })
            .await
            .unwrap_or_else(|error| Err(PushError::Unreachable(error.to_string())))
    }
}
