//! Every request the SDK makes and the answer to it, taken at the SDK's transport seam.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

use airship::{Error, Transport};
use airship_core::{HttpRequest, HttpResponse, Method};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Map, Value, json};
use url::Url;

use super::{
    out::{Lines, Output},
    secret::Secret,
};

pub const FILE: &str = "requests.jsonl";
const RECORDER: &str = "gpui";
const REDACTED: &str = "<redacted>";
const STILL_OPEN: &str = "no answer by the end of the run";
/// Where the server lists what the project has set up.
const LISTINGS: [&str; 2] = ["/api/remote-data/app/", "/api/remote-data-contact/"];
/// The paths that end with the id of a contact, up to that id.
const ABOUT_A_CONTACT: [&str; 5] = [
    "/api/contacts/",
    "/api/contacts/associated_types/",
    "/api/contacts/disassociate/",
    "/api/remote-data-contact/web/",
    "/api/subscription_lists/contacts/",
];

/// The clock of a run. Every time in the output is in its milliseconds.
#[derive(Clone, Copy)]
pub struct Stopwatch(Instant);

impl Stopwatch {
    pub fn start() -> Self {
        Self(Instant::now())
    }

    pub fn ms(self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// A transport that writes down what passes through it.
#[derive(Clone)]
pub struct Recorder(Arc<Inner>);

struct Inner {
    sender: Arc<dyn Transport>,
    watch: Stopwatch,
    secret: Secret,
    state: Mutex<State>,
}

struct State {
    /// Gone once the recording is closed.
    file: Option<Lines>,
    /// Requests whose lines are not written yet, by `seq`. A line waits for those before it,
    /// so that the file is in the order the requests started.
    waiting: BTreeMap<u64, Entry>,
    exchanges: Vec<Exchange>,
    listings: Vec<Listing>,
    in_flight: usize,
    last_activity: Instant,
    refused: u64,
    failure: Option<String>,
}

struct Entry {
    line: Line,
    is_answered: bool,
}

/// One line of the recording. The members and their order are the format.
#[derive(Serialize)]
struct Line {
    seq: u64,
    t_ms: u64,
    recorder: &'static str,
    method: &'static str,
    url: String,
    path: String,
    query: Map<String, Value>,
    headers: Map<String, Value>,
    body: Value,
    status: Option<u16>,
    response_headers: Map<String, Value>,
    response_body: Value,
}

/// A request in short, for the table of steps.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Exchange {
    pub seq: u64,
    pub t_ms: u64,
    pub method: &'static str,
    pub path: String,
    /// Absent until the answer came, and for good when none did.
    pub status: Option<u16>,
    /// Why no answer came.
    pub error: Option<String>,
}

/// Remote data as the server sent it.
#[derive(Clone)]
pub struct Listing {
    pub seq: u64,
    pub path: String,
    pub body: Vec<u8>,
}

impl Recorder {
    /// `watch` should have started just now: `t_ms` counts from the start of the recorder.
    pub fn new(
        sender: Arc<dyn Transport>,
        output: &Output,
        watch: Stopwatch,
    ) -> Result<Self, String> {
        Ok(Self(Arc::new(Inner {
            sender,
            watch,
            secret: output.secret(),
            state: Mutex::new(State {
                file: Some(output.lines(FILE)?),
                waiting: BTreeMap::new(),
                exchanges: Vec::new(),
                listings: Vec::new(),
                in_flight: 0,
                last_activity: Instant::now(),
                refused: 0,
                failure: None,
            }),
        })))
    }

    /// How many requests have started.
    pub fn started(&self) -> u64 {
        self.0.state.lock().exchanges.len() as u64
    }

    pub fn in_flight(&self) -> usize {
        self.0.state.lock().in_flight
    }

    /// For how long no request has started or ended. `None` while one is in flight.
    pub fn quiet(&self) -> Option<Duration> {
        let state = self.0.state.lock();
        (state.in_flight == 0).then(|| state.last_activity.elapsed())
    }

