//! The email addresses and phone numbers of the contact: listing, confirming and removing them.
//!
//! The server takes a while to reflect a change, so changes made here stay on top of fetched
//! lists for some time.
//!
//! The requests, their JSON and the masking follow the Airship Android SDK. See NOTICE.

use airship_core::{ApiRequest, Auth, ContactId, Error, Feature, HttpResponse, Result, clock};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    contact_channels::{ChannelPlatform, required},
    contact_lane::CONTACTS_PATH,
    contact_state::{ContactRecord, Fate},
    edits::is_recent,
    engine::Engine,
};

const RESEND_PATH: &str = "/api/channels/resend";

/// An email address or phone number of the contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactChannel {
    /// [`ChannelPlatform::Email`] or [`ChannelPlatform::Sms`].
    pub platform: ChannelPlatform,
    pub channel_id: String,
    /// The address as it may be shown, with most of it hidden behind asterisks.
    pub address: String,
    /// The number the app sends from. Absent for email.
    pub sender: Option<String>,
    /// Whether the person agreed to receive messages there, which means commercial ones for
    /// email.
    pub is_opted_in: bool,
}

#[derive(Debug)]
enum Change {
    Added(ContactChannel),
    Removed,
}

#[derive(Debug)]
struct RecentChange {
    at_ms: i64,
    contact: ContactId,
    channel_id: String,
    change: Change,
}

/// Changes the server may not list yet, oldest first. They end with the process.
#[derive(Debug, Default)]
pub(crate) struct RecentChannels(Vec<RecentChange>);

impl RecentChannels {
    fn push(&mut self, contact: &ContactId, channel_id: &str, change: Change, now_ms: i64) {
        self.0.retain(|recent| is_recent(recent.at_ms, now_ms));
        self.forget(contact, channel_id);
        self.0.push(RecentChange {
            at_ms: now_ms,
            contact: contact.clone(),
            channel_id: channel_id.to_owned(),
            change,
        });
    }

    /// The server's word counts for this channel again.
    pub fn forget(&mut self, contact: &ContactId, channel_id: &str) {
        self.0
            .retain(|recent| recent.contact != *contact || recent.channel_id != channel_id);
    }

    /// Applies the changes made to `contact`, which may have had another id at that time.
    fn overlay(
        &self,
        mut channels: Vec<ContactChannel>,
        contact: &ContactId,
        record: &ContactRecord,
        now_ms: i64,
    ) -> Vec<ContactChannel> {
        let was = |id: &ContactId| {
            id == contact || matches!(record.fate_of(id), Fate::Known(known) if known == *contact)
        };
        for recent in &self.0 {
            if !is_recent(recent.at_ms, now_ms) || !was(&recent.contact) {
                continue;
            }
            let is_same = |channel: &ContactChannel| channel.channel_id == recent.channel_id;
            match &recent.change {
                Change::Added(channel) if !channels.iter().any(is_same) => {
                    channels.push(channel.clone());
                }
                Change::Added(_) => {}
                Change::Removed => channels.retain(|channel| !is_same(channel)),
            }
        }
        channels
    }
}

#[derive(Deserialize)]
struct Listing {
    channels: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Listed {
    Email {
        channel_id: String,
        email_address: String,
        commercial_opted_in: Option<String>,
        commercial_opted_out: Option<String>,
    },
    Sms {
        channel_id: String,
        msisdn: String,
        opt_in: bool,
        sender: Option<String>,
    },
}

impl From<Listed> for ContactChannel {
    fn from(listed: Listed) -> Self {
        match listed {
            Listed::Email {
                channel_id,
                email_address,
                commercial_opted_in,
                commercial_opted_out,
            } => {
                let date = |date: Option<String>| clock::parse_iso8601(&date?);
                Self {
                    platform: ChannelPlatform::Email,
                    channel_id,
                    address: email_address,
                    sender: None,
                    // `None` is less than any date.
                    is_opted_in: date(commercial_opted_in) > date(commercial_opted_out),
                }
            }
            Listed::Sms {
                channel_id,
                msisdn,
                opt_in,
                sender,
            } => Self {
                platform: ChannelPlatform::Sms,
                channel_id,
                address: msisdn,
                sender,
                is_opted_in: opt_in,
            },
        }
    }
}

/// Channels of an unknown kind or with a wrong shape are skipped.
fn readable(channels: Vec<Value>) -> Vec<ContactChannel> {
    let read = |channel| match serde_json::from_value::<Listed>(channel) {
        Ok(listed) => Some(listed.into()),
        Err(error) => {
            tracing::debug!(%error, "skipped a channel of the contact");
            None
        }
    };
    channels.into_iter().filter_map(read).collect()
}

/// Hides an address the way the server does.
pub(crate) fn masked_email(address: &str) -> String {
    let (name, domain) = address.split_once('@').unwrap_or((address, ""));
    let mut letters = name.chars();
    let first = letters.next().map(String::from).unwrap_or_default();
    let hidden = "*".repeat(letters.count());
    match domain {
        "" => first + &hidden,
        domain => format!("{first}{hidden}@{domain}"),
    }
}

/// Leaves the last four digits.
pub(crate) fn masked_number(msisdn: &str) -> String {
    let hidden = msisdn.chars().count().saturating_sub(4);
    let shown = msisdn.chars().skip(hidden);
    "*".repeat(hidden).chars().chain(shown).collect()
}

impl Engine {
    /// Has `channel` listed although the server may not do so yet.
    pub(crate) fn note_added(&self, contact: &ContactId, channel: ContactChannel) {
        let id = channel.channel_id.clone();
        self.state()
            .recent_channels
            .push(contact, &id, Change::Added(channel), self.now_ms());
    }

