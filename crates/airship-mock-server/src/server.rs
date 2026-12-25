//! The HTTP and WebSocket front of a [`Backend`], and the calls it makes to push services.

use crate::autopush::ClientMessage;
use crate::backend::Backend;
use crate::log::LoggedRequest;
use crate::recording::Direction;
use crate::reply::Reply;
use crate::request::Request;
use crate::schema::{autopush::client_message, validate};
use crate::webpush::Subscription;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{any, get, post};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

const AUTOPUSH_PATH: &str = "/_autopush";
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const POLICY_VIOLATION: u16 = 1008;

pub fn router(backend: Arc<Backend>, http: reqwest::Client) -> Router {
    let push = {
        let backend = backend.clone();
        post(
            move |body: String| async move { respond(push_from_control(&backend, &http, &body).await) },
        )
    };
    Router::new()
        .route("/_mock/push", push)
        .route("/_mock/state", get(snapshot))
        .route(AUTOPUSH_PATH, any(accept_socket))
        .fallback(handle)
        .with_state(backend)
}

async fn handle(State(backend): State<Arc<Backend>>, request: axum::extract::Request) -> Response {
    let (parts, body) = request.into_parts();
    let raw_body = match to_bytes(body, MAX_REQUEST_BYTES).await {
        Ok(body) => body.to_vec(),
        Err(error) => return respond(failure(413, &error.to_string())),
    };
    let query = parts.uri.query().unwrap_or_default();
    let request = Request {
        method: parts.method.to_string(),
        target: match parts.uri.path_and_query() {
            Some(target) => target.as_str().into(),
            None => parts.uri.path().into(),
        },
        path: parts.uri.path().into(),
        query: url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect(),
        headers: parts
            .headers
            .iter()
            .map(|(name, value)| {
                let value = String::from_utf8_lossy(value.as_bytes());
                (name.to_string(), value.into_owned())
            })
            .collect(),
        raw_body,
    };
    let (reply, delay) = backend.answer(&request);
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    respond(reply)
}

fn respond(reply: Reply) -> Response {
    let mut response = Response::builder().status(reply.status);
    for (name, value) in reply.headers {
        response = response.header(name, value);
    }
    response.body(Body::from(reply.body)).unwrap_or_else(|_| {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
        response
    })
}

fn failure(status: u16, reason: &str) -> Reply {
    Reply::json(status, &json!({ "ok": false, "error": reason }))
}

async fn snapshot(State(backend): State<Arc<Backend>>) -> Response {
    respond(Reply::json(200, &backend.state.lock().snapshot()))
}

async fn accept_socket(State(backend): State<Arc<Backend>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .protocols(["push-notification"])
        .on_upgrade(move |socket| serve_socket(backend, socket))
}

