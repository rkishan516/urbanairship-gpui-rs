//! The flags of the binary: what `--record` writes and what `--scene` serves.

#![allow(clippy::unwrap_used)]

use airship_mock_server::MockServer;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures::{SinkExt, StreamExt};
use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const BINARY: &str = env!("CARGO_BIN_EXE_airship-mock-server");
const APP_KEY: &str = "mockAppKey000000000000";
const TOKEN: &str = "mock-app-token";
const ACCEPT: &str = "application/vnd.urbanairship+json; version=3;";
const USAGE: &str =
    "usage: airship-mock-server [--port N] [--record FILE] [--scene FILE [--scene-event NAME]]";

/// A file of this test run, in the directory cargo keeps for such files.
fn scratch(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli");
    std::fs::create_dir_all(&directory).unwrap();
    directory.join(name)
}

fn scratch_with(name: &str, content: &Value) -> PathBuf {
    let file = scratch(name);
    std::fs::write(&file, content.to_string()).unwrap();
    file
}

/// The running binary. It is stopped when the test ends, a failed test included.
struct Running {
    child: Child,
    url: String,
    /// The binary prints a line per request, and it ends when nobody holds its output.
    _output: BufReader<ChildStdout>,
}

impl Running {
    fn start(arguments: &[&str]) -> Self {
        let mut child = Command::new(BINARY)
            .args(arguments)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut first = String::new();
        output.read_line(&mut first).unwrap();
        let url = first
            .strip_prefix("url")
            .map(|rest| rest.trim().to_owned())
            .unwrap_or_else(|| panic!("the binary starts by printing its url, not {first:?}"));
        Self {
            child,
            url,
            _output: output,
        }
    }

    /// A request with the app's credentials.
    fn request(&self, http: &Client, method: Method, path: &str) -> RequestBuilder {
        http.request(method, format!("{}{path}", self.url))
            .header("X-UA-Appkey", APP_KEY)
            .header("Accept", ACCEPT)
            .bearer_auth(TOKEN)
    }

    /// The schedules of the in-app automation payload, and its frequency constraints.
    async fn automations(&self) -> Value {
        let path = format!(
            "/api/remote-data/app/{APP_KEY}/web/?sdk_version=2.25.2&random_value=7&language=en&country=GB"
        );
        let request = self.request(&client(), Method::GET, &path);
        let body: Value = request.send().await.unwrap().json().await.unwrap();
        let payloads = body["payloads"].as_array().unwrap();
        let found = payloads
            .iter()
            .find(|payload| payload["type"] == "in_app_messages");
        found.unwrap()["data"].clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn client() -> Client {
    Client::builder().no_proxy().build().unwrap()
}

fn lines(file: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(file).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn registration() -> Value {
    json!({ "channel": {
        "device_type": "web",
        "opt_in": false,
        "timezone": "Europe/Berlin",
        "locale_country": "DE",
        "locale_language": "de",
        "web": { "web_sdk_version": "2.25.2" }
    } })
}

/// A layout as a scene file holds it.
fn layout(text: &str) -> Value {
    json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "80%", "height": "50%" } }
        },
        "view": {
            "type": "label",
            "text": text,
            "text_appearance": { "font_size": 16, "color": { "default": { "type": "hex", "hex": "#000000", "alpha": 1 } } }
        }
    })
}

