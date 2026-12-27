//! The live check tool, run against the mock server in this process.

#![allow(clippy::unwrap_used)]

#[path = "../examples/live_check/tool/mod.rs"]
mod tool;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use airship_mock_server::MockServer;
use serde_json::{Value, json};

/// Unlike anything else in a run, so that a leak cannot hide.
const TOKEN: &str = "liveCheckToken0123456789abcdef";
const USER: &str = "user-1";
const ANALYTICS_PATHS: [&str; 3] = ["/warp9/", "/api/web-events", "/api/metered-usage"];

fn flow_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/flows")
        .join(name)
}

/// The path of a request, with `*` for the contact it is about.
fn without_contact(path: &str) -> String {
    for before in ["/api/contacts/", "/api/remote-data-contact/web/"] {
        if path
            .strip_prefix(before)
            .is_some_and(|it| !it.contains('/'))
        {
            return format!("{before}*");
        }
    }
    path.to_owned()
}

type Env = BTreeMap<&'static str, String>;

/// A server, and a place for what the runs against it write.
struct Bench {
    server: MockServer,
    work: tempfile::TempDir,
}

struct Outcome {
    code: u8,
    printed: String,
    dir: tempfile::TempDir,
}

impl Bench {
    async fn new() -> Self {
        Self {
            server: MockServer::builder().token(TOKEN).start().await.unwrap(),
            work: tempfile::tempdir().unwrap(),
        }
    }

    async fn run(&self, flow: &Path, extra: &[&str]) -> Outcome {
        self.run_with(flow, extra, |_| {}).await
    }

    /// Runs the tool with the variables that the flows name, as `change` leaves them.
    async fn run_with(
        &self,
        flow: &Path,
        extra: &[&str],
        change: impl FnOnce(&mut Env),
    ) -> Outcome {
        self.start(flow, extra, change, std::future::pending())
            .await
    }

    /// Runs the tool and interrupts it, as Ctrl+C does, when `stop` is over.
    async fn run_until(&self, stop: impl Future<Output = ()>, flow: &Path) -> Outcome {
        self.start(flow, &[], |_| {}, stop).await
    }

    async fn start(
        &self,
        flow: &Path,
        extra: &[&str],
        change: impl FnOnce(&mut Env),
        stop: impl Future<Output = ()>,
    ) -> Outcome {
        let dir = tempfile::tempdir_in(self.work.path()).unwrap();
        let mut env = BTreeMap::from([
            ("AIRSHIP_APP_KEY", self.server.app_key().to_owned()),
            ("AIRSHIP_TOKEN", TOKEN.to_owned()),
            ("AIRSHIP_SITE", self.server.url().to_owned()),
            ("TEST_USER", USER.to_owned()),
        ]);
        change(&mut env);
        let mut args = vec![
            "--flow".to_owned(),
            flow.display().to_string(),
            "--out".to_owned(),
            dir.path().display().to_string(),
        ];
        args.extend(extra.iter().map(|it| (*it).to_owned()));
        let mut printed = Vec::new();
        let env = move |name: &str| env.get(name).cloned();
        let code = tool::cli(args, env, stop, &mut printed).await;
        Outcome {
            code,
            printed: String::from_utf8(printed).unwrap(),
            dir,
        }
    }

    /// Writes a flow with the usual configuration and these steps.
    fn flow(&self, name: &str, features: Value, steps: Value) -> PathBuf {
        let flow = json!({
            "name": name,
            "config": {
                "app_key": "${AIRSHIP_APP_KEY}",
                "token": "${AIRSHIP_TOKEN}",
                "site": "${AIRSHIP_SITE}",
                "app_version": "1.0.0",
                "enabled_features": features,
                "in_app_automation": {"enabled": true, "start_paused": false},
            },
            "steps": steps,
        });
        let path = self.work.path().join(format!("{name}.json"));
        fs::write(&path, flow.to_string()).unwrap();
        path
    }

    fn storage(&self, name: &str) -> String {
        self.work.path().join(name).display().to_string()
    }

    /// What the server saw, as the recording should tell it.
    fn seen(&self) -> Vec<(String, String, u64)> {
        let requests = self.server.requests();
        let mut seen: Vec<_> = requests
            .iter()
            .map(|it| {
                let path = without_contact(&it.path);
                (it.method.clone(), path, u64::from(it.status))
            })
            .collect();
        seen.sort();
        seen
    }

    /// The ids of the contacts that the server has, and of those that the SDK told it about.
    fn contact_ids(&self) -> BTreeSet<String> {
        let contacts = self.server.contacts().into_iter().map(|it| it.id);
        let mut ids: BTreeSet<String> = contacts.collect();
        for request in self.server.requests() {
            let body = request.body.to_string();
            let named = body.split(r#""contact_id":""#).skip(1);
            ids.extend(named.filter_map(|it| Some(it.split_once('"')?.0.to_owned())));
        }
        ids
    }
}

impl Outcome {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn json(&self, name: &str) -> Value {
        let text = fs::read_to_string(self.path(name)).unwrap_or_else(|error| {
            panic!("{name} cannot be read: {error}\n{}", self.printed);
        });
        serde_json::from_str(&text).unwrap()
    }

    fn result(&self) -> Value {
        self.json("result.json")
    }

    fn steps(&self) -> Vec<Value> {
        self.result()["steps"].as_array().unwrap().clone()
    }

    fn recording(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.path("requests.jsonl")).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn recorded(&self) -> Vec<(String, String, u64)> {
        let mut recorded: Vec<_> = self
            .recording()
            .iter()
            .map(|line| {
                let text = |name: &str| line[name].as_str().unwrap();
                (
                    text("method").to_owned(),
                    without_contact(text("path")),
                    line["status"].as_u64().unwrap(),
                )
            })
            .collect();
        recorded.sort();
        recorded
    }

    /// What the run holds against the requests of the SDK and its shutdown.
    fn problems(&self) -> Vec<Value> {
        let result = self.result();
        let problems = result["problems"].as_array();
        problems.expect("a list of problems").clone()
    }

    fn requests(&self, method: &str, path: &str) -> Vec<Value> {
        let mut lines = self.recording();
        lines.retain(|line| line["method"] == method && line["path"] == path);
        lines
    }

    /// The index of the step during which the request with this `seq` started.
    fn step_of(&self, seq: &Value) -> Option<usize> {
        self.steps().iter().position(|step| {
            let requests = step["requests"].as_array().unwrap();
            requests.iter().any(|request| &request["seq"] == seq)
        })
    }

