//! Runs the mock server on its own, for the demo app and for poking at it with curl.

use airship_mock_server::{LoggedRequest, MockServer};
use std::process::ExitCode;

const USAGE: &str = "usage: airship-mock-server [--port N]";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let port = match port_from(std::env::args().skip(1)) {
        Ok(port) => port,
        Err(problem) => {
            eprintln!("{problem}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let started = MockServer::builder()
        .port(port)
        .adopt_unknown_ids(true)
        .on_request(print)
        .start()
        .await;
    let server = match started {
        Ok(server) => server,
        Err(error) => {
            eprintln!("cannot listen on 127.0.0.1:{port}: {error}");
            return ExitCode::FAILURE;
        }
    };

    println!("url               {}", server.url());
    println!("app key           {}", server.app_key());
    println!("app token         {}", server.token());
    println!("vapid public key  {}", server.vapid_public_key());
    println!("push service      {}", server.push_url());
    println!("send a push       POST {}/_mock/push", server.url());
    println!("inspect           GET  {}/_mock/state", server.url());
    std::future::pending().await
}

fn port_from(mut arguments: impl Iterator<Item = String>) -> Result<u16, String> {
    let port = match arguments.next().as_deref() {
        None => return Ok(0),
        Some("--port") => arguments.next().ok_or("--port needs a number")?,
        Some(other) => return Err(format!("unknown argument \"{other}\"")),
    };
    match arguments.next() {
        Some(extra) => Err(format!("unexpected argument \"{extra}\"")),
        None => port
            .parse()
            .map_err(|_| format!("\"{port}\" is not a port")),
    }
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
