//! What the server knows about this channel, and when it has to be told again.

use std::{collections::BTreeSet, fmt, time::Duration};

use airship_core::{ApiRequest, ChannelId, CoreContext, Error, Feature, PARITY_VERSION, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    edits::{AudienceEdits, RecentEdits},
    engine::{Engine, Queued, State},
    lanes::{Lane, Step, gathering, is_refusal},
};

const CREATE_PATH: &str = "/api/web-channels";
const EDITS_PATH: &str = "/api/channels/sdk/batch";
/// The app version that means "not configured".
const DEFAULT_APP_VERSION: &str = "0.0.0";
/// The server answers this for a channel it no longer has.
const CONFLICT: u16 = 409;
/// A server that accepts a creation this often without creating a channel is left alone.
const MOST_UNCONFIRMED_CREATIONS: u32 = 3;

/// Where and how to reach this installation with Web Push.
///
/// Whoever knows these values can send messages here, so `Debug` leaves them out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushSubscription {
    pub endpoint: String,
    /// The client's public key, base64url without padding.
    pub p256dh: String,
    /// The shared authentication secret, base64url without padding.
    pub auth: String,
}

impl fmt::Debug for PushSubscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushSubscription").finish_non_exhaustive()
    }
}

/// A registration payload and when it was sent.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Report {
    pub payload: Map<String, Value>,
    pub at_ms: i64,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ChannelRecord {
    pub id: Option<ChannelId>,
    /// The app asked for a channel. Nothing is sent before that.
    pub wanted: bool,
    /// The server lost the last channel, and no other was created yet.
    pub lost: bool,
    pub installed_at_ms: i64,
    /// Present while the user is opted in to push.
    pub push: Option<PushSubscription>,
    /// The last registration the server accepted.
    pub reported: Option<Report>,
    pub device_tags: BTreeSet<String>,
    /// The device tags on the server are not the ones here, and no queued edit will fix that.
    pub replace_tags: bool,
    pub edits: Vec<Queued<AudienceEdits>>,
    pub recent: RecentEdits,
}

impl ChannelRecord {
    pub fn installed_at(now_ms: i64) -> Self {
        Self {
            installed_at_ms: now_ms,
            ..Self::default()
        }
    }

    /// Prepares for a new channel that takes over everything the app asked of this one.
    fn abandon_id(&mut self) {
        self.id = None;
        self.wanted = true;
        self.lost = true;
        self.reported = None;
        self.recent = RecentEdits::default();
        self.replace_tags = !self.device_tags.is_empty();
    }
}

struct Registration {
    channel_id: Option<ChannelId>,
    payload: Map<String, Value>,
    /// Replaces the device tags on the server.
    tags: Option<BTreeSet<String>>,
}

enum Plan {
    Send(Registration),
    UpToDate(Option<Duration>),
    /// Nothing may be sent while data collection is off.
    Blocked,
}

impl Registration {
    fn request(&self) -> Result<ApiRequest> {
        let mut channel = self.payload.clone();
        let request = match &self.channel_id {
            None => ApiRequest::post(CREATE_PATH),
            Some(id) => {
                channel.insert("channel_id".into(), json!(id));
                if let Some(tags) = &self.tags {
                    channel.insert("set_tags".into(), json!(true));
                    channel.insert("tags".into(), json!(tags));
                }
                ApiRequest::put(format!("{CREATE_PATH}/{id}"))
            }
        };
        request.json(&json!({ "channel": channel }))
    }
}

#[derive(Deserialize)]
struct Created {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    channel_id: Option<ChannelId>,
}

enum Registered {
    Updated,
    Created(ChannelId),
    /// The server accepted the request and yet did not create a channel.
    NotCreated,
}