    /// What the recording calls the contact of [`USER`].
    fn stand_in(&self) -> String {
        let identifies = self.requests("POST", "/api/contacts/identify/v2_web");
        let identify = identifies
            .iter()
            .find(|line| line["body"]["action"]["type"] == "identify")
            .unwrap();
        let contact = &identify["response_body"]["contact"]["contact_id"];
        contact.as_str().unwrap().to_owned()
    }

    /// Every name and every byte the run left in its output directory.
    fn written(&self) -> String {
        fn read(dir: &Path, into: &mut String) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                into.push_str(&path.file_name().unwrap().to_string_lossy());
                if path.is_dir() {
                    read(&path, into);
                } else {
                    into.push_str(&String::from_utf8_lossy(&fs::read(&path).unwrap()));
                }
            }
        }
        let mut all = String::new();
        read(self.dir.path(), &mut all);
        all
    }
}

fn scene(id: &str, trigger: Value) -> Value {
    json!({
        "id": id,
        "type": "in_app_message",
        "created": "2026-01-05T09:00:00",
        "last_updated": "2026-01-05T09:00:00",
        "limit": 0,
        "triggers": [trigger],
        "reporting_context": {"content_types": ["scene"]},
        "message": {
            "name": format!("Message {id}"),
            "display_type": "layout",
            "display": {"layout": {
                "version": 1,
                "presentation": {
                    "type": "modal",
                    "default_placement": {"size": {"width": "100%", "height": "100%"}},
                },
                "view": {
                    "type": "label_button",
                    "identifier": "continue",
                    "button_click": ["dismiss"],
                    "label": {
                        "type": "label",
                        "text": "Continue",
                        "text_appearance": {"font_size": 16},
                    },
                },
            }},
        },
    })
}

fn on_screen(id: &str, screen: &str) -> Value {
    let trigger = json!({
        "id": format!("{id}-trigger"),
        "type": "screen",
        "goal": 1,
        "predicate": {"value": {"equals": screen}},
    });
    scene(id, trigger)
}

fn on_event(id: &str, event: &str) -> Value {
    let trigger = json!({
        "id": format!("{id}-trigger"),
        "type": "custom_event_count",
        "goal": 1,
        "predicate": {"and": [{"key": "event_name", "value": {"equals": event}}]},
    });
    scene(id, trigger)
}

fn list(server: &MockServer, schedules: Value) {
    server.set_remote_data_payload("in_app_messages", json!({"in_app_messages": schedules}));
}

