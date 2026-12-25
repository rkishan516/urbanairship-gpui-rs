//! Runs the mock server on its own, for the demo app, the parity tools and for poking at it with
//! curl.

use airship_mock_server::{DEFAULT_SCENE_EVENT, LoggedRequest, MockServer};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str =
    "usage: airship-mock-server [--port N] [--record FILE] [--scene FILE [--scene-event NAME]]";

#[derive(Debug, Default, PartialEq)]
struct Options {
    help: bool,
    port: u16,
    /// Where the recording of every request goes.
    record: Option<PathBuf>,
    /// The file whose scene replaces the in-app automations.
    scene: Option<PathBuf>,
    scene_event: Option<String>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let options = match options_from(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if options.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match run(options).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

/// Serves until the process is stopped. Returns early only with what kept it from starting.
async fn run(options: Options) -> Result<(), String> {
    let scene = options.scene.as_deref().map(read_scene).transpose()?;
    let mut builder = MockServer::builder()
        .port(options.port)
        .adopt_unknown_ids(true)
        .on_request(print);
    if let Some(file) = &options.record {
        let cannot_write = |error| format!("cannot write {}: {error}", file.display());
        builder = builder.record_to(file).map_err(cannot_write)?;
    }
    let cannot_listen = |error| format!("cannot listen on 127.0.0.1:{}: {error}", options.port);
    let server = builder.start().await.map_err(cannot_listen)?;
    if let (Some(scene), Some(file)) = (scene, &options.scene) {
        let event = options
            .scene_event
            .as_deref()
            .unwrap_or(DEFAULT_SCENE_EVENT);
        let not_a_scene = |error| format!("cannot use {}: {error}", file.display());
        server.set_only_scene(scene, event).map_err(not_a_scene)?;
    }

    println!("url               {}", server.url());
    println!("app key           {}", server.app_key());
    println!("app token         {}", server.token());
    println!("vapid public key  {}", server.vapid_public_key());
    println!("push service      {}", server.push_url());
    println!("send a push       POST {}/_mock/push", server.url());
    println!("inspect           GET  {}/_mock/state", server.url());
    std::future::pending().await
}

fn read_scene(file: &Path) -> Result<Value, String> {
    let cannot_read =
        |error: &dyn std::fmt::Display| format!("cannot read {}: {error}", file.display());
    let text = std::fs::read_to_string(file).map_err(|error| cannot_read(&error))?;
    serde_json::from_str(&text).map_err(|error| cannot_read(&error))
}

fn options_from(mut arguments: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut seen = Vec::new();
    while let Some(flag) = arguments.next() {
        if seen.contains(&flag) {
            return Err(format!("{flag} is given twice"));
        }
        let mut value = |what: &str| arguments.next().ok_or(format!("{flag} needs {what}"));
        match flag.as_str() {
            "--help" | "-h" => options.help = true,
            "--port" => {
                let port = value("a number")?;
                let not_a_port = |_| format!("\"{port}\" is not a port");
                options.port = port.parse().map_err(not_a_port)?;
            }
            "--record" => options.record = Some(value("a file")?.into()),
            "--scene" => options.scene = Some(value("a file")?.into()),
            "--scene-event" => options.scene_event = Some(value("the name of an event")?),
            other => return Err(format!("unknown argument \"{other}\"")),
        }
        seen.push(flag);
    }
    if options.scene_event.is_some() && options.scene.is_none() {
        return Err("--scene-event needs --scene".into());
    }
    Ok(options)
}

fn print(request: &LoggedRequest) {
    let LoggedRequest {
        method,
        path,
        status,
        violations,
        ..
    } = request;
    match (method.as_str(), request.body["messageType"].as_str()) {
        ("WS", kind) => println!("WS   {path} {}", kind.unwrap_or("ping")),
        _ => println!("{method:<4} {path} {status}"),
    }
    for reason in violations {
        println!("     VIOLATION {reason}");
    }
}