impl Engine {
    /// Asks the channel lane to register and waits for its next attempt. Fails at once while the
    /// server asks to be left alone.
    pub async fn register(&self) -> Result<()> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        {
            let mut state = self.state();
            state.ensure_open()?;
            state.refused = None;
            state.unconfirmed_creations = 0;
            if let Some(error) = self.held(Lane::Channel) {
                drop(state);
                self.notify();
                return Err(error);
            }
            state.registration_waiters.push(reply);
        }
        self.notify_urgent();
        answer.await.unwrap_or(Err(Error::Shutdown))
    }

    /// `hurry` sends edits without waiting for others to join them.
    pub(crate) async fn channel_step(&self, hurry: bool) -> Step {
        let (plan, waiters) = {
            let mut state = self.state();
            let waiters = std::mem::take(&mut state.registration_waiters);
            (self.plan_registration(&state), waiters)
        };
        let answer = |outcome: Result<()>| {
            for waiter in waiters {
                let _ = waiter.send(outcome.clone());
            }
        };
        match plan {
            Plan::Send(registration) => {
                let outcome = self.send_registration(registration).await;
                self.notify();
                let step = match &outcome {
                    Err(error) if !is_refusal(error) => Step::Failed(error.clone()),
                    _ => Step::Worked,
                };
                answer(outcome);
                step
            }
            Plan::Blocked => {
                answer(Err(Error::DataCollectionDisabled));
                Step::Idle(None)
            }
            Plan::UpToDate(next) => {
                answer(Ok(()));
                self.send_channel_edits(next, hurry).await
            }
        }
    }

    fn plan_registration(&self, state: &State) -> Plan {
        let channel = &*state.channel;
        if channel.id.is_none() && !channel.wanted {
            return Plan::UpToDate(None);
        }
        let last = channel.reported.as_ref();
        let enabled = self.core.privacy.enabled();
        // Tags are only sent while their feature is in effect. Clearing them is always due.
        let replace_tags = channel.replace_tags
            && (channel.device_tags.is_empty() || enabled.contains(&Feature::TagsAndAttributes));
        if enabled.is_empty() {
            let told_opted_in = last.is_some_and(|r| r.payload.get("opt_in") == Some(&json!(true)));
            let owes_opt_out = channel.id.is_some() && (replace_tags || told_opted_in);
            if !owes_opt_out {
                return Plan::Blocked;
            }
        }

        let payload = payload(&self.core, channel.push.as_ref());
        let now_ms = self.now_ms();
        let interval_ms = self.core.config.channel_registration_interval.as_millis() as i64;
        // A report from the future was sent before the clock was set back.
        let remaining = |report: &Report| match report.at_ms <= now_ms {
            true => report.at_ms + interval_ms - now_ms,
            false => 0,
        };
        let current = [state.refused.as_ref(), last]
            .into_iter()
            .flatten()
            .find(|report| says_the_same(&report.payload, &payload) && remaining(report) > 0);
        let tags_due = replace_tags && state.refused.is_none();
        match current {
            Some(report) if channel.id.is_some() && !tags_due => {
                Plan::UpToDate(Some(Duration::from_millis(remaining(report) as u64)))
            }
            _ => Plan::Send(Registration {
                channel_id: channel.id.clone(),
                payload,
                // A creation does not carry tags. The update after it does.
                tags: (channel.id.is_some() && replace_tags).then(|| channel.device_tags.clone()),
            }),
        }
    }

    /// Registers, and creates another channel if the server gave up on the current one.
    async fn send_registration(&self, registration: Registration) -> Result<()> {
        let outcome = self.exchange(registration).await;
        if outcome.as_ref().err().and_then(Error::status) != Some(CONFLICT) {
            return outcome;
        }
        let plan = self.plan_registration(&self.state());
        match plan {
            Plan::Send(creation) => self.exchange(creation).await,
            Plan::UpToDate(_) => outcome,
            Plan::Blocked => Err(Error::DataCollectionDisabled),
        }
    }

    /// Sends one registration and records what came of it.
    async fn exchange(&self, registration: Registration) -> Result<()> {
        let at_ms = self.now_ms();
        let answer = self.ask_registration(&registration).await;
        let mut state = self.state();
        let created = match answer {
            Ok(Registered::Updated) => None,
            Ok(Registered::Created(id)) => Some(id),
            Ok(Registered::NotCreated) => {
                state.unconfirmed_creations += 1;
                if state.unconfirmed_creations >= MOST_UNCONFIRMED_CREATIONS {
                    tracing::warn!("the server does not create a channel, giving up");
                    state.channel.settle(|channel| channel.wanted = false);
                }
                return Err(Error::InvalidResponse("no channel was created".into()));
            }
            Err(error) => {
                if registration.channel_id.is_some() && error.status() == Some(CONFLICT) {
                    tracing::warn!("the channel is gone and will be replaced");
                    state.channel.settle(ChannelRecord::abandon_id);
                    // The contact has to be told about the new channel.
                    state.renew_contact_token();
                } else if is_refusal(&error) {
                    tracing::warn!(%error, "registration was refused");
                    state.refused = Some(Report {
                        payload: registration.payload,
                        at_ms,
                    });
                    if registration.channel_id.is_none() {
                        state.channel.settle(|channel| channel.wanted = false);
                    }
                }
                return Err(error);
            }
        };
        state.refused = None;
        state.unconfirmed_creations = 0;
        state.channel.settle(|channel| {
            channel.reported = Some(Report {
                payload: registration.payload,
                at_ms,
            });
            // Tags given up while the request was on its way still have to be cleared.
            channel.replace_tags &= registration.tags.as_ref() != Some(&channel.device_tags);
            if created.is_some() {
                channel.id = created.clone();
                channel.wanted = false;
                channel.lost = false;
            }
        });
        drop(state);
        if let Some(id) = created {
            self.created.emit(id);
        }
        Ok(())
    }

    async fn ask_registration(&self, registration: &Registration) -> Result<Registered> {
        let answer = self.send(Lane::Channel, registration.request()?).await?;
        if registration.channel_id.is_some() {
            return Ok(Registered::Updated);
        }
        let created: Created = answer.json()?;
        Ok(match created.channel_id {
            Some(id) if created.ok && !id.as_str().is_empty() => Registered::Created(id),
            _ => Registered::NotCreated,
        })
    }

    async fn send_channel_edits(&self, next_registration: Option<Duration>, hurry: bool) -> Step {
        let idle = Step::Idle(next_registration);
        let (id, Queued { seq, op: edits }) = {
            let mut state = self.state();
            if !self.core.privacy.is_enabled(Feature::TagsAndAttributes) {
                return idle;
            }
            let (Some(id), Some(head)) = (
                state.channel.id.clone(),
                state.channel.edits.first().cloned(),
            ) else {
                return idle;
            };
            let queued = state.channel.edits.len();
            if !hurry && let Some(rest) = gathering(queued, state.last_edit_ms, self.now_ms()) {
                return Step::Idle(Some(next_registration.map_or(rest, |next| next.min(rest))));
            }
            state.channel_edits_in_flight = Some(head.seq);
            (id, head)
        };
        let outcome = async {
            let request = ApiRequest::put(format!("{EDITS_PATH}/{id}")).json(&edits.to_json())?;
            self.send(Lane::Channel, request).await
        }
        .await;

        let now_ms = self.now_ms();
        let mut state = self.state();
        state.channel_edits_in_flight = None;
        match outcome {
            Err(error) if !is_refusal(&error) => {
                tracing::debug!(%error, "channel edits will be sent again");
                return Step::Failed(error);
            }
            Err(error) => tracing::warn!(%error, "channel edits were refused and dropped"),
            // Edits that are gone were forgotten with the tags feature, so they stay forgotten.
            Ok(_) if state.channel.edits.iter().any(|queued| queued.seq == seq) => {
                state.subscriptions.settle(|cache| {
                    cache
                        .channel
                        .delivered(id.as_str(), &edits.subscriptions, now_ms);
                });
                state
                    .channel
                    .settle(|channel| channel.recent.accept(edits, now_ms));
            }
            Ok(_) => {}
        }
        state
            .channel
            .settle(|channel| channel.edits.retain(|queued| queued.seq != seq));
        Step::Worked
    }
}

