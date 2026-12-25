//! Turns checked requests into answers.

use crate::audience::{AssociatedChannel, Batch};
use crate::autopush::{PUSH_PATH, Push};
use crate::endpoint::Endpoint;
use crate::images;
use crate::log::{LoggedRequest, Violation};
use crate::recording::Recording;
use crate::remote_data::Document;
use crate::reply::{Rejection, Reply};
use crate::request::{Credentials, Request};
use crate::state::{IdentifyAction, State};
use crate::time;
use crate::webpush::{Vapid, verify_vapid};
use parking_lot::{Mutex, MutexGuard};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::watch;

pub type Observer = Box<dyn Fn(&LoggedRequest) + Send + Sync>;

pub struct Backend {
    pub base_url: String,
    pub credentials: Credentials,
    pub vapid: Vapid,
    pub state: Mutex<State>,
    /// How many requests have been logged, for anyone waiting on one.
    pub logged: watch::Sender<usize>,
    pub observer: Option<Observer>,
    pub recording: Option<Recording>,
}

impl Backend {
    /// Answers one request and says how long to hold the answer back.
    pub fn answer(&self, request: &Request) -> (Reply, Duration) {
        let mut delay = Duration::ZERO;
        let mut state = self.state.lock();
        let result = self.route(request, &mut state, &mut delay);
        let (reply, violations) = match result {
            Ok(reply) => (reply, Vec::new()),
            Err(rejection) if rejection.is_violation => (rejection.reply(), rejection.reasons),
            Err(rejection) => (rejection.reply(), Vec::new()),
        };
        if let Some(recording) = &self.recording {
            recording.request(&self.base_url, request, &reply, &violations);
        }
        let request = LoggedRequest {
            method: request.method.clone(),
            path: request.path.clone(),
            query: request.query.clone(),
            headers: request.headers.clone(),
            body: request.body_for_log(),
            status: reply.status,
            violations,
        };
        self.log(state, request);
        (reply, delay)
    }

    /// Takes the lock over, so that nobody sees what a request did before the request itself.
    pub fn log(&self, mut state: MutexGuard<State>, request: LoggedRequest) {
        for reason in &request.violations {
            state.violations.push(Violation {
                method: request.method.clone(),
                path: request.path.clone(),
                status: request.status,
                reason: reason.clone(),
            });
        }
        state.requests.push(request.clone());
        let count = state.requests.len();
        drop(state);
        if let Some(observer) = &self.observer {
            observer(&request);
        }
        self.logged.send_replace(count);
    }

    fn route(
        &self,
        request: &Request,
        state: &mut State,
        delay: &mut Duration,
    ) -> Result<Reply, Rejection> {
        let mut scripted = |state: &mut State| {
            let scripted = state.scripts.take(&request.path);
            *delay = scripted.delay;
            scripted.reply
        };
        if let Some(name) = request.path.strip_prefix("/images/") {
            let image = images::png(name)
                .ok_or_else(|| Rejection::violation(404, format!("no image \"{name}\"")))?;
            return Ok(scripted(state).unwrap_or_else(|| Reply::png(image)));
        }
        if let Some(token) = request.path.strip_prefix(PUSH_PATH) {
            return match scripted(state) {
                Some(reply) => Ok(reply),
                None => self.receive_push(token, request, state),
            };
        }
        let endpoint = Endpoint::find(&request.method, &request.path)?;
        let body = request.check(&endpoint, &self.credentials, state)?;
        match scripted(state) {
            Some(reply) => Ok(reply),
            None => apply(endpoint, body, request, state),
        }
    }

    fn receive_push(
        &self,
        token: &str,
        request: &Request,
        state: &mut State,
    ) -> Result<Reply, Rejection> {
        if request.method != "POST" {
            return Err(Rejection::violation(405, "push endpoints take POST"));
        }
        let vapid_key = request
            .header("authorization")
            .map(|value| verify_vapid(value, &self.base_url, time::now().timestamp()))
            .transpose()
            .map_err(|reason| Rejection::violation(401, reason))?;
        let push = Push {
            token,
            ttl: request.header("ttl"),
            encoding: request.header("content-encoding"),
            vapid_key,
            body: &request.raw_body,
        };
        state.autopush.deliver(push, &self.base_url)
    }
}