    pub(crate) async fn contact_channels(&self) -> Result<Vec<ContactChannel>> {
        self.core.privacy.require(Feature::Contacts)?;
        loop {
            let has_channel = self.state().channel.id.is_some();
            if !has_channel {
                // The server lists channels only to those it gave a token, which needs a channel.
                let state = self.state();
                let contact = state.contact.latest_id();
                let recent = &state.recent_channels;
                return Ok(recent.overlay(Vec::new(), contact, &state.contact, self.now_ms()));
            }
            let contact = self.contact_info_now().await?.contact_id;
            let answer = self.fetch_contact_channels(&contact).await;
            let state = self.state();
            self.core.privacy.require(Feature::Contacts)?;
            // Otherwise another contact took its place meanwhile.
            if state.contact.is_settled() && state.contact.id == contact {
                let recent = &state.recent_channels;
                return Ok(recent.overlay(answer?, &contact, &state.contact, self.now_ms()));
            }
        }
    }

    async fn fetch_contact_channels(&self, contact: &ContactId) -> Result<Vec<ContactChannel>> {
        let request = ApiRequest::get(format!("{CONTACTS_PATH}/associated_types/{contact}"));
        let listing: Listing = self.send_as_contact(contact, request).await?.json()?;
        Ok(readable(listing.channels))
    }

    pub(crate) async fn resend_opt_in(
        &self,
        platform: ChannelPlatform,
        channel_id: &str,
    ) -> Result<()> {
        self.core.privacy.require(Feature::Contacts)?;
        required(channel_id, "channel id")?;
        if !matches!(platform, ChannelPlatform::Email | ChannelPlatform::Sms) {
            let reason = "only an email or SMS channel asks for confirmation";
            return Err(Error::Validation(reason.into()));
        }
        let request = ApiRequest::post(RESEND_PATH)
            .json(&json!({ "channel_id": channel_id, "channel_type": platform }))?;
        self.core.api.send_ok(request).await?;
        Ok(())
    }

    pub(crate) async fn disassociate(
        &self,
        platform: ChannelPlatform,
        channel_id: &str,
    ) -> Result<()> {
        self.core.privacy.require(Feature::Contacts)?;
        required(channel_id, "channel id")?;
        if self.state().channel.id.is_none() {
            return Err(Error::MissingChannel);
        }
        let contact = self.contact_info_now().await?.contact_id;
        let request = ApiRequest::post(format!("{CONTACTS_PATH}/disassociate/{contact}")).json(
            &json!({ "channel_id": channel_id, "channel_type": platform, "opt_out": true }),
        )?;
        self.send_as_contact(&contact, request).await?;

        let mut state = self.state();
        state
            .contact
            .settle(|record| record.forget_association(&contact, platform, channel_id));
        state
            .recent_channels
            .push(&contact, channel_id, Change::Removed, self.now_ms());
        Ok(())
    }

    /// Sends `request` with the token of `contact`, and once more with a new one if the server no
    /// longer takes the first.
    async fn send_as_contact(
        &self,
        contact: &ContactId,
        request: ApiRequest,
    ) -> Result<HttpResponse> {
        let token = self.token_of(contact).await?;
        let authorized = request.clone().auth(Auth::Bearer(token.clone()));
        match self.core.api.send_ok(authorized).await {
            Err(error) if error.status() == Some(401) => {
                self.expire_token(&token);
                let renewed = self.token_of(contact).await?;
                let authorized = request.auth(Auth::Bearer(renewed));
                self.core.api.send_ok(authorized).await
            }
            answer => answer,
        }
    }

    async fn token_of(&self, contact: &ContactId) -> Result<String> {
        let (owner, token) = self.contact_token().await?;
        if owner != *contact {
            return Err(Error::Validation("the contact changed meanwhile".into()));
        }
        Ok(token)
    }
}
