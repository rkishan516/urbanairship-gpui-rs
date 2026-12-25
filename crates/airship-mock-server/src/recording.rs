//! The recording of `--record`: one JSON line per request, in the format the parity tools share.

use crate::reply::Reply;
use crate::request::Request;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

const TOKEN_PLACEHOLDER: &str = "<token>";
const REDACTED: &str = "<redacted>";

/// An open recording file, before it is known which token it must not hold.
pub struct RecordingFile {
    file: File,
    started: Instant,
}

impl RecordingFile {
    /// Creates `path`, or empties it.
    pub fn create(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: File::create(path)?,
            started: Instant::now(),
        })
    }
}

pub struct Recording {
    sink: Mutex<Sink>,
    started: Instant,
    /// Every way the app token can be spelt in a line, longest first.
    token_spellings: Vec<String>,
}

struct Sink {
    file: File,
    lines: u64,
}

/// Which way a message of the push service went.
#[derive(Clone, Copy)]
pub enum Direction {
    In,
    Out,
}

#[derive(Serialize)]
struct Line<'a> {
    seq: u64,
    t_ms: u64,
    recorder: &'static str,
    method: &'a str,
    url: String,
    path: &'a str,
    query: Map<String, Value>,
    headers: Map<String, Value>,
    body: Value,
    status: Option<u16>,
    response_headers: Map<String, Value>,
    response_body: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction: Option<&'static str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    violations: &'a [String],
}

impl Recording {
    pub fn new(file: RecordingFile, token: &str) -> Self {
        Self {
            sink: Mutex::new(Sink {
                file: file.file,
                lines: 0,
            }),
            started: file.started,
            token_spellings: spellings(token),
        }
    }

    /// Writes the line of one HTTP request and its answer.
    pub fn request(&self, base_url: &str, request: &Request, reply: &Reply, violations: &[String]) {
        let mut query = Map::new();
        for (name, value) in &request.query {
            query.insert(name.clone(), value.as_str().into());
        }
        self.write(|seq, t_ms| Line {
            seq,
            t_ms,
            recorder: "mock",
            method: &request.method,
            url: format!("{base_url}{}", request.target),
            path: &request.path,
            query,
            headers: headers(
                request
                    .headers
                    .iter()
                    .map(|(name, value)| (&**name, &**value)),
            ),
            body: body(&request.raw_body),
            status: Some(reply.status),
            response_headers: headers(reply.headers.iter().map(|(name, value)| (*name, &**value))),
            response_body: body(&reply.body),
            direction: None,
            violations,
        });
    }

    /// Writes the line of one message of the push service's socket at `url`.
    pub fn socket_message(&self, url: &str, path: &str, direction: Direction, message: &Value) {
        self.write(|seq, t_ms| Line {
            seq,
            t_ms,
            recorder: "mock",
            method: "WS",
            url: url.into(),
            path,
            query: Map::new(),
            headers: Map::new(),
            body: message.clone(),
            status: None,
            response_headers: Map::new(),
            response_body: Value::Null,
            direction: Some(match direction {
                Direction::In => "in",
                Direction::Out => "out",
            }),
            violations: &[],
        });
    }

    fn write<'a>(&self, line: impl FnOnce(u64, u64) -> Line<'a>) {
        let mut sink = self.sink.lock();
        sink.lines += 1;
        let elapsed = self.started.elapsed().as_millis();
        let line = line(sink.lines, u64::try_from(elapsed).unwrap_or(u64::MAX));
        let Ok(mut text) = serde_json::to_string(&line) else {
            return;
        };
        for spelling in &self.token_spellings {
            text = text.replace(spelling, TOKEN_PLACEHOLDER);
        }
        text.push('\n');
        // A recording that cannot be written must not take the server down with it.
        let _ = sink.file.write_all(text.as_bytes());
    }
}

/// The token as it is, inside a JSON string, percent-encoded and in base64.
fn spellings(token: &str) -> Vec<String> {
    if token.is_empty() {
        return Vec::new();
    }
    let in_json = json!(token).to_string();
    // A space is the only thing a form writes as a plus sign.
    let in_form: String = url::form_urlencoded::byte_serialize(token.as_bytes()).collect();
    let mut spellings = vec![
        token.to_owned(),
        in_json[1..in_json.len() - 1].to_owned(),
        in_form.replace('+', "%20"),
        in_form,
        STANDARD.encode(token),
    ];
    spellings.sort_by_key(|spelling| std::cmp::Reverse(spelling.len()));
    spellings.dedup();
    spellings
}

/// Names in lower case. A repeated name keeps every value, joined as HTTP joins them.
fn headers<'a>(pairs: impl Iterator<Item = (&'a str, &'a str)>) -> Map<String, Value> {
    let mut headers = Map::new();
    for (name, value) in pairs {
        let name = name.to_ascii_lowercase();
        let value = match (name.as_str(), headers.get(&name).and_then(Value::as_str)) {
            ("authorization", _) => REDACTED.to_owned(),
            (_, Some(earlier)) => format!("{earlier}, {value}"),
            (_, None) => value.to_owned(),
        };
        headers.insert(name, value.into());
    }
    headers
}

/// Parsed JSON, `{"text": …}` for other text, `{"base64": …}` for bytes, null for no body.
fn body(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => serde_json::from_str(text).unwrap_or_else(|_| json!({ "text": text })),
        Err(_) => json!({ "base64": STANDARD.encode(bytes) }),
    }
}