fn apply(
    endpoint: Endpoint,
    body: Value,
    request: &Request,
    state: &mut State,
) -> Result<Reply, Rejection> {
    let ok = || Reply::json(200, &json!({ "ok": true }));
    Ok(match endpoint {
        Endpoint::CreateChannel => {
            let id = state.create_channel(body["channel"].clone())?;
            Reply::json(201, &json!({ "ok": true, "channel_id": id }))
        }
        Endpoint::UpdateChannel(id) => {
            state.update_channel(id, body["channel"].clone())?;
            Reply::json(200, &json!({ "ok": true, "channel_id": id }))
        }
        Endpoint::ChangeChannel(id) => {
            state.change_channel(id, decode::<Batch>(body)?)?;
            ok()
        }
        Endpoint::ChannelSubscriptions(id) => {
            let lists = &state.channel_mut(id)?.subscription_lists;
            Reply::json(200, &json!({ "ok": true, "list_ids": lists }))
        }
        Endpoint::FormatSms => Reply::json(200, &format_sms(&body)),
        Endpoint::RegisterRestricted(kind) => {
            let id = state.register_restricted(kind, body);
            Reply::json(201, &json!({ "ok": true, "channel_id": id }))
        }
        Endpoint::IdentifyContact => {
            let channel_id = request.header("x-ua-channel-id").unwrap_or_default();
            let action = decode::<IdentifyAction>(body["action"].clone())?;
            if let Some(id) = body["action"]["contact_id"].as_str() {
                state.local_contact_ids.insert(id.into());
            }
            identify(channel_id, action, state)?
        }
        Endpoint::ChangeContact(id) => {
            state.change_contact(id, decode::<Batch>(body)?)?;
            ok()
        }
        Endpoint::ContactSubscriptions(id) => {
            let lists = contact_subscriptions(&state.contact_mut(id)?.subscription_lists);
            Reply::json(200, &json!({ "ok": true, "subscription_lists": lists }))
        }
        Endpoint::ContactChannels(id) => {
            let channels = state.contact_channels(id)?;
            Reply::json(200, &json!({ "ok": true, "channels": channels }))
        }
        Endpoint::DisassociateChannel(id) => {
            let member = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
            let gone = AssociatedChannel {
                channel_id: member("channel_id"),
                device_type: member("channel_type"),
            };
            state.disassociate(id, &gone)?;
            Reply::json(200, &json!({ "ok": true, "channel_id": gone.channel_id }))
        }
        Endpoint::ResendOptIn => {
            state.check_restricted(body["channel_id"].as_str().unwrap_or_default())?;
            ok()
        }
        Endpoint::AppRemoteData(_) => serve_document(&state.app_remote_data, request),
        Endpoint::ContactRemoteData(id) => serve_document(state.contact_remote_data(id), request),
        Endpoint::Analytics => {
            state.events.extend(items(body));
            ok()
        }
        Endpoint::WebEvents => {
            state.web_events.extend(items(body));
            ok()
        }
        Endpoint::MeteredUsage => {
            state.metered_usage.extend(items(body["usage"].clone()));
            ok()
        }
        Endpoint::DeferredFlag | Endpoint::DeferredAutomation => {
            let answer = state.deferred.get(&request.path).ok_or_else(|| {
                Rejection::violation(404, "no deferred response is set for this URL")
            })?;
            Reply::json(200, answer)
        }
        Endpoint::AudienceCheck => Reply::json(200, &state.audience_check),
    })
}

fn decode<T: DeserializeOwned>(body: Value) -> Result<T, Rejection> {
    serde_json::from_value(body).map_err(Rejection::undecodable)
}

fn items(array: Value) -> Vec<Value> {
    match array {
        Value::Array(items) => items,
        _ => Vec::new(),
    }
}

fn identify(
    channel_id: &str,
    action: IdentifyAction,
    state: &mut State,
) -> Result<Reply, Rejection> {
    let identity = state.identify(channel_id, action)?;
    let body = json!({
        "ok": true,
        "contact": {
            "contact_id": identity.contact_id,
            "is_anonymous": identity.is_anonymous,
            "channel_association_timestamp": time::utc_seconds(),
        },
        "token": identity.token,
        "token_expires_in": identity.token_ttl.as_millis() as u64,
    });
    Ok(Reply::json(200, &body))
}

/// The wire groups lists by scope, the reverse of how a contact stores them.
fn contact_subscriptions(
    lists: &BTreeMap<String, std::collections::BTreeSet<String>>,
) -> Vec<Value> {
    let mut by_scope = BTreeMap::<&str, Vec<&str>>::new();
    for (list, scopes) in lists {
        for scope in scopes {
            by_scope.entry(scope).or_default().push(list);
        }
    }
    by_scope
        .into_iter()
        .map(|(scope, list_ids)| json!({ "scope": scope, "list_ids": list_ids }))
        .collect()
}

fn serve_document(document: &Document, request: &Request) -> Reply {
    let known = request
        .header("if-modified-since")
        .and_then(time::parse_http_date);
    let reply = match known {
        Some(date) if !document.is_newer_than(date) => Reply::empty(304),
        _ => Reply::json(200, &document.body()),
    };
    reply.header("last-modified", document.last_modified())
}

/// Accepts anything with 7 to 15 digits, the range of international numbers.
fn format_sms(body: &Value) -> Value {
    let digits = |name: &str| -> String {
        let text = body[name].as_str().unwrap_or_default();
        text.chars().filter(char::is_ascii_digit).collect()
    };
    let msisdn = digits("prefix") + digits("msisdn").trim_start_matches('0');
    if (7..=15).contains(&msisdn.len()) {
        json!({ "ok": true, "valid": true, "msisdn": msisdn })
    } else {
        json!({ "ok": true, "valid": false })
    }
}
