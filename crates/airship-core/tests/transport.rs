//! The real HTTP transport against a server on this machine.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use airship_core::{Error, HttpRequest, Method, ReqwestTransport, Transport};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const MIB: usize = 1024 * 1024;

/// Answers one request with `head` and `mebibytes` of zeros, then closes the connection.
async fn fetch(head: &str, mebibytes: usize) -> Result<usize, Error> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let head = format!("HTTP/1.1 200 OK\r\n{head}\r\n");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0; 4096]).await.unwrap();
        socket.write_all(head.as_bytes()).await.unwrap();
        for _ in 0..mebibytes {
            // The client may hang up at any point.
            if socket.write_all(&vec![0; MIB]).await.is_err() {
                return;
            }
        }
        let _ = socket.shutdown().await;
    });
    let request = HttpRequest {
        method: Method::Get,
        url,
        headers: Vec::new(),
        body: None,
        timeout: Duration::from_secs(20),
    };
    let response = ReqwestTransport::new().unwrap().send(request).await;
    server.await.unwrap();
    response.map(|response| response.body.len())
}

#[tokio::test]
async fn a_response_that_is_too_large_is_refused() {
    assert_eq!(fetch("", 32).await, Ok(32 * MIB));
    for (head, mebibytes) in [("", 33), ("Content-Length: 34000000\r\n", 0)] {
        let refused = fetch(head, mebibytes).await;
        assert!(
            matches!(refused, Err(Error::InvalidResponse(_))),
            "{refused:?}"
        );
    }
}

#[tokio::test]
async fn redirects_are_returned_and_not_followed() {
    let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api", origin.local_addr().unwrap());
    let location = format!("http://{}/", elsewhere.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = origin.accept().await.unwrap();
        let _ = socket.read(&mut [0; 4096]).await.unwrap();
        let answer = format!(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n"
        );
        socket.write_all(answer.as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
    });

    let request = HttpRequest {
        method: Method::Post,
        url,
        headers: vec![("X-UA-Appkey".into(), "secret".into())],
        body: Some(b"{}".to_vec()),
        timeout: Duration::from_secs(5),
    };
    let response = ReqwestTransport::new().unwrap().send(request).await;
    assert_eq!(response.unwrap().status, 307);
    server.await.unwrap();
    let followed = tokio::time::timeout(Duration::from_millis(200), elsewhere.accept()).await;
    assert!(followed.is_err());
}