    /// The requests so far, in the order they started.
    pub fn exchanges(&self) -> Vec<Exchange> {
        self.0.state.lock().exchanges.clone()
    }

    pub fn listings(&self) -> Vec<Listing> {
        self.0.state.lock().listings.clone()
    }

    /// Requests that were turned away because the recording was closed.
    pub fn refused(&self) -> u64 {
        self.0.state.lock().refused
    }

    /// One for the caller, and one for everything else that can still send through this.
    pub fn holders(&self) -> usize {
        Arc::strong_count(&self.0)
    }

    /// Writes the lines of the requests that are still without an answer and closes the file.
    /// From here on nothing is sent: a request that cannot be recorded is refused.
    pub fn finish(&self) -> Result<(), String> {
        let mut state = self.0.state.lock();
        if let Some(mut file) = state.file.take() {
            for (seq, entry) in std::mem::take(&mut state.waiting) {
                if !entry.is_answered
                    && let Some(exchange) = state.exchange(seq)
                {
                    exchange.error = Some(STILL_OPEN.to_owned());
                }
                if let Err(error) = file.push(&entry.line) {
                    state.failure.get_or_insert(error);
                }
            }
        }
        match &state.failure {
            Some(error) => Err(format!("cannot write {FILE}: {error}")),
            None => Ok(()),
        }
    }

    fn begin(&self, request: &HttpRequest) -> Option<Flight> {
        let mut state = self.0.state.lock();
        if state.file.is_none() {
            state.refused += 1;
            return None;
        }
        let seq = state.exchanges.len() as u64 + 1;
        let line = self.line(seq, request);
        state.exchanges.push(Exchange {
            seq,
            t_ms: line.t_ms,
            method: line.method,
            path: line.path.clone(),
            status: None,
            error: None,
        });
        state.waiting.insert(
            seq,
            Entry {
                line,
                is_answered: false,
            },
        );
        state.in_flight += 1;
        state.last_activity = Instant::now();
        Some(Flight {
            recorder: self.clone(),
            seq,
            has_landed: false,
        })
    }

    fn line(&self, seq: u64, request: &HttpRequest) -> Line {
        let (path, query) = match Url::parse(&request.url) {
            Ok(url) => {
                let pairs = url.query_pairs();
                let query = pairs.map(|(name, value)| (name.into_owned(), json!(value)));
                (url.path().to_owned(), query.collect())
            }
            Err(_) => (String::new(), Map::new()),
        };
        let headers = headers(&request.headers);
        let in_header = headers.get("x-ua-contact-id").and_then(Value::as_str);
        for id in contact_in(&path).into_iter().chain(in_header) {
            self.0.secret.learn_contact_id(id);
        }
        Line {
            seq,
            t_ms: self.0.watch.ms(),
            recorder: RECORDER,
            method: match request.method {
                Method::Get => "GET",
                Method::Post => "POST",
                Method::Put => "PUT",
                Method::Delete => "DELETE",
            },
            url: request.url.clone(),
            path,
            query,
            headers,
            body: self.body(request.body.as_deref().unwrap_or_default()),
            status: None,
            response_headers: Map::new(),
            response_body: Value::Null,
        }
    }

    fn end(&self, seq: u64, answer: Result<&HttpResponse, String>) {
        let answered = answer.as_ref().ok().map(|response| {
            self.learn_contact_token(&response.body);
            (headers(&response.headers), self.body(&response.body))
        });
        let status = answer.as_ref().ok().map(|response| response.status);
        let mut guard = self.0.state.lock();
        let state = &mut *guard;
        state.in_flight = state.in_flight.saturating_sub(1);
        state.last_activity = Instant::now();
        // Closed before the answer came: the recording has this request as one without an answer.
        let Some(entry) = state.waiting.get_mut(&seq) else {
            return;
        };
        entry.is_answered = true;
        entry.line.status = status;
        if let Some((headers, body)) = answered {
            entry.line.response_headers = headers;
            entry.line.response_body = body;
        }
        if let (Some(200), Ok(response)) = (status, &answer)
            && LISTINGS.iter().any(|it| entry.line.path.starts_with(it))
        {
            state.listings.push(Listing {
                seq,
                path: entry.line.path.clone(),
                body: response.body.clone(),
            });
        }
        if let Some(exchange) = state.exchange(seq) {
            exchange.status = status;
            exchange.error = answer.err();
        }
        state.write_answered();
    }