fn names(list: &Value) -> Vec<&str> {
    let mut names: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it.as_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_desktop_flow_reaches_the_server_as_the_app_would() {
    let bench = Bench::new().await;
    list(
        &bench.server,
        json!([
            on_screen("on-home", "home"),
            on_event("on-opened", "app_opened")
        ]),
    );

    let run = bench.run(&flow_file("desktop-flow.json"), &[]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    let result = run.result();
    assert_eq!(result["flow"], "desktop-flow");
    assert_eq!(result["runner"], "gpui-headless");
    let steps = run.steps();
    assert_eq!(steps.len(), 24);
    for (index, step) in steps.iter().enumerate() {
        assert_eq!(step["index"], index);
        assert_eq!(step["ok"], true, "{step}");
        assert_eq!(step["error"], Value::Null, "{step}");
        assert_eq!(step["skipped"], (17..=20).contains(&index), "{step}");
    }

    // A channel exists, and it is the one the flow saved.
    let channels = bench.server.channels();
    assert_eq!(channels.len(), 1);
    let channel = &channels[0];
    assert_eq!(result["saved"]["channel_id"], channel.id.as_str());

    // The contact is identified: the channel asks for the user.
    let contact_id = bench.server.named_users()[USER].clone();
    let identifies = run.requests("POST", "/api/contacts/identify/v2_web");
    let identify = identifies
        .iter()
        .find(|line| line["body"]["action"]["type"] == "identify")
        .unwrap();
    assert_eq!(identify["body"]["action"]["named_user_id"], USER);
    assert_eq!(identify["headers"]["x-ua-channel-id"], channel.id.as_str());
    assert_eq!(identify["status"], 200);

    // The attribute is set on that contact, in one request.
    let edits = run.requests("POST", &format!("/api/contacts/{}", run.stand_in()));
    assert_eq!(edits.len(), 1, "{edits:?}");
    let attributes = edits[0]["body"]["attributes"].as_array().unwrap();
    assert_eq!(attributes.len(), 1);
    assert_eq!(attributes[0]["action"], "set");
    assert_eq!(attributes[0]["key"], "email");
    assert_eq!(attributes[0]["value"], "someone@example.com");
    let contact = bench.server.contact(&contact_id).unwrap();
    assert_eq!(contact.attributes["email"], "someone@example.com");

    // The device tags replace the group, in one request.
    let tags = [
        "desktop",
        "windows",
        "dev",
        "app_version_1.0.0",
        "locale_en",
    ];
    let edits = run.requests("PUT", &format!("/api/channels/sdk/batch/{}", channel.id));
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(edits[0]["body"], json!({"tags": {"set": {"device": tags}}}));
    assert_eq!(edits[0]["status"], 200);
    assert_eq!(channel.registration["locale_language"], "en");
    assert_eq!(channel.registration["locale_country"], "GB");

    // The event is delivered, with what the flow gave it.
    let events = bench.server.events_of_type("enhanced_custom_event");
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["data"]["event_name"], "app_opened");
    assert_eq!(
        events[0]["data"]["properties"],
        json!({"app_version": "1.0.0", "environment": "dev"})
    );
    assert_eq!(
        events[0]["data"]["device"]["contact_id"],
        contact_id.as_str()
    );

    // The screen and the event reach in-app automation: one message is on stage, the other
    // waits behind it.
    let ready = result["ready_to_display"].as_array().unwrap();
    assert_eq!(ready.len(), 1, "{ready:?}");
    assert!(["on-home", "on-opened"].contains(&ready[0]["id"].as_str().unwrap()));
    assert_eq!(ready[0]["type"], "layout");
    for schedule in result["schedules"].as_array().unwrap() {
        let seen = schedule["states_seen"].as_array().unwrap();
        assert!(seen.iter().any(|state| state != "idle"), "{schedule}");
    }
    let calls = result["delegate_calls"].as_array().unwrap();
    let call = |callback: &str| {
        calls
            .iter()
            .find(|call| call["callback"] == callback && call["message_id"] == ready[0]["id"])
            .unwrap_or_else(|| panic!("no {callback} in {calls:?}"))
    };
    assert_eq!(call("isMessageReadyToDisplay")["answer"], true);
    assert_eq!(call("messageWillDisplay")["answer"], Value::Null);
    let told = "1 in-app message was handed over for display";
    assert!(run.printed.contains(told), "{}", run.printed);

    // Nothing is sent for analytics while it is off: before step 10 turns it on, and from
    // step 22 on, which turns data collection off.
    let recording = run.recording();
    let analytics: Vec<&Value> = recording
        .iter()
        .filter(|line| ANALYTICS_PATHS.contains(&line["path"].as_str().unwrap()))
        .collect();
    assert!(!analytics.is_empty());
    for line in analytics {
        let step = run.step_of(&line["seq"]);
        assert!(step.is_some_and(|step| (10..22).contains(&step)), "{line}");
    }
    // Once everything is off, the SDK is silent.
    assert_eq!(steps[23]["requests"], json!([]));
    assert_eq!(result["after_last_step"], json!([]));

    assert_eq!(result["problems"], json!([]));

    // The recording tells what the server saw.
    assert_eq!(run.recorded(), bench.seen());
    for (index, line) in recording.iter().enumerate() {
        assert_eq!(line["seq"], index + 1);
        assert_eq!(line["recorder"], "gpui");
        assert_eq!(line["headers"]["authorization"], "<redacted>", "{line}");
    }
    assert_eq!(bench.server.violations(), []);

    // The token is nowhere, and neither is the id of a contact.
    assert!(!run.printed.contains(TOKEN));
    assert!(!run.written().contains(TOKEN));
    for id in bench.contact_ids() {
        assert!(!run.printed.contains(&id), "{id}: {}", run.printed);
        assert!(!run.written().contains(&id), "{id} is in a file");
    }
    assert!(run.printed.contains("desktop-flow"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_is_listed_under_the_step_that_set_it_off() {
    let bench = Bench::new().await;
    // None of these calls waits for its request: the SDK sends it in the background.
    let flow = bench.flow(
        "edits",
        json!(["contacts", "tags_and_attributes"]),
        json!([
            {"op": "create"},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "contact.attributes", "set": {"email": "someone@example.com"}},
            {"op": "channel.tags", "group": "device", "set": ["desktop"]},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
            {"op": "locale.set", "language": "en", "country": "GB"},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    let steps = run.steps();
    let caused = |index: usize| -> Vec<String> {
        let requests = steps[index]["requests"].as_array().unwrap();
        let line = |it: &Value| {
            format!(
                "{} {}",
                it["method"].as_str().unwrap(),
                it["path"].as_str().unwrap()
            )
        };
        requests.iter().map(line).collect()
    };
    let channel = bench.server.channels()[0].id.clone();
    // Edits wait for others to join them, so they leave during the wait.
    assert!(
        caused(4).contains(&format!("POST /api/contacts/{}", run.stand_in())),
        "{}",
        run.printed
    );
    assert!(
        caused(4).contains(&format!("PUT /api/channels/sdk/batch/{channel}")),
        "{}",
        run.printed
    );
    assert!(
        caused(5).contains(&format!("PUT /api/web-channels/{channel}")),
        "{}",
        run.printed
    );
    // The last step is followed as well: nothing is cut off by the end of the run.
    let result = run.result();
    assert_eq!(result["after_last_step"], json!([]));
    assert_eq!(result["requests"]["without_answer"], 0, "{}", run.printed);
    // Nothing goes out before the app asks for a channel.
    assert_eq!(result["before_first_step"], json!([]), "{}", run.printed);
    assert_eq!(caused(0)[0], "POST /api/web-channels", "{}", run.printed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_screen_is_reported_when_the_user_moves_on() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "two-screens",
        json!(["analytics"]),
        json!([
            {"op": "create"},
            {"op": "screen", "name": "home"},
            {"op": "wait", "ms": 50},
            {"op": "screen", "name": "settings"},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    let screens = bench.server.events_of_type("screen_tracking");
    assert_eq!(screens.len(), 1, "{screens:?}");
    assert_eq!(screens[0]["data"]["screen"], "home");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_refuses_to_start_without_a_variable_the_flow_names() {
    let bench = Bench::new().await;

    let run = bench
        .run_with(&flow_file("desktop-flow.json"), &[], |env| {
            env.remove("TEST_USER");
            env.remove("AIRSHIP_TOKEN");
        })
        .await;

    assert_eq!(run.code, 2, "{}", run.printed);
    assert!(run.printed.contains("TEST_USER"), "{}", run.printed);
    assert!(run.printed.contains("AIRSHIP_TOKEN"), "{}", run.printed);
    assert_eq!(bench.server.requests().len(), 0);
    assert!(!run.path("requests.jsonl").exists());
    assert!(!run.path("result.json").exists());
}

/// Runs the desktop flow with the token and the value of `name` in each other's variables. The
/// tool has to refuse that for the sake of `member`.
async fn with_the_token_in(name: &'static str, member: &str) {
    let bench = Bench::new().await;

    let run = bench
        .run_with(&flow_file("desktop-flow.json"), &[], |env| {
            let value = env.insert(name, TOKEN.to_owned()).unwrap();
            env.insert("AIRSHIP_TOKEN", value);
        })
        .await;

    assert!(!run.printed.contains(TOKEN), "{}", run.printed);
    assert!(!run.written().contains(TOKEN));
    assert_eq!(run.code, 2, "{}", run.printed);
    assert!(run.printed.contains(member), "{}", run.printed);
    assert_eq!(run.written(), "");
    assert_eq!(bench.server.requests().len(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_in_the_variable_of_the_site_is_refused_and_not_told() {
    with_the_token_in("AIRSHIP_SITE", "`site`").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_in_the_variable_of_the_app_key_is_refused_and_not_told() {
    with_the_token_in("AIRSHIP_APP_KEY", "`app_key`").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_that_is_not_the_token_of_the_config_is_not_told() {
    let bench = Bench::new().await;
    let without = json!({
        "config": {"app_key": "${AIRSHIP_APP_KEY}", "site": "${AIRSHIP_TOKEN}"},
        "steps": [],
    });
    let other = json!({
        "config": {"app_key": "${AIRSHIP_APP_KEY}", "token": "another", "site": "us"},
        "steps": [{"op": "wait_for", "what": "${AIRSHIP_TOKEN}"}],
    });

    for flow in [without, other] {
        let path = bench.work.path().join("flow.json");
        fs::write(&path, flow.to_string()).unwrap();
        let run = bench.run(&path, &[]).await;

        assert_eq!(run.code, 2, "{}", run.printed);
        assert!(!run.printed.contains(TOKEN), "{}", run.printed);
        assert_eq!(run.written(), "");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_variable_with_a_credential_is_sent_but_not_written_down() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "credentials",
        json!(["contacts", "tags_and_attributes"]),
        json!([
            {"op": "create"},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "contact.attributes", "set": {
                "one": "${API_SECRET}",
                "two": "${test_password}",
                "three": "${OLD_TOKEN_2}",
                "four": "${TINY_TOKEN}",
            }},
        ]),
    );
    let credentials = [
        ("API_SECRET", "secret-0123456789"),
        ("test_password", "password-0123456"),
        ("OLD_TOKEN_2", "old-token-0123456"),
    ];

    let run = bench
        .run_with(&flow, &[], |env| {
            env.extend(credentials.map(|(name, value)| (name, value.to_owned())));
            env.insert("TINY_TOKEN", "tiny".to_owned());
        })
        .await;

    assert_eq!(run.code, 0, "{}", run.printed);
    let requests = bench.server.requests();
    let sent: String = requests.iter().map(|it| it.body.to_string()).collect();
    for (_, value) in credentials {
        assert!(sent.contains(value), "{value} did not reach the server");
        assert!(!run.written().contains(value), "{value} is in a file");
        assert!(!run.printed.contains(value), "{value} is printed");
    }
    // A short value could be part of ordinary text.
    assert!(run.written().contains("tiny"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unknown_op_stops_the_run_before_anything_is_sent() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "unknown-op",
        json!(["contacts"]),
        json!([{"op": "create"}, {"op": "contact.teleport", "to": "elsewhere"}]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 2, "{}", run.printed);
    assert!(run.printed.contains("contact.teleport"), "{}", run.printed);
    assert!(run.printed.contains("step 1"), "{}", run.printed);
    assert_eq!(bench.server.requests().len(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disabled_feature_sends_nothing_and_its_steps_fail_the_run() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "disabled",
        json!(["contacts"]),
        json!([
            {"op": "create"},
            {"op": "event", "name": "app_opened", "value": 2, "properties": {}},
            {"op": "screen", "name": "home"},
            {"op": "channel.tags", "group": "device", "set": ["desktop"]},
            {"op": "contact.attributes", "set": {"email": "someone@example.com"}},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 1, "{}", run.printed);
    let steps = run.steps();
    let failed: Vec<usize> = (0..steps.len())
        .filter(|index| steps[*index]["ok"] == false)
        .collect();
    assert_eq!(failed, [1, 2, 3, 4], "{}", run.printed);
    for index in failed {
        let error = steps[index]["error"].as_str().unwrap();
        assert!(error.contains("disabled"), "{error}");
        assert_eq!(steps[index]["skipped"], false);
    }
    assert!(run.printed.contains("4 steps failed"), "{}", run.printed);
    assert_eq!(result_failed(&run), 4);

    // The contact is identified, since contacts are on. Nothing else left the SDK.
    assert!(bench.server.named_users().contains_key(USER));
    assert_eq!(bench.server.events(), Vec::<Value>::new());
    for (method, path, _) in bench.seen() {
        assert!(!ANALYTICS_PATHS.contains(&path.as_str()), "{method} {path}");
        assert!(
            !path.starts_with("/api/channels/sdk/batch/"),
            "{method} {path}"
        );
        assert!(
            path == "/api/contacts/identify/v2_web" || !path.starts_with("/api/contacts/"),
            "{method} {path}"
        );
    }
    let channel = &bench.server.channels()[0];
    assert!(channel.tags.is_empty(), "{:?}", channel.tags);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drag_and_a_turn_of_the_wheel_are_skipped_like_a_click() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "pointer",
        json!(["contacts"]),
        json!([
            {"op": "click", "at": [200, 300]},
            {"op": "drag", "from": [300, 200], "to": [100, 200]},
            {"op": "drag", "points": [[300, 200, 0], [100, 200, 80]]},
            {"op": "wheel", "at": [200, 300], "dy": 120},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    let steps = run.steps();
    assert_eq!(steps.len(), 4);
    for step in steps {
        assert_eq!(step["skipped"], true, "{step}");
        assert_eq!(step["note"], "needs a window", "{step}");
    }
}

fn result_failed(run: &Outcome) -> u64 {
    run.result()["failed"].as_u64().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_request_fails_the_run_though_every_step_worked() {
    let bench = Bench::new().await;
    let refused = [
        (
            "GET",
            "/api/remote-data/app/",
            "/api/remote-data/app/*/web/",
            500,
        ),
        ("POST", "/api/contacts/", "/api/contacts/*", 403),
        ("PUT", "/api/web-channels/", "/api/web-channels/*", 403),
        (
            "PUT",
            "/api/channels/sdk/batch/",
            "/api/channels/sdk/batch/*",
            403,
        ),
        ("POST", "/warp9/", "/warp9/", 403),
    ];
    for (_, _, route, status) in refused {
        bench.server.fail_next(route, 1, status);
    }
    let flow = bench.flow(
        "refused",
        json!([
            "contacts",
            "tags_and_attributes",
            "analytics",
            "in_app_automation"
        ]),
        json!([
            {"op": "create"},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "contact.attributes", "set": {"email": "someone@example.com"}},
            {"op": "locale.set", "language": "en", "country": "GB"},
            {"op": "channel.tags", "group": "device", "set": ["desktop"]},
            {"op": "event", "name": "app_opened", "properties": {}},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    // Each step hands its change to the SDK, which sends it in the background.
    let steps = run.steps();
    assert!(steps.iter().all(|it| it["ok"] == true), "{}", run.printed);
    assert_eq!(run.code, 1, "{}", run.printed);
    let problems = run.problems();
    assert_eq!(problems.len(), refused.len(), "{problems:?}");
    for (method, path, _, status) in refused {
        let mut matching = problems.iter().filter(|it| {
            let is_there = it["path"].as_str().is_some_and(|it| it.starts_with(path));
            it["method"] == method && is_there
        });
        let problem = matching
            .next()
            .unwrap_or_else(|| panic!("no {method} {path} in {problems:?}"));
        assert_eq!(problem["status"], status, "{problem}");
        // It is named with the step that set it off.
        let step = run.step_of(&problem["seq"]);
        assert_eq!(problem["step"], json!(step), "{problem}");
        let op = step.map_or(json!("(start)"), |step| steps[step]["op"].clone());
        assert_eq!(problem["op"], op, "{problem}");
        let place = step.map_or(String::new(), |step| format!("{step} "));
        let told = format!(
            "  {place}{}: {method} {}: status {status}\n",
            problem["op"].as_str().unwrap(),
            problem["path"].as_str().unwrap()
        );
        assert!(run.printed.contains(&told), "{told}{}", run.printed);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_request_counts_though_the_sdk_recovers_from_it() {
    let bench = Bench::new().await;
    let listing = "/api/remote-data-contact/web/";
    // The SDK takes this for a token that ran out. It asks for a new one and tries again.
    bench
        .server
        .fail_next("/api/remote-data-contact/web/*", 1, 401);
    let flow = bench.flow(
        "recovers",
        json!(["contacts", "in_app_automation"]),
        json!([{"op": "create"}, {"op": "wait_for", "what": "idle", "timeout_ms": 15000}]),
    );

    let run = bench.run(&flow, &[]).await;

    let answers: Vec<u64> = run
        .recorded()
        .into_iter()
        .filter(|(_, path, _)| path.starts_with(listing))
        .map(|(_, _, status)| status)
        .collect();
    // A second refresh can follow, answered with 304, depending on how fast the answers come.
    let count = |status| answers.iter().filter(|it| **it == status).count();
    assert_eq!((count(200), count(401)), (1, 1), "{}", run.printed);
    assert_eq!(run.code, 1, "{}", run.printed);
    let problems = run.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0]["status"], 401);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_without_an_answer_fails_the_run() {
    let bench = Bench::new().await;
    let storage = bench.storage("install");
    // Nothing is asked for before there is a channel. This run makes one and gets no listing, so
    // the next run asks for it at its start.
    bench
        .server
        .fail_next("/api/remote-data/app/*/web/", 9, 500);
    let create = bench.flow(
        "create",
        json!(["in_app_automation"]),
        json!([{"op": "create"}]),
    );
    let first = bench.run(&create, &["--storage", &storage]).await;
    assert_eq!(first.steps()[0]["ok"], true, "{}", first.printed);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await;
    let listener = listener.unwrap();
    let hangs_up = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { while listener.accept().await.is_ok() {} });
    let flow = bench.flow(
        "hangs-up",
        json!(["in_app_automation"]),
        json!([{"op": "wait", "ms": 10}]),
    );

    let run = bench
        .run_with(&flow, &["--storage", &storage], |env| {
            env.insert("AIRSHIP_SITE", hangs_up);
        })
        .await;
    server.abort();

    assert_eq!(run.steps()[0]["ok"], true, "{}", run.printed);
    assert_eq!(run.code, 1, "{}", run.printed);
    let problems = run.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    let problem = &problems[0];
    assert_eq!(problem["step"], Value::Null, "{problem}");
    assert_eq!(problem["op"], "(start)", "{problem}");
    assert_eq!(problem["method"], "GET", "{problem}");
    assert_eq!(problem["status"], Value::Null, "{problem}");
    let told = format!(
        "  (start): GET {}: {}\n",
        problem["path"].as_str().unwrap(),
        problem["error"].as_str().unwrap()
    );
    assert!(run.printed.contains(&told), "{told}{}", run.printed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shutdown_that_loses_a_change_fails_the_run() {
    let bench = Bench::new().await;
    // The SDK keeps the change for later, and it is still there when the run ends.
    bench.server.fail_next("/api/contacts/*", 9, 500);
    let flow = bench.flow(
        "unsent",
        json!(["contacts", "tags_and_attributes"]),
        json!([
            {"op": "create"},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "contact.attributes", "set": {"email": "someone@example.com"}},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    let steps = run.steps();
    assert!(steps.iter().all(|it| it["ok"] == true), "{}", run.printed);
    assert!(run.result()["shutdown"]["error"].is_string());
    assert_eq!(run.code, 1, "{}", run.printed);
    let problems = run.problems();
    let last = problems.last().unwrap();
    assert_eq!(last["step"], Value::Null, "{last}");
    assert_eq!(last["op"], "(end)", "{last}");
    assert_eq!(last["method"], Value::Null, "{last}");
    let why = last["error"].as_str().unwrap();
    assert!(why.contains("did not shut down in order"), "{why}");
    let told = format!("  (end): {why}\n");
    assert!(run.printed.contains(&told), "{told}{}", run.printed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_required_step_that_fails_stops_the_run() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "required",
        json!(["contacts", "in_app_automation"]),
        json!([
            {"op": "create"},
            {"op": "wait_for", "what": "scene", "timeout_ms": 300, "required": true},
            {"op": "contact.identify", "id": "${TEST_USER}"},
        ]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 1, "{}", run.printed);
    let steps = run.steps();
    assert_eq!(steps[1]["ok"], false);
    assert!(steps[1]["error"].as_str().unwrap().contains("300 ms"));
    assert_eq!(steps[2]["ok"], false);
    assert_eq!(steps[2]["skipped"], true);
    assert_eq!(run.result()["stopped"], true);
    assert_eq!(result_failed(&run), 1);
    assert!(bench.server.named_users().is_empty());
}

/// The temporary install of a run that knows one of these contacts.
fn install_of(contacts: &BTreeSet<String>) -> Option<PathBuf> {
    let knows_one = |file: fs::DirEntry| {
        let text = fs::read_to_string(file.path()).unwrap_or_default();
        contacts.iter().any(|id| text.contains(id))
    };
    let mut dirs = fs::read_dir(std::env::temp_dir()).unwrap().flatten();
    let install = dirs.find(|dir| {
        dir.file_name().to_string_lossy().starts_with("live-check-")
            && fs::read_dir(dir.path()).is_ok_and(|files| files.flatten().any(knows_one))
    });
    install.map(|dir| dir.path())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_interrupted_run_ends_in_order_and_says_at_which_step() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "interrupted",
        json!(["contacts", "tags_and_attributes", "analytics"]),
        json!([
            {"op": "create"},
            {"op": "event", "name": "app_opened", "properties": {}},
            {"op": "wait", "ms": 1000},
            {"op": "channel.tags", "group": "device", "set": ["one"]},
            {"op": "contact.identify", "id": "${TEST_USER}"},
        ]),
    );
    // The event leaves during the wait, and is still without an answer when the tags have theirs.
    let late = Duration::from_millis(2500);
    bench.server.delay_next("/warp9/", 1, late);
    let mut install = None;
    let stop = async {
        let tags = "/api/channels/sdk/batch/*";
        bench.server.wait_for_requests(tags, 1).await;
        install = install_of(&bench.contact_ids());
    };

    let run = bench.run_until(stop, &flow).await;

    assert_eq!(run.code, 1, "{}", run.printed);
    assert_eq!(run.recorded(), bench.seen());
    let result = run.result();
    assert_eq!(result["interrupted"], "during step 3, channel.tags");
    assert_eq!(result["stopped"], false);
    let steps = run.steps();
    assert_eq!(steps[3]["ok"], true);
    assert_eq!(steps[4]["skipped"], true);
    assert_eq!(steps[4]["note"], "not run: the run was interrupted");
    assert!(bench.server.named_users().is_empty());
    for told in [
        "live_check: interrupted, shutting down the SDK",
        "the run was interrupted during step 3, channel.tags: 1 step was not run",
    ] {
        assert!(run.printed.contains(told), "{}", run.printed);
    }
    let install = install.expect("a temporary install while the run goes on");
    assert!(!install.exists(), "{} is left", install.display());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_that_is_interrupted_counts_as_failed() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "interrupted-create",
        json!(["contacts"]),
        json!([{"op": "create"}, {"op": "channel.id"}]),
    );
    let channels = "/api/web-channels";
    let late = Duration::from_millis(500);
    bench.server.delay_next(channels, 1, late);
    let stop = async {
        bench.server.wait_for_requests(channels, 1).await;
    };

    let run = bench.run_until(stop, &flow).await;

    assert_eq!(run.code, 1, "{}", run.printed);
    assert_eq!(run.result()["interrupted"], "during step 0, create");
    assert_eq!(result_failed(&run), 1);
    let steps = run.steps();
    assert_eq!(steps[0]["ok"], false);
    assert_eq!(steps[0]["error"], "interrupted");
    assert_eq!(steps[1]["skipped"], true);
    // The answer came when the step was over.
    let create = &run.requests("POST", channels)[0];
    assert_eq!(create["status"], 201);
    assert_eq!(run.step_of(&create["seq"]), Some(0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_is_interrupted_before_its_first_step_fails_too() {
    let bench = Bench::new().await;
    let steps = json!([{"op": "create"}, {"op": "channel.id"}]);
    let flow = bench.flow("interrupted-start", json!(["contacts"]), steps);

    let run = bench.run_until(std::future::ready(()), &flow).await;

    assert_eq!(run.code, 1, "{}", run.printed);
    assert_eq!(run.result()["interrupted"], "before the first step");
    assert_eq!(result_failed(&run), 0);
    assert!(run.steps().iter().all(|step| step["skipped"] == true));
    assert!(bench.server.channels().is_empty());
    let told = "the run was interrupted before the first step: 2 steps were not run";
    assert!(run.printed.contains(told), "{}", run.printed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_token_is_removed_wherever_it_turns_up() {
    let bench = Bench::new().await;
    // The flow hands the token to the server in a tag, and the server hands it back.
    let flow = bench.flow(
        "leaky",
        json!(["contacts", "tags_and_attributes"]),
        json!([
            {"op": "create"},
            {"op": "channel.tags", "group": "leaks", "set": ["t-${AIRSHIP_TOKEN}"]},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
            // The SDK refuses this group and names it in its error.
            {"op": "channel.tags", "group": "ua_${AIRSHIP_TOKEN}", "set": ["x"]},
        ]),
    );
    bench.server.respond_next(
        "/api/channels/sdk/batch/*",
        1,
        200,
        json!({"ok": true, "echo": format!("Bearer {TOKEN}")}),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 1, "{}", run.printed);
    let written = run.written();
    assert!(!written.contains(TOKEN));
    assert!(!run.printed.contains(TOKEN));
    let edits: Vec<Value> = run
        .recording()
        .into_iter()
        .filter(|line| {
            line["path"]
                .as_str()
                .unwrap()
                .starts_with("/api/channels/sdk/batch/")
        })
        .collect();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0]["body"]["tags"]["set"]["leaks"],
        json!(["t-<token>"])
    );
    assert_eq!(edits[0]["response_body"]["echo"], "Bearer <token>");
    // The step that failed is named in the output without what the variable held.
    assert!(run.printed.contains("<token>"), "{}", run.printed);

    // The token of the contact is a credential as well. The server sent one.
    let identifies = run.requests("POST", "/api/contacts/identify/v2_web");
    assert!(!identifies.is_empty());
    for line in identifies {
        assert_eq!(line["response_body"]["token"], "<contact-token>", "{line}");
    }
    assert!(!written.contains("contact-token-"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_contact_has_one_stand_in_wherever_the_run_names_it() {
    let bench = Bench::new().await;
    let storage = bench.storage("install");
    let features = json!([
        "contacts",
        "tags_and_attributes",
        "analytics",
        "in_app_automation"
    ]);
    let edit = json!({"op": "contact.attributes", "set": {"email": "someone@example.com"}});
    let event = json!({"op": "event", "name": "app_opened", "properties": {}});
    let idle = json!({"op": "wait_for", "what": "idle", "timeout_ms": 15000});
    let sign_in = bench.flow(
        "sign-in",
        features.clone(),
        json!([
            {"op": "create"},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            edit,
            event,
            idle,
        ]),
    );
    let next_start = bench.flow("next-start", features, json!([edit, event, idle]));

    let first = bench.run(&sign_in, &["--storage", &storage]).await;
    let second = bench.run(&next_start, &["--storage", &storage]).await;

    // The second run has the contact from its storage. No answer names it, only the requests do.
    let identify = "/api/contacts/identify/v2_web";
    assert_eq!(second.requests("POST", identify), Vec::<Value>::new());
    // It has the listing of the contact from there too, so only the first run asks for it.
    let listing = format!("/api/remote-data-contact/web/{}", first.stand_in());
    assert!(
        !first.requests("GET", &listing).is_empty(),
        "{}",
        first.printed
    );
    let ids = bench.contact_ids();
    for (run, stand_in) in [(&first, first.stand_in()), (&second, "<contact-1>".into())] {
        assert_eq!(run.code, 0, "{}", run.printed);
        for id in &ids {
            assert!(!run.printed.contains(id), "{id}: {}", run.printed);
            assert!(!run.written().contains(id), "{id} is in a file");
        }
        let path = format!("/api/contacts/{stand_in}");
        assert_eq!(run.requests("POST", &path).len(), 1, "{}", run.printed);
        assert!(run.result()["steps"].to_string().contains(&path));
        let events = run.requests("POST", "/warp9/");
        assert!(!events.is_empty(), "{}", run.printed);
        for line in events {
            assert_eq!(line["headers"]["x-ua-contact-id"], stand_in, "{line}");
            let device = &line["body"][0]["data"]["device"];
            assert_eq!(device["contact_id"], stand_in, "{line}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn storage_keeps_the_install_and_signing_out_leaves_the_contact() {
    let bench = Bench::new().await;
    let storage = bench.storage("install");
    let sign_in = bench.flow(
        "sign-in",
        json!(["contacts", "tags_and_attributes"]),
        json!([
            {"op": "create"},
            {"op": "contact.identify", "id": "${TEST_USER}"},
            {"op": "channel.id", "save_as": "channel"},
            {"op": "wait_for", "what": "idle", "timeout_ms": 15000},
        ]),
    );

    let first = bench.run(&sign_in, &["--storage", &storage]).await;
    assert_eq!(first.code, 0, "{}", first.printed);
    let second = bench.run(&sign_in, &["--storage", &storage]).await;
    assert_eq!(second.code, 0, "{}", second.printed);

    // The second run is the same install: no second channel.
    assert_eq!(bench.server.channels().len(), 1);
    assert_eq!(
        first.result()["saved"]["channel"],
        second.result()["saved"]["channel"]
    );
    assert_eq!(
        second.requests("POST", "/api/web-channels"),
        Vec::<Value>::new()
    );
    assert_eq!(second.result()["storage"]["kept"], true);
    let channel = bench.server.channels()[0].clone();
    let user = bench.server.named_users()[USER].clone();
    assert_eq!(channel.contact_id.as_deref(), Some(user.as_str()));

    let out = bench
        .run(&flow_file("sign-out.json"), &["--storage", &storage])
        .await;

    assert_eq!(out.code, 0, "{}", out.printed);
    let steps = out.steps();
    assert_eq!(steps.len(), 6);
    assert!(steps.iter().all(|it| it["ok"] == true), "{}", out.printed);
    // The channel has left the contact of the user.
    let channel = bench.server.channel(&channel.id).unwrap();
    assert_ne!(channel.contact_id.as_deref(), Some(user.as_str()));
    assert!(bench.server.contact(&user).unwrap().channels.is_empty());
    assert_eq!(bench.server.violations(), []);

    // Without --storage a run is a new install, and nothing of it stays behind.
    let fresh = bench.run(&sign_in, &[]).await;
    assert_eq!(fresh.code, 0, "{}", fresh.printed);
    assert_eq!(bench.server.channels().len(), 2);
    assert_eq!(fresh.result()["storage"]["kept"], false);
    assert_eq!(fresh.result()["storage"]["left_on_disk"], Value::Null);
}

/// A `git add` must not take a recording, nor an install with the token of its contact.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn git_ignores_the_directories_that_the_tool_creates() {
    let bench = Bench::new().await;
    let idle = json!({"op": "wait_for", "what": "idle", "timeout_ms": 15000});
    let steps = json!([{"op": "create"}, idle]);
    let flow = bench.flow("start", json!(["contacts"]), steps);
    let recording = bench.storage("recordings/first");
    let install = bench.storage("installs/first");

    let run = bench
        .run(&flow, &["--out", &recording, "--storage", &install])
        .await;

    assert_eq!(run.code, 0, "{}", run.printed);
    for dir in [recording, install] {
        let ignored = fs::read_to_string(Path::new(&dir).join(".gitignore"));
        assert_eq!(ignored.ok().as_deref(), Some("*\n"), "{dir}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_existed_before_gets_no_gitignore() {
    let bench = Bench::new().await;
    let idle = json!({"op": "wait_for", "what": "idle", "timeout_ms": 15000});
    let steps = json!([{"op": "create"}, idle]);
    let flow = bench.flow("start", json!(["contacts"]), steps);
    let install = bench.storage("install");
    fs::create_dir(&install).unwrap();

    let run = bench.run(&flow, &["--storage", &install]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    for (dir, holds) in [
        (run.dir.path(), "result.json"),
        (Path::new(&install), "lock"),
    ] {
        assert!(dir.join(holds).exists(), "{}", dir.display());
        assert!(!dir.join(".gitignore").exists(), "{}", dir.display());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_data_for_the_contact_alone_is_not_taken_for_all_that_the_project_serves() {
    let bench = Bench::new().await;
    list(&bench.server, json!([on_screen("on-home", "home")]));
    let storage = bench.storage("install");
    let features = json!(["contacts", "in_app_automation"]);
    let idle = json!({"op": "wait_for", "what": "idle", "timeout_ms": 15000});
    let start = bench.flow(
        "start",
        features.clone(),
        json!([{"op": "create"}, idle.clone()]),
    );
    let leave = bench.flow(
        "leave",
        features,
        json!([{"op": "create"}, {"op": "contact.reset"}, idle]),
    );

    let first = bench.run(&start, &["--storage", &storage]).await;
    // The install has the remote data of the app by now, so the server answers that nothing
    // changed. The contact is new to the install, and its remote data comes.
    let second = bench.run(&leave, &["--storage", &storage]).await;

    assert_eq!(first.code, 0, "{}", first.printed);
    let told = "the project serves 1 automation";
    assert!(first.printed.contains(told), "{}", first.printed);
    let from_app = first.result()["project"]["app_answers"].as_u64();
    assert!(from_app.is_some_and(|count| count > 0), "{}", first.printed);
    assert_eq!(second.code, 0, "{}", second.printed);
    let project = second.json("automations.json");
    let sources: Vec<&str> = project["listings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["source"].as_str().unwrap())
        .collect();
    assert!(!sources.is_empty(), "{}", second.printed);
    assert!(sources.iter().all(|it| *it == "contact"), "{sources:?}");
    let wrong = "the project serves 0 automations";
    assert!(!second.printed.contains(wrong), "{}", second.printed);
    let told = "what the project serves to everyone is not known here";
    assert!(second.printed.contains(told), "{}", second.printed);
    assert_eq!(second.result()["project"]["app_answers"], 0);
    let notes = project["notes"].to_string();
    assert!(notes.contains("no remote data for the app"), "{notes}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_saves_what_the_project_serves() {
    let bench = Bench::new().await;
    let flow = bench.flow(
        "export",
        json!(["in_app_automation"]),
        json!([{"op": "create"}, {"op": "wait_for", "what": "idle", "timeout_ms": 15000}]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    // The listing is saved as it came.
    let listings = run.requests(
        "GET",
        &format!("/api/remote-data/app/{}/web/", bench.server.app_key()),
    );
    let served = listings.iter().find(|line| line["status"] == 200).unwrap();
    let file = format!(
        "remote-data/{:04}-app.json",
        served["seq"].as_u64().unwrap()
    );
    assert_eq!(run.json(&file), served["response_body"]);

    let project = run.json("automations.json");
    let automations = project["automations"].as_array().unwrap();
    assert_eq!(automations.len(), 8);
    let by_name = |name: &str| {
        automations
            .iter()
            .find(|it| it["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {project}"))
    };

    let survey = by_name("Trip survey");
    assert_eq!(survey["kind"], "in_app_message");
    assert_eq!(survey["message_type"], "layout");
    assert_eq!(survey["presentation"], "modal");
    assert_eq!(survey["can_display"], true);
    assert_eq!(survey["why_not"], Value::Null);
    let triggers = survey["triggers"].as_array().unwrap();
    assert_eq!(triggers.len(), 2);
    assert_eq!(triggers[0]["type"], "custom_event_count");
    assert_eq!(triggers[0]["goal"], 1);
    assert_eq!(
        triggers[0]["predicate"],
        "event_name equals \"trip_completed\""
    );
    assert_eq!(triggers[1]["type"], "screen");
    assert_eq!(triggers[1]["predicate"], "equals \"survey\"");
    assert_eq!(survey["audience"], "everyone");

    // The message of each schedule is a fixture for the scene view.
    let scene_file = survey["scene_file"].as_str().unwrap();
    let scene = run.json(scene_file);
    assert_eq!(scene["display_type"], "layout");
    assert_eq!(scene["name"], "Trip survey");
    assert!(scene["display"]["layout"]["view"].is_object());
    let messages = automations
        .iter()
        .filter(|it| it["kind"] == "in_app_message")
        .count();
    assert_eq!(fs::read_dir(run.path("scenes")).unwrap().count(), messages);
    assert_eq!(messages, 6);

    assert_eq!(by_name("Home hero")["presentation"], "embedded");
    assert_eq!(by_name("Weather notice")["message_type"], "banner");
    assert_eq!(by_name("Booking confirmed")["message_type"], "modal");
    let checkout = by_name("Abandoned checkout");
    assert_eq!(checkout["triggers"][0]["type"], "chain");
    assert_eq!(checkout["delay"]["seconds"], 1);
    let kinds = names(&Value::Array(
        automations.iter().map(|it| it["kind"].clone()).collect(),
    ))
    .join(" ");
    assert!(
        kinds.contains("actions") && kinds.contains("deferred"),
        "{kinds}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_says_which_messages_this_sdk_cannot_display() {
    let bench = Bench::new().await;
    let mut odd = on_screen("odd-view", "a");
    odd["message"]["display"]["layout"]["view"] = json!({"type": "hologram"});
    let mut custom_view = on_screen("custom-view", "b");
    custom_view["message"]["display"]["layout"]["view"] =
        json!({"type": "custom_view", "name": "seat_map"});
    let mut custom = on_screen("custom", "c");
    custom["message"]["display_type"] = json!("custom");
    custom["message"]["display"] = json!({"custom": {"anything": 1}});
    let mut broken = on_screen("broken", "d");
    broken["message"]["display_type"] = json!("carousel");
    let mut later = on_screen("later", "e");
    later["start"] = json!("2030-01-01T00:00:00");
    later["end"] = json!("2031-01-01T00:00:00");
    later["limit"] = json!(3);
    later["interval"] = json!(60);
    later["audience"] = json!({"new_user": true, "miss_behavior": "skip"});
    list(
        &bench.server,
        json!([odd, custom_view, custom, broken, later]),
    );
    let flow = bench.flow(
        "odd",
        json!(["in_app_automation"]),
        json!([{"op": "create"}, {"op": "wait_for", "what": "idle", "timeout_ms": 15000}]),
    );

    let run = bench.run(&flow, &[]).await;

    assert_eq!(run.code, 0, "{}", run.printed);
    let project = run.json("automations.json");
    let by_id = |id: &str| {
        project["automations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {project}"))
            .clone()
    };
    let odd = by_id("odd-view");
    assert_eq!(odd["can_display"], false);
    assert!(
        odd["why_not"].as_str().unwrap().contains("hologram"),
        "{odd}"
    );
    let custom_view = by_id("custom-view");
    assert_eq!(custom_view["can_display"], false);
    assert!(
        custom_view["why_not"]
            .as_str()
            .unwrap()
            .contains("seat_map")
    );
    assert_eq!(
        names(&custom_view["needs_from_app"]),
        ["custom view seat_map"]
    );
    let custom = by_id("custom");
    assert_eq!(custom["message_type"], "custom");
    assert_eq!(custom["can_display"], false);
    assert_eq!(
        names(&custom["needs_from_app"]),
        ["custom message delegate"]
    );
    let broken = by_id("broken");
    assert_eq!(broken["can_display"], false);
    assert!(
        broken["why_not"].as_str().unwrap().contains("carousel"),
        "{broken}"
    );
    let later = by_id("later");
    assert_eq!(later["can_display"], true);
    assert_eq!(later["start"], "2030-01-01T00:00:00");
    assert_eq!(later["end"], "2031-01-01T00:00:00");
    assert_eq!(later["limits"]["limit"], 3);
    assert_eq!(later["limits"]["interval_seconds"], 60);
    assert!(
        later["audience"].as_str().unwrap().contains("new_user"),
        "{later}"
    );
    assert!(run.path("scenes/odd-view.json").exists());
}