fn usage_error(arguments: &[&str]) -> String {
    let output = Command::new(BINARY).args(arguments).output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{arguments:?}");
    assert!(output.stdout.is_empty(), "{arguments:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn start_failure(arguments: &[&str]) -> String {
    let output = Command::new(BINARY).args(arguments).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{arguments:?}");
    assert!(output.stdout.is_empty(), "{arguments:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[tokio::test]
async fn a_recording_holds_every_request_with_its_answer() {
    let file = scratch("requests.jsonl");
    let server = Running::start(&["--record", file.to_str().unwrap()]);
    let http = client();

    let create = server
        .request(&http, Method::POST, "/api/web-channels")
        .json(&registration());
    let created: Value = create.send().await.unwrap().json().await.unwrap();
    let listing = format!(
        "/api/remote-data/app/{APP_KEY}/web/?sdk_version=2.25.2&random_value=7&language=en&country=GB"
    );
    let list = server.request(&http, Method::GET, &listing);
    assert_eq!(list.send().await.unwrap().status(), 200);
    let unknown = "/nowhere?first=a%20b&twice=1&twice=2";
    let ask = server.request(&http, Method::GET, unknown);
    assert_eq!(ask.send().await.unwrap().status(), 404);

    let lines = lines(&file);
    assert_eq!(lines.len(), 3);
    let numbers: Vec<_> = lines.iter().map(|line| line["seq"].as_u64()).collect();
    assert_eq!(numbers, [Some(1), Some(2), Some(3)]);
    let times: Vec<u64> = lines
        .iter()
        .map(|line| line["t_ms"].as_u64().unwrap())
        .collect();
    assert!(times.is_sorted(), "{times:?}");

    let first = &lines[0];
    assert_eq!(first["recorder"], "mock");
    assert_eq!(first["method"], "POST");
    assert_eq!(first["url"], format!("{}/api/web-channels", server.url));
    assert_eq!(first["path"], "/api/web-channels");
    assert_eq!(first["query"], json!({}));
    assert_eq!(first["headers"]["x-ua-appkey"], APP_KEY);
    assert_eq!(first["headers"]["accept"], ACCEPT);
    assert_eq!(first["headers"]["content-type"], "application/json");
    assert_eq!(first["body"], registration());
    assert_eq!(first["status"], 201);
    assert_eq!(
        first["response_headers"]["content-type"],
        "application/json"
    );
    assert_eq!(first["response_body"], created);
    assert!(created["channel_id"].is_string());

    let second = &lines[1];
    assert_eq!(second["method"], "GET");
    assert_eq!(second["url"], format!("{}{listing}", server.url));
    assert_eq!(
        second["path"],
        format!("/api/remote-data/app/{APP_KEY}/web/")
    );
    assert_eq!(
        second["query"],
        json!({ "sdk_version": "2.25.2", "random_value": "7", "language": "en", "country": "GB" })
    );
    assert_eq!(second["body"], Value::Null);
    assert_eq!(second["status"], 200);
    assert!(second["response_body"]["payloads"].is_array());
    assert!(second["response_headers"]["last-modified"].is_string());

    let third = &lines[2];
    assert_eq!(third["url"], format!("{}{unknown}", server.url));
    assert_eq!(third["path"], "/nowhere");
    assert_eq!(third["query"], json!({ "first": "a b", "twice": "2" }));
    assert_eq!(third["status"], 404);
}

#[tokio::test]
async fn the_app_token_and_authorization_values_never_reach_a_recording() {
    let file = scratch("token.jsonl");
    let server = Running::start(&["--record", file.to_str().unwrap()]);
    let http = client();

    let body = json!({ "note": TOKEN, "nested": [{ "said": format!("Bearer {TOKEN}") }] });
    let with_json = http
        .post(format!("{}/nowhere?token={TOKEN}", server.url))
        .bearer_auth(TOKEN)
        .header("X-Note", TOKEN)
        .json(&body);
    with_json.send().await.unwrap();
    let with_text = http
        .post(format!("{}/nowhere", server.url))
        .basic_auth(APP_KEY, Some("some-secret"))
        .body(format!("token={TOKEN}"));
    with_text.send().await.unwrap();

    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains(TOKEN), "{text}");
    assert!(!text.contains(&STANDARD.encode(format!("{APP_KEY}:some-secret"))));
    let lines = lines(&file);
    assert_eq!(lines[0]["headers"]["authorization"], "<redacted>");
    assert_eq!(lines[0]["headers"]["x-note"], "<token>");
    assert_eq!(lines[0]["query"], json!({ "token": "<token>" }));
    assert_eq!(
        lines[0]["url"],
        format!("{}/nowhere?token=<token>", server.url)
    );
    assert_eq!(
        lines[0]["body"],
        json!({ "note": "<token>", "nested": [{ "said": "Bearer <token>" }] })
    );
    assert_eq!(lines[1]["headers"]["authorization"], "<redacted>");
    assert_eq!(lines[1]["body"], json!({ "text": "token=<token>" }));
}

#[tokio::test]
async fn a_token_is_left_out_in_every_spelling() {
    let file = scratch("spellings.jsonl");
    let token = "to ken\"1/\u{e9}";
    let builder = MockServer::builder().token(token);
    let server = builder.record_to(&file).unwrap().start().await.unwrap();

    let nowhere = format!("{}/nowhere", server.url());
    let in_query = reqwest::Url::parse_with_params(&nowhere, [("token", token)]).unwrap();
    let body = json!({ "note": token, "encoded": STANDARD.encode(token) });
    client().post(in_query).json(&body).send().await.unwrap();
    let in_path = format!("{nowhere}/to%20ken%221%2F%C3%A9");
    client().get(in_path).send().await.unwrap();

    let text = std::fs::read_to_string(&file).unwrap();
    for spelling in ["to ken", "to+ken", "to%20ken", &STANDARD.encode(token)] {
        assert!(!text.contains(spelling), "{spelling} in {text}");
    }
    let lines = lines(&file);
    assert_eq!(lines[0]["query"], json!({ "token": "<token>" }));
    assert_eq!(lines[0]["url"], format!("{nowhere}?token=<token>"));
    assert_eq!(
        lines[0]["body"],
        json!({ "note": "<token>", "encoded": "<token>" })
    );
    assert_eq!(lines[1]["path"], "/nowhere/<token>");
    assert_eq!(lines[1]["url"], format!("{nowhere}/<token>"));
}

#[tokio::test]
async fn a_body_is_recorded_as_json_text_base64_or_null() {
    let file = scratch("bodies.jsonl");
    let server = Running::start(&["--record", file.to_str().unwrap()]);
    let http = client();
    let nowhere = format!("{}/nowhere", server.url);

    http.post(&nowhere).body("not json").send().await.unwrap();
    let bytes = vec![0xff_u8, 0x00, 0xfe];
    http.post(&nowhere).body(bytes).send().await.unwrap();
    http.post(&nowhere).send().await.unwrap();
    let image = format!("{}/images/harbor.png", server.url);
    let png = http.get(image).send().await.unwrap().bytes().await.unwrap();

    let lines = lines(&file);
    assert_eq!(lines[0]["body"], json!({ "text": "not json" }));
    assert_eq!(lines[1]["body"], json!({ "base64": "/wD+" }));
    assert_eq!(lines[2]["body"], Value::Null);
    assert_eq!(lines[3]["response_headers"]["content-type"], "image/png");
    let recorded = lines[3]["response_body"]["base64"].as_str().unwrap();
    assert_eq!(STANDARD.decode(recorded).unwrap(), png.to_vec());
}

#[tokio::test]
async fn a_message_of_the_push_service_is_a_line_with_the_method_ws() {
    let file = scratch("socket.jsonl");
    let server = Running::start(&["--record", file.to_str().unwrap()]);
    let socket_url = format!("{}/_autopush", server.url.replacen("http", "ws", 1));
    let (mut socket, _) = connect_async(&socket_url).await.unwrap();

    let hello = json!({ "messageType": "hello", "uaid": "", "use_webpush": true });
    let sent = Message::text(hello.to_string());
    socket.send(sent).await.unwrap();
    let answer = socket.next().await.unwrap().unwrap();
    let answer: Value = serde_json::from_str(answer.to_text().unwrap()).unwrap();
    assert_eq!(answer["messageType"], "hello");

    let lines = lines(&file);
    assert_eq!(lines.len(), 2);
    for line in &lines {
        assert_eq!(line["recorder"], "mock");
        assert_eq!(line["method"], "WS");
        assert_eq!(line["url"], socket_url);
        assert_eq!(line["path"], "/_autopush");
        assert_eq!(line["status"], Value::Null);
        assert_eq!(line["response_body"], Value::Null);
    }
    assert_eq!(lines[0]["seq"], 1);
    assert_eq!(lines[0]["direction"], "in");
    assert_eq!(lines[0]["body"], hello);
    assert_eq!(lines[1]["seq"], 2);
    assert_eq!(lines[1]["direction"], "out");
    assert_eq!(lines[1]["body"], answer);
}

#[tokio::test]
async fn a_refused_request_is_recorded_with_the_reason() {
    let file = scratch("refused.jsonl");
    let server = Running::start(&["--record", file.to_str().unwrap()]);
    let http = client();

    let without_credentials = http
        .post(format!("{}/api/web-channels", server.url))
        .header("Accept", ACCEPT)
        .json(&registration());
    assert_eq!(without_credentials.send().await.unwrap().status(), 401);

    let lines = lines(&file);
    assert_eq!(lines[0]["status"], 401);
    let reasons = lines[0]["violations"].as_array().unwrap();
    assert!(!reasons.is_empty());
    assert!(reasons.iter().all(Value::is_string));
}

#[tokio::test]
async fn a_new_recording_replaces_the_old_file() {
    let file = scratch("again.jsonl");
    std::fs::write(&file, "left over from another run\n").unwrap();
    let server = Running::start(&["--record", file.to_str().unwrap()]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");

    let nowhere = format!("{}/nowhere", server.url);
    client().get(nowhere).send().await.unwrap();
    assert_eq!(lines(&file).len(), 1);
}

#[tokio::test]
async fn a_layout_file_becomes_the_only_in_app_automation() {
    let layout = layout("Hello");
    let file = scratch_with("layout.json", &layout);
    let server = Running::start(&["--scene", file.to_str().unwrap()]);

    let data = server.automations().await;
    assert_eq!(data["frequency_constraints"], json!([]));
    let schedules = data["in_app_messages"].as_array().unwrap();
    assert_eq!(schedules.len(), 1);
    let schedule = &schedules[0];
    assert_eq!(schedule["type"], "in_app_message");
    assert_eq!(schedule["message"]["display_type"], "layout");
    assert_eq!(schedule["message"]["display"], json!({ "layout": layout }));
    assert_eq!(schedule["message"]["source"], "remote-data");
    assert!(schedule["message"]["name"].is_string());

    let triggers = schedule["triggers"].as_array().unwrap();
    assert_eq!(triggers.len(), 1);
    assert_eq!(triggers[0]["type"], "custom_event_count");
    assert_eq!(triggers[0]["goal"], 1);
    assert_eq!(
        triggers[0]["predicate"],
        json!({ "and": [{ "key": "event_name", "value": { "equals": "show_scene" } }] })
    );
    assert!(triggers[0]["id"].is_string());

    // Nothing may hold the scene back or keep it from showing again.
    assert_eq!(schedule["limit"], 0);
    let members = schedule.as_object().unwrap();
    for absent in [
        "audience",
        "delay",
        "interval",
        "frequency_constraint_ids",
        "start",
        "end",
        "cancellation_triggers",
    ] {
        assert!(!members.contains_key(absent), "{absent}");
    }
}

#[tokio::test]
async fn a_message_file_is_served_as_it_is_and_the_event_can_be_named() {
    let message = json!({
        "name": "Low fuel",
        "source": "app-defined",
        "display_type": "banner",
        "display": { "template": "media_left", "body": { "text": "Fuel is low" }, "placement": "bottom" },
        "extra": { "topic": "fuel" },
        "audience": { "new_user": true }
    });
    let file = scratch_with("message.json", &message);
    let arguments = [
        "--scene",
        file.to_str().unwrap(),
        "--scene-event",
        "fuel_low",
    ];
    let server = Running::start(&arguments);

    let data = server.automations().await;
    let schedules = data["in_app_messages"].as_array().unwrap();
    assert_eq!(schedules.len(), 1);
    let served = &schedules[0]["message"];
    assert_eq!(served["name"], "Low fuel");
    assert_eq!(served["display_type"], "banner");
    assert_eq!(served["display"], message["display"]);
    assert_eq!(served["extra"], message["extra"]);
    assert_eq!(served["source"], "remote-data");
    assert_eq!(served.get("audience"), None);
    assert_eq!(schedules[0].get("audience"), None);
    assert_eq!(
        schedules[0]["triggers"][0]["predicate"],
        json!({ "and": [{ "key": "event_name", "value": { "equals": "fuel_low" } }] })
    );
}

#[tokio::test]
async fn an_object_around_a_message_or_a_layout_serves_what_is_in_it() {
    let served = async |name: &str, content: Value| {
        let file = scratch_with(name, &content);
        let server = Running::start(&["--scene", file.to_str().unwrap()]);
        let data = server.automations().await;
        data["in_app_messages"][0].clone()
    };
    let message = json!({
        "name": "Low fuel",
        "display_type": "layout",
        "display": { "layout": layout("Hello") },
        "audience": { "new_user": true }
    });
    let bare = served("inner-message.json", message.clone()).await;
    let around = json!({ "in_app_message": {
        "message": message,
        "triggers": [{ "type": "app_init", "goal": 9 }],
        "scopes": ["app"]
    } });
    assert_eq!(served("around-message.json", around).await, bare);

    let bare = served("inner-layout.json", layout("Hello")).await;
    let around = json!({ "_comment": "c", "layout": layout("Hello"), "variants": [] });
    assert_eq!(served("around-layout.json", around).await, bare);
}

#[test]
fn an_object_around_something_else_is_refused() {
    for (name, content) in [
        ("empty-layout.json", json!({ "layout": {} })),
        ("half-layout.json", json!({ "layout": { "view": {} } })),
        (
            "no-message.json",
            json!({ "in_app_message": { "message": { "name": "n" } } }),
        ),
        (
            "bare-message.json",
            json!({ "message": { "display_type": "layout", "display": {} } }),
        ),
    ] {
        let file = scratch_with(name, &content);
        let problem = start_failure(&["--scene", file.to_str().unwrap()]);
        assert!(problem.contains(name), "{problem}");
    }
}

#[tokio::test]
async fn the_same_scene_keeps_its_schedule_id_and_another_scene_gets_another() {
    let id_of = async |name: &str, content: Value, event: &str| {
        let file = scratch_with(name, &content);
        let arguments = ["--scene", file.to_str().unwrap(), "--scene-event", event];
        let server = Running::start(&arguments);
        let data = server.automations().await;
        data["in_app_messages"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = id_of("id-a.json", layout("One"), "show_scene").await;
    let again = id_of("id-b.json", layout("One"), "show_scene").await;
    let other_scene = id_of("id-c.json", layout("Two"), "show_scene").await;
    let other_event = id_of("id-d.json", layout("One"), "tapped").await;
    assert_eq!(first, again);
    assert_ne!(first, other_scene);
    assert_ne!(first, other_event);
}

#[test]
fn a_scene_file_that_cannot_be_used_stops_the_start() {
    let missing = scratch("no-such-scene.json");
    let _ = std::fs::remove_file(&missing);
    let problem = start_failure(&["--scene", missing.to_str().unwrap()]);
    assert!(problem.contains("no-such-scene.json"), "{problem}");

    let broken = scratch("broken-scene.json");
    std::fs::write(&broken, "{ \"view\": ").unwrap();
    let problem = start_failure(&["--scene", broken.to_str().unwrap()]);
    assert!(problem.contains("broken-scene.json"), "{problem}");

    let neither = scratch_with("neither.json", &json!({ "in_app_message": {} }));
    let problem = start_failure(&["--scene", neither.to_str().unwrap()]);
    assert!(problem.contains("neither.json"), "{problem}");
    assert!(problem.contains("display_type"), "{problem}");
    assert!(problem.contains("presentation"), "{problem}");
}

#[test]
fn a_recording_that_cannot_be_written_stops_the_start() {
    let file = scratch("no-such-directory").join("requests.jsonl");
    let problem = start_failure(&["--record", file.to_str().unwrap()]);
    assert!(problem.contains("requests.jsonl"), "{problem}");
}

#[test]
fn a_wrong_argument_ends_with_the_usage() {
    let wrong: [&[&str]; 9] = [
        &["--frobnicate"],
        &["extra"],
        &["--port"],
        &["--port", "harbor"],
        &["--port", "1", "--port", "2"],
        &["--record"],
        &["--scene"],
        &["--scene-event"],
        &["--scene-event", "tapped"],
    ];
    for arguments in wrong {
        let problem = usage_error(arguments);
        let (reason, usage) = problem.trim_end().rsplit_once('\n').unwrap();
        assert!(!reason.is_empty(), "{arguments:?}");
        assert_eq!(usage, USAGE, "{arguments:?}");
    }
}

#[test]
fn help_prints_the_usage() {
    let output = Command::new(BINARY).arg("--help").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim_end(), USAGE);
}

#[test]
fn the_port_flag_chooses_the_port() {
    let free = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let server = Running::start(&["--port", &free.to_string()]);
    assert_eq!(server.url, format!("http://127.0.0.1:{free}"));
}