    /// The server issues a contact its own token, which opens that contact's data just as the
    /// SDK token opens the app's. It is taken out of everything written from here on.
    fn learn_contact_token(&self, answer: &[u8]) {
        let token = serde_json::from_slice::<Value>(answer)
            .ok()
            .and_then(|answer| Some(answer.get("token")?.as_str()?.to_owned()));
        if let Some(token) = token {
            self.0.secret.learn_contact_token(&token);
        }
    }

    /// Learns every `contact_id` in a body, however deep it is.
    fn learn_contacts(&self, body: &Value) {
        match body {
            Value::Object(members) => {
                for (name, value) in members {
                    match value {
                        Value::String(id) if name == "contact_id" => {
                            self.0.secret.learn_contact_id(id);
                        }
                        _ => self.learn_contacts(value),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| self.learn_contacts(item)),
            _ => {}
        }
    }

    /// JSON as it is, other text as `text`, anything else as `base64`.
    fn body(&self, bytes: &[u8]) -> Value {
        if bytes.is_empty() {
            return Value::Null;
        }
        if let Ok(value) = serde_json::from_slice(bytes) {
            self.learn_contacts(&value);
            return value;
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => json!({ "text": text }),
            // Cleaned here, because the cleaner of the file cannot see into the encoding.
            Err(_) => json!({ "base64": STANDARD.encode(self.0.secret.clean_bytes(bytes)) }),
        }
    }
}

impl State {
    fn exchange(&mut self, seq: u64) -> Option<&mut Exchange> {
        let index = usize::try_from(seq).ok()?.checked_sub(1)?;
        self.exchanges.get_mut(index)
    }

    /// Writes the lines at the front that have their answer.
    fn write_answered(&mut self) {
        while let Some(first) = self.waiting.first_entry() {
            if !first.get().is_answered {
                break;
            }
            let entry = first.remove();
            let written = match &mut self.file {
                Some(file) => file.push(&entry.line),
                None => Ok(()),
            };
            if let Err(error) = written {
                self.failure.get_or_insert(error);
            }
        }
    }
}

/// The id in the path of a request about one contact.
fn contact_in(path: &str) -> Option<&str> {
    ABOUT_A_CONTACT
        .iter()
        .filter_map(|it| path.strip_prefix(it))
        .find(|rest| !rest.contains('/'))
}

/// Names in lower case, and no credentials. A name that comes twice has its values joined.
fn headers(headers: &[(String, String)]) -> Map<String, Value> {
    let mut named = Map::new();
    for (name, value) in headers {
        let name = name.to_ascii_lowercase();
        let value = match (name.as_str(), named.get(&name).and_then(Value::as_str)) {
            ("authorization", _) => REDACTED.to_owned(),
            (_, Some(earlier)) => format!("{earlier}, {value}"),
            (_, None) => value.clone(),
        };
        named.insert(name, Value::String(value));
    }
    named
}

/// A request on its way. One that is dropped never gets an answer, and is recorded as such.
struct Flight {
    recorder: Recorder,
    seq: u64,
    has_landed: bool,
}

impl Flight {
    fn land(mut self, answer: &Result<HttpResponse, Error>) {
        self.has_landed = true;
        let answer = answer.as_ref().map_err(ToString::to_string);
        self.recorder.end(self.seq, answer);
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        if !self.has_landed {
            let given_up = "the SDK gave the request up".to_owned();
            self.recorder.end(self.seq, Err(given_up));
        }
    }
}

#[async_trait]
impl Transport for Recorder {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        let Some(flight) = self.begin(&request) else {
            return Err(Error::Shutdown);
        };
        let answer = self.0.sender.send(request).await;
        flight.land(&answer);
        answer
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use tokio::sync::Notify;

    use super::*;

    const TOKEN: &str = "recorderToken0123456789";

    /// Answers `/slow` only when told to, and nothing under `/down`.
    #[derive(Default)]
    struct Server {
        release: Notify,
        seen: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Transport for Server {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
            let url = Url::parse(&request.url).unwrap();
            self.seen.lock().push(url.path().to_owned());
            match url.path() {
                "/slow" => self.release.notified().await,
                "/down" => return Err(Error::Network("connection refused".into())),
                "/never" => std::future::pending().await,
                _ => {}
            }
            let (kind, body) = match url.path() {
                "/text" => ("text/plain", b"plain words".to_vec()),
                "/bytes" => (
                    "application/octet-stream",
                    [&[0xff][..], TOKEN.as_bytes()].concat(),
                ),
                "/empty" => ("text/plain", Vec::new()),
                "/api/contacts/identify/v2_web" => {
                    let contact = json!({"contact_id": "id-in-the-answer-1"});
                    let token = "contact-token-0123456789abcdef";
                    let answer = json!({"contact": contact, "token": token});
                    ("application/json", answer.to_string().into_bytes())
                }
                _ => ("application/json", br#"{"ok":true}"#.to_vec()),
            };
            Ok(HttpResponse {
                status: 200,
                headers: vec![
                    ("Content-Type".into(), kind.into()),
                    ("Set-Cookie".into(), "a=1".into()),
                    ("Set-Cookie".into(), "b=2".into()),
                ],
                body,
            })
        }
    }

    struct Bench {
        dir: tempfile::TempDir,
        server: Arc<Server>,
        recorder: Recorder,
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let secret = Secret::default();
            secret.learn_token(TOKEN);
            let output = Output::prepare(dir.path(), secret).unwrap();
            let server = Arc::new(Server::default());
            let recorder = Recorder::new(server.clone(), &output, Stopwatch::start()).unwrap();
            Self {
                dir,
                server,
                recorder,
            }
        }

        fn request(method: Method, url: &str, body: Option<&[u8]>) -> HttpRequest {
            HttpRequest {
                method,
                url: format!("https://example.com{url}"),
                headers: vec![
                    ("X-UA-Appkey".into(), "app-key".into()),
                    ("Authorization".into(), format!("Bearer {TOKEN}")),
                ],
                body: body.map(<[u8]>::to_vec),
                timeout: Duration::from_secs(5),
            }
        }

        async fn get(&self, url: &str) -> Result<HttpResponse, Error> {
            let request = Self::request(Method::Get, url, None);
            self.recorder.send(request).await
        }

        fn text(&self) -> String {
            fs::read_to_string(self.dir.path().join(FILE)).unwrap()
        }

        fn lines(&self) -> Vec<Value> {
            let text = self.text();
            text.lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }
    }

    #[tokio::test]
    async fn a_line_has_the_members_of_the_format_in_their_order() {
        let bench = Bench::new();
        let body = br#"{"tags":{"set":{"device":["desktop"]}}}"#;
        let request = Bench::request(Method::Put, "/api/a%20b/?x=1&y=two%20words&x=3", Some(body));

        let answer = bench.recorder.send(request).await.unwrap();

        assert_eq!(answer.status, 200);
        let line = &bench.lines()[0];
        let names: Vec<&String> = line.as_object().unwrap().keys().collect();
        assert_eq!(
            names,
            [
                "seq",
                "t_ms",
                "recorder",
                "method",
                "url",
                "path",
                "query",
                "headers",
                "body",
                "status",
                "response_headers",
                "response_body"
            ]
        );
        assert_eq!(line["seq"], 1);
        assert_eq!(line["recorder"], "gpui");
        assert_eq!(line["method"], "PUT");
        assert_eq!(
            line["url"],
            "https://example.com/api/a%20b/?x=1&y=two%20words&x=3"
        );
        assert_eq!(line["path"], "/api/a%20b/");
        assert_eq!(line["query"], json!({"x": "3", "y": "two words"}));
        assert_eq!(
            line["headers"],
            json!({"x-ua-appkey": "app-key", "authorization": "<redacted>"})
        );
        assert_eq!(
            line["body"],
            json!({"tags": {"set": {"device": ["desktop"]}}})
        );
        assert_eq!(line["status"], 200);
        assert_eq!(
            line["response_headers"],
            json!({"content-type": "application/json", "set-cookie": "a=1, b=2"})
        );
        assert_eq!(line["response_body"], json!({"ok": true}));
    }

    #[tokio::test]
    async fn a_body_is_json_text_bytes_or_nothing() {
        let bench = Bench::new();

        bench.get("/text").await.unwrap();
        bench.get("/bytes").await.unwrap();
        bench.get("/empty").await.unwrap();
        let words = Bench::request(Method::Post, "/ok", Some(b"not json"));
        bench.recorder.send(words).await.unwrap();

        let lines = bench.lines();
        assert_eq!(lines[0]["response_body"], json!({"text": "plain words"}));
        let cleaned = [&[0xff][..], b"<token>"].concat();
        assert_eq!(
            lines[1]["response_body"],
            json!({"base64": STANDARD.encode(cleaned)})
        );
        assert_eq!(lines[2]["response_body"], Value::Null);
        assert_eq!(lines[2]["body"], Value::Null);
        assert_eq!(lines[3]["body"], json!({"text": "not json"}));
        assert!(!bench.text().contains(TOKEN));
    }

    #[tokio::test]
    async fn lines_are_in_the_order_the_requests_started() {
        let bench = Bench::new();

        let (slow, fast) = tokio::join!(bench.get("/slow"), async {
            let fast = bench.get("/fast").await;
            // The later request has its answer, and its line waits for the earlier one.
            assert_eq!(bench.lines().len(), 0);
            assert_eq!(bench.recorder.in_flight(), 1);
            assert_eq!(bench.recorder.quiet(), None);
            bench.server.release.notify_one();
            fast
        });

        assert!(slow.is_ok() && fast.is_ok());
        let paths: Vec<Value> = bench.lines().iter().map(|it| it["path"].clone()).collect();
        assert_eq!(paths, ["/slow", "/fast"]);
        assert_eq!(bench.lines()[1]["seq"], 2);
        assert!(bench.recorder.quiet().is_some());
        assert_eq!(bench.recorder.started(), 2);
    }

    #[tokio::test]
    async fn a_request_without_an_answer_is_a_line_without_a_status() {
        let bench = Bench::new();

        let failed = bench.get("/down").await;
        let given_up = tokio::time::timeout(Duration::from_millis(20), bench.get("/never")).await;

        assert!(matches!(failed, Err(Error::Network(_))));
        assert!(given_up.is_err());
        let lines = bench.lines();
        assert_eq!(lines.len(), 2);
        for line in &lines {
            assert_eq!(line["status"], Value::Null);
            assert_eq!(line["response_headers"], json!({}));
            assert_eq!(line["response_body"], Value::Null);
        }
        let exchanges = bench.recorder.exchanges();
        assert!(
            exchanges[0]
                .error
                .as_deref()
                .unwrap()
                .contains("connection refused")
        );
        assert_eq!(
            exchanges[1].error.as_deref(),
            Some("the SDK gave the request up")
        );
        assert_eq!(bench.recorder.in_flight(), 0);
    }

    #[tokio::test]
    async fn closing_writes_what_is_still_open_and_refuses_what_comes_after() {
        let bench = Bench::new();
        let recorder = bench.recorder.clone();
        let open = tokio::spawn(async move {
            let request = Bench::request(Method::Get, "/never", None);
            recorder.send(request).await
        });
        while bench.recorder.started() == 0 {
            tokio::task::yield_now().await;
        }

        bench.recorder.finish().unwrap();
        let late = bench.get("/late").await;

        assert!(matches!(late, Err(Error::Shutdown)));
        assert_eq!(bench.recorder.refused(), 1);
        assert_eq!(*bench.server.seen.lock(), ["/never"]);
        let lines = bench.lines();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["path"], "/never");
        assert_eq!(lines[0]["status"], Value::Null);
        open.abort();
        let _ = open.await;
        assert_eq!(bench.lines().len(), 1);
        let exchanges = bench.recorder.exchanges();
        let why = "no answer by the end of the run";
        assert_eq!(exchanges[0].error.as_deref(), Some(why));
    }

    #[tokio::test]
    async fn the_token_of_a_contact_is_taken_out_from_its_own_answer_on() {
        let bench = Bench::new();

        bench.get("/api/contacts/identify/v2_web").await.unwrap();
        let mut next = Bench::request(Method::Get, "/api/subscription-lists", None);
        next.url.push_str("?token=contact-token-0123456789abcdef");
        bench.recorder.send(next).await.unwrap();

        let lines = bench.lines();
        assert_eq!(lines[0]["response_body"]["token"], "<contact-token>");
        assert_eq!(lines[1]["query"]["token"], "<contact-token>");
        assert!(!bench.text().contains("contact-token-"));
    }

    #[tokio::test]
    async fn the_path_of_a_request_does_not_tell_the_contact() {
        let bench = Bench::new();

        for (index, path) in ABOUT_A_CONTACT.iter().enumerate() {
            let url = format!("{path}id-of-the-contact-{index}");
            bench.get(&url).await.unwrap();
        }
        let identify = "/api/contacts/identify/v2_web";
        bench.get(identify).await.unwrap();

        let lines = bench.lines();
        for (index, path) in ABOUT_A_CONTACT.iter().enumerate() {
            let path = format!("{path}<contact-{}>", index + 1);
            assert_eq!(lines[index]["path"], path);
            assert_eq!(lines[index]["url"], format!("https://example.com{path}"));
        }
        assert_eq!(lines[5]["path"], identify);
        assert!(!bench.text().contains("id-of-the-contact"));
    }

    #[tokio::test]
    async fn neither_a_header_nor_a_body_tells_the_contact() {
        let bench = Bench::new();
        let post = async |url: &str, header: &str, body: &[u8]| {
            let mut request = Bench::request(Method::Post, url, Some(body));
            let header = ("X-UA-Contact-ID".to_owned(), header.to_owned());
            request.headers.push(header);
            bench.recorder.send(request).await.unwrap();
        };

        post("/a", "id-in-the-header-1", b"").await;
        let nested = br#"{"usage":[{"by":{"contact_id":"id-in-the-body-01"}}]}"#;
        post("/b", "", nested).await;
        // Bytes are encoded, and the cleaner of the file cannot see into that.
        post("/c", "id-in-the-bytes-1", b"\xffid-in-the-bytes-1").await;
        bench.get("/api/contacts/identify/v2_web").await.unwrap();

        let lines = bench.lines();
        assert_eq!(lines[0]["headers"]["x-ua-contact-id"], "<contact-1>");
        assert_eq!(
            lines[1]["body"]["usage"],
            json!([{"by": {"contact_id": "<contact-2>"}}])
        );
        let cleaned = STANDARD.encode(b"\xff<contact-3>");
        assert_eq!(lines[2]["body"], json!({"base64": cleaned}));
        let contact = &lines[3]["response_body"]["contact"];
        assert_eq!(contact["contact_id"], "<contact-4>");
        assert!(!bench.text().contains("id-in-the"));
    }

    #[tokio::test]
    async fn remote_data_is_kept_as_it_came() {
        let bench = Bench::new();

        bench
            .get("/api/remote-data/app/key/web/?sdk_version=1")
            .await
            .unwrap();
        bench.get("/api/other").await.unwrap();
        bench
            .get("/api/remote-data/deferred/key/web/one-message")
            .await
            .unwrap();

        let listings = bench.recorder.listings();
        assert_eq!(listings.len(), 1);
        assert_eq!(listings[0].seq, 1);
        assert_eq!(listings[0].path, "/api/remote-data/app/key/web/");
        assert_eq!(listings[0].body, br#"{"ok":true}"#);
    }
}