async fn serve_socket(backend: Arc<Backend>, mut socket: WebSocket) {
    let (outbox, mut outgoing) = mpsc::unbounded_channel::<Value>();
    let mut connection = backend.state.lock().autopush.connect(outbox);
    let url = format!(
        "{}{AUTOPUSH_PATH}",
        backend.base_url.replacen("http", "ws", 1)
    );
    let record = |direction: Direction, message: &Value| {
        if let Some(recording) = &backend.recording {
            recording.socket_message(&url, AUTOPUSH_PATH, direction, message);
        }
    };
    loop {
        tokio::select! {
            Some(message) = outgoing.recv() => {
                record(Direction::Out, &message);
                if socket.send(Message::text(message.to_string())).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => {
                let text = match incoming {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => break,
                };
                let body = serde_json::from_str(&text).unwrap_or_else(|_| text.as_str().into());
                record(Direction::In, &body);
                let problems = receive(&backend, &mut connection, &body);
                let refusal = problems.first().cloned();
                let request = LoggedRequest {
                    method: "WS".into(),
                    path: AUTOPUSH_PATH.into(),
                    query: Vec::new(),
                    headers: Vec::new(),
                    body,
                    status: 0,
                    violations: problems,
                };
                backend.log(backend.state.lock(), request);
                if let Some(reason) = refusal {
                    let frame = CloseFrame {
                        code: POLICY_VIOLATION,
                        // A close frame holds at most 123 bytes of reason.
                        reason: reason.chars().take(40).collect::<String>().into(),
                    };
                    let _ = socket.send(Message::Close(Some(frame))).await;
                    break;
                }
            }
        }
    }
    backend.state.lock().autopush.disconnect(&connection);
}

/// Returns what was wrong with the message.
fn receive(
    backend: &Backend,
    connection: &mut crate::autopush::Connection,
    body: &Value,
) -> Vec<String> {
    let problems = validate(body, client_message);
    if !problems.is_empty() {
        return problems;
    }
    let message = if body == &json!({}) {
        Ok(ClientMessage::Ping)
    } else {
        serde_json::from_value(body.clone())
    };
    let result = message
        .map_err(|error| error.to_string())
        .and_then(|message| {
            let mut state = backend.state.lock();
            state
                .autopush
                .receive(connection, message, &backend.base_url)
        });
    result.err().into_iter().collect()
}

/// Why a push message did not reach its push service.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PushError {
    #[error("unknown channel \"{0}\"")]
    UnknownChannel(String),
    #[error("channel \"{0}\" has no push subscription")]
    NotSubscribed(String),
    #[error("the push payload must be a JSON object")]
    NotAnObject,
    #[error("the message could not be encrypted: {0}")]
    Encryption(String),
    #[error("the push service is unreachable: {0}")]
    Unreachable(String),
    #[error("the push service answered {0}")]
    Refused(u16),
}

/// Encrypts `payload` for `channel_id` and posts it to the channel's push endpoint.
pub async fn send_push(
    backend: &Backend,
    http: &reqwest::Client,
    channel_id: &str,
    mut payload: Value,
) -> Result<(), PushError> {
    let subscription = {
        let state = backend.state.lock();
        let channel = state
            .channels
            .get(channel_id)
            .ok_or_else(|| PushError::UnknownChannel(channel_id.into()))?;
        Subscription::from_registration(&channel.registration)
            .ok_or_else(|| PushError::NotSubscribed(channel_id.into()))?
    };
    let members = payload.as_object_mut().ok_or(PushError::NotAnObject)?;
    members.insert("channel_id".into(), channel_id.into());
    members
        .entry("send_id")
        .or_insert_with(|| Uuid::new_v4().to_string().into());

    let body = subscription
        .encrypt(payload.to_string().as_bytes())
        .map_err(PushError::Encryption)?;
    let now = crate::time::now().timestamp();
    let response = http
        .post(subscription.endpoint.clone())
        .header(
            "Authorization",
            backend.vapid.authorization(&subscription.endpoint, now),
        )
        .header("TTL", "3600")
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .body(body)
        .send()
        .await
        .map_err(|error| PushError::Unreachable(error.to_string()))?;
    match response.status() {
        status if status.is_success() => Ok(()),
        status => Err(PushError::Refused(status.as_u16())),
    }
}

/// The body is the push payload. Without a `channel_id` it goes to every subscribed channel.
async fn push_from_control(backend: &Backend, http: &reqwest::Client, body: &str) -> Reply {
    let payload: Value = match serde_json::from_str(body) {
        Ok(payload) => payload,
        Err(error) => return failure(400, &format!("the body is not JSON: {error}")),
    };
    let targets: Vec<String> = match payload.get("channel_id").and_then(Value::as_str) {
        Some(id) => vec![id.into()],
        None => {
            let state = backend.state.lock();
            let subscribed = state
                .channels
                .values()
                .filter(|channel| Subscription::from_registration(&channel.registration).is_some());
            subscribed.map(|channel| channel.id.clone()).collect()
        }
    };
    if targets.is_empty() {
        return failure(409, "no channel has a push subscription");
    }
    for channel_id in &targets {
        if let Err(error) = send_push(backend, http, channel_id, payload.clone()).await {
            return failure(502, &error.to_string());
        }
    }
    Reply::json(200, &json!({ "ok": true, "sent_to": targets }))
}