/// Whether two payloads differ in nothing but what only comes with analytics. As on the web, that
/// is no reason to register again. The next registration carries it.
fn says_the_same(one: &Map<String, Value>, other: &Map<String, Value>) -> bool {
    let without_analytics = |payload: &Map<String, Value>| {
        let mut payload = payload.clone();
        payload.retain(|key, _| key != "app_version");
        if let Some(Value::Object(web)) = payload.get_mut("web") {
            web.retain(|key, _| key != "user_agent_string" && !key.starts_with("browser_"));
        }
        payload
    };
    without_analytics(one) == without_analytics(other)
}

fn payload(core: &CoreContext, push: Option<&PushSubscription>) -> Map<String, Value> {
    let locale = core.locale.get();
    let push = push.filter(|_| core.privacy.is_enabled(Feature::Push));
    let analytics = core.privacy.is_enabled(Feature::Analytics);

    let mut web = Map::new();
    if analytics {
        web.insert("user_agent_string".into(), json!(user_agent()));
        web.insert("browser_name".into(), json!("unknown"));
        web.insert(
            "browser_version".into(),
            json!(concat!("unknown-", env!("CARGO_PKG_VERSION"))),
        );
        web.insert("browser_type".into(), json!("desktop"));
    }
    web.insert("web_sdk_version".into(), json!(PARITY_VERSION));

    let mut channel = Map::new();
    channel.insert("device_type".into(), json!("web"));
    channel.insert("timezone".into(), json!(timezone()));
    channel.insert(
        "locale_country".into(),
        json!(locale.country().unwrap_or_default()),
    );
    channel.insert("locale_language".into(), json!(locale.language()));
    channel.insert("opt_in".into(), json!(push.is_some()));
    if analytics && core.config.app_version != DEFAULT_APP_VERSION {
        channel.insert("app_version".into(), json!(core.config.app_version));
    }
    if let Some(push) = push {
        channel.insert("push_address".into(), json!(push.endpoint));
        web.insert(
            "subscription".into(),
            json!({ "p256dh": push.p256dh, "auth": push.auth }),
        );
    }
    channel.insert("web".into(), Value::Object(web));
    channel
}

fn user_agent() -> String {
    format!(
        "airship-gpui/{} ({}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// The IANA name of the system time zone.
pub(crate) fn timezone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned())
}
