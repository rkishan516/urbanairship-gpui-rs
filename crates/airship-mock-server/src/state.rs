//! Everything the server remembers, and how accepted requests change it.

use crate::audience::{
    AssociatedChannel, Attributes, Batch, DEVICE_GROUP, ListAction, ListChange, Tags,
};
use crate::autopush::Autopush;
use crate::fixtures;
use crate::log::{LoggedRequest, Violation};
use crate::remote_data::Document;
use crate::reply::Rejection;
use crate::script::Scripts;
use crate::time;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// A web channel as last registered, with every mutation applied.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Channel {
    pub id: String,
    /// The `channel` object of the latest create or update.
    pub registration: Value,
    pub contact_id: Option<String>,
    pub tags: Tags,
    pub attributes: Attributes,
    pub subscription_lists: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Contact {
    pub id: String,
    pub named_user_id: Option<String>,
    pub channels: Vec<AssociatedChannel>,
    pub tags: Tags,
    pub attributes: Attributes,
    /// List id to the scopes subscribed in it.
    pub subscription_lists: BTreeMap<String, BTreeSet<String>>,
}

impl Contact {
    pub fn is_anonymous(&self) -> bool {
        self.named_user_id.is_none()
    }

    fn change_list(&mut self, change: ListChange) {
        let scopes = self.subscription_lists.entry(change.list_id).or_default();
        match change.action {
            ListAction::Subscribe => scopes.insert(change.scope),
            ListAction::Unsubscribe => scopes.remove(&change.scope),
        };
        self.subscription_lists
            .retain(|_, scopes| !scopes.is_empty());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RestrictedKind {
    Email,
    Sms,
    Open,
}

/// An email, SMS or open channel registered on behalf of a contact.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RestrictedChannel {
    pub id: String,
    pub kind: RestrictedKind,
    /// The whole registration body.
    pub registration: Value,
}

impl RestrictedChannel {
    /// Addresses are masked. A phone number is never opted in, because nobody answers the
    /// message that asks for it.
    fn listed(&self) -> Option<Value> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        match self.kind {
            RestrictedKind::Email => {
                let channel = &self.registration["channel"];
                let address = text(&channel["address"]);
                let (name, domain) = address.split_once('@')?;
                let shown = name.chars().take(1).collect::<String>();
                let hidden = "*".repeat(name.chars().count() - shown.chars().count());
                let mut listed = json!({
                    "type": "email",
                    "channel_id": self.id,
                    "email_address": format!("{shown}{hidden}@{domain}"),
                });
                if let Some(at) = channel.get("commercial_opted_in") {
                    listed["commercial_opted_in"] = at.clone();
                }
                Some(listed)
            }
            RestrictedKind::Sms => {
                let digits = text(&self.registration["msisdn"]);
                let hidden = digits.chars().count().saturating_sub(4);
                let shown = digits.chars().skip(hidden).collect::<String>();
                Some(json!({
                    "type": "sms",
                    "channel_id": self.id,
                    "msisdn": "*".repeat(hidden) + &shown,
                    "opt_in": false,
                    "sender": self.registration["sender"],
                }))
            }
            RestrictedKind::Open => None,
        }
    }
}

struct ContactToken {
    contact_id: String,
    expires: Instant,
}

/// What a client learns when it identifies.
pub struct Identity {
    pub contact_id: String,
    pub is_anonymous: bool,
    pub token: String,
    pub token_ttl: Duration,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum IdentifyAction {
    Resolve,
    Identify { named_user_id: String },
    Reset,
}

pub struct State {
    /// Create channels and contacts on first mention, for clients that outlive the server.
    pub adopt_unknown_ids: bool,
    pub contact_token_ttl: Duration,
    pub channels: BTreeMap<String, Channel>,
    pub contacts: BTreeMap<String, Contact>,
    /// Ids clients made up before their first answer. Their early events carry them.
    pub local_contact_ids: BTreeSet<String>,
    pub restricted: BTreeMap<String, RestrictedChannel>,
    pub events: Vec<Value>,
    pub web_events: Vec<Value>,
    pub metered_usage: Vec<Value>,
    pub requests: Vec<LoggedRequest>,
    pub violations: Vec<Violation>,
    contact_tokens: HashMap<String, ContactToken>,
    pub scripts: Scripts,
    pub app_remote_data: Document,
    contact_remote_data: HashMap<String, Document>,
    /// Served to contacts without a document of their own.
    default_contact_remote_data: Document,
    /// Answers of the deferred endpoints, by path.
    pub deferred: HashMap<String, Value>,
    pub audience_check: Value,
    pub autopush: Autopush,
}

impl State {
    pub fn new(base_url: &str, adopt_unknown_ids: bool) -> Self {
        Self {
            adopt_unknown_ids,
            contact_token_ttl: Duration::from_secs(60 * 60),
            channels: BTreeMap::new(),
            contacts: BTreeMap::new(),
            local_contact_ids: BTreeSet::new(),
            restricted: BTreeMap::new(),
            events: Vec::new(),
            web_events: Vec::new(),
            metered_usage: Vec::new(),
            requests: Vec::new(),
            violations: Vec::new(),
            contact_tokens: HashMap::new(),
            scripts: Scripts::default(),
            app_remote_data: Document::new(fixtures::remote_data(base_url)),
            contact_remote_data: HashMap::new(),
            default_contact_remote_data: Document::new(Vec::new()),
            deferred: fixtures::deferred_responses(base_url),
            audience_check: json!({ "allowed": true, "cache_seconds": 600 }),
            autopush: Autopush::default(),
        }
    }

    pub fn contact_remote_data(&self, contact_id: &str) -> &Document {
        self.contact_remote_data
            .get(contact_id)
            .unwrap_or(&self.default_contact_remote_data)
    }

    pub fn contact_remote_data_mut(&mut self, contact_id: &str) -> &mut Document {
        self.contact_remote_data
            .entry(contact_id.into())
            .or_insert_with(|| self.default_contact_remote_data.clone())
    }

    pub fn channel_mut(&mut self, id: &str) -> Result<&mut Channel, Rejection> {
        if !self.channels.contains_key(id) {
            if !self.adopt_unknown_ids {
                return Err(Rejection::violation(
                    404,
                    format!("unknown channel \"{id}\""),
                ));
            }
            self.add_channel(id);
        }
        Ok(self.channels.entry(id.into()).or_default())
    }

    pub fn contact_mut(&mut self, id: &str) -> Result<&mut Contact, Rejection> {
        if !self.contacts.contains_key(id) {
            if !self.adopt_unknown_ids {
                return Err(Rejection::violation(
                    404,
                    format!("unknown contact \"{id}\""),
                ));
            }
            self.add_contact(id, None);
        }
        Ok(self.contacts.entry(id.into()).or_default())
    }

    pub fn add_channel(&mut self, id: &str) {
        let channel = Channel {
            id: id.into(),
            ..Channel::default()
        };
        self.channels.insert(id.into(), channel);
    }

    pub fn add_contact(&mut self, id: &str, named_user_id: Option<String>) {
        let contact = Contact {
            id: id.into(),
            named_user_id,
            ..Contact::default()
        };
        self.contacts.insert(id.into(), contact);
    }

    pub fn create_channel(&mut self, registration: Value) -> Result<String, Rejection> {
        let id = Uuid::new_v4().to_string();
        self.add_channel(&id);
        self.update_channel(&id, registration)?;
        Ok(id)
    }

    pub fn update_channel(&mut self, id: &str, registration: Value) -> Result<(), Rejection> {
        let channel = self.channel_mut(id)?;
        if registration["set_tags"] == Value::Bool(true) {
            let tags = serde_json::from_value(registration["tags"].clone())
                .map_err(Rejection::undecodable)?;
            channel.tags.insert(DEVICE_GROUP.into(), tags);
            channel.tags.retain(|_, group| !group.is_empty());
        }
        channel.registration = registration;
        Ok(())
    }

    pub fn change_channel(&mut self, id: &str, batch: Batch) -> Result<(), Rejection> {
        let channel = self.channel_mut(id)?;
        batch.tags.apply(&mut channel.tags);
        for change in batch.attributes {
            change.apply(&mut channel.attributes);
        }
        for change in batch.subscription_lists {
            match change.action {
                ListAction::Subscribe => channel.subscription_lists.insert(change.list_id),
                ListAction::Unsubscribe => channel.subscription_lists.remove(&change.list_id),
            };
        }
        Ok(())
    }

    pub fn change_contact(&mut self, id: &str, batch: Batch) -> Result<(), Rejection> {
        for associated in &batch.associate {
            let id = &associated.channel_id;
            let known = self.channels.contains_key(id) || self.restricted.contains_key(id);
            if !known && !self.adopt_unknown_ids {
                let reason = format!("associates channel \"{id}\", which was never registered");
                return Err(Rejection::violation(400, reason));
            }
        }
        let contact = self.contact_mut(id)?;
        batch.tags.apply(&mut contact.tags);
        for change in batch.attributes {
            change.apply(&mut contact.attributes);
        }
        for change in batch.subscription_lists {
            contact.change_list(change);
        }
        for associated in batch.associate {
            if !contact.channels.contains(&associated) {
                contact.channels.push(associated);
            }
        }
        Ok(())
    }

    pub fn register_restricted(&mut self, kind: RestrictedKind, registration: Value) -> String {
        let address = |body: &Value| match kind {
            RestrictedKind::Sms => (body["msisdn"].clone(), body["sender"].clone()),
            RestrictedKind::Email => (body["channel"]["address"].clone(), Value::Null),
            RestrictedKind::Open => (
                body["channel"]["address"].clone(),
                body["channel"]["open"]["open_platform_name"].clone(),
            ),
        };
        let existing = self.restricted.values().find(|channel| {
            channel.kind == kind && address(&channel.registration) == address(&registration)
        });
        let id = existing.map_or_else(|| Uuid::new_v4().to_string(), |channel| channel.id.clone());
        let channel = RestrictedChannel {
            id: id.clone(),
            kind,
            registration,
        };
        self.restricted.insert(id.clone(), channel);
        id
    }

    /// The email addresses and phone numbers of a contact as the wire lists them.
    pub fn contact_channels(&mut self, contact_id: &str) -> Result<Vec<Value>, Rejection> {
        let associated = self.contact_mut(contact_id)?.channels.clone();
        let restricted = associated
            .iter()
            .filter_map(|channel| self.restricted.get(&channel.channel_id));
        Ok(restricted.filter_map(RestrictedChannel::listed).collect())
    }

    pub fn disassociate(
        &mut self,
        contact_id: &str,
        gone: &AssociatedChannel,
    ) -> Result<(), Rejection> {
        let channels = &mut self.contact_mut(contact_id)?.channels;
        let before = channels.len();
        channels.retain(|channel| channel != gone);
        if channels.len() == before {
            let reason = format!("the contact has no channel \"{}\"", gone.channel_id);
            return Err(Rejection::expected(404, reason));
        }
        Ok(())
    }

    pub fn check_restricted(&self, channel_id: &str) -> Result<(), Rejection> {
        if self.restricted.contains_key(channel_id) || self.adopt_unknown_ids {
            return Ok(());
        }
        let reason = format!("unknown channel \"{channel_id}\"");
        Err(Rejection::violation(404, reason))
    }

    pub fn identify(
        &mut self,
        channel_id: &str,
        action: IdentifyAction,
    ) -> Result<Identity, Rejection> {
        let current = self.channel_mut(channel_id)?.contact_id.clone();
        let contact_id = match (action, current) {
            (IdentifyAction::Resolve, Some(current)) => current,
            (IdentifyAction::Resolve | IdentifyAction::Reset, _) => self.new_contact(None),
            (IdentifyAction::Identify { named_user_id }, current) => {
                self.contact_for_named_user(named_user_id, current)
            }
        };
        self.move_channel(channel_id, &contact_id)?;

        let token = format!("contact-token-{}", Uuid::new_v4().simple());
        let grant = ContactToken {
            contact_id: contact_id.clone(),
            expires: Instant::now() + self.contact_token_ttl,
        };
        self.contact_tokens.insert(token.clone(), grant);
        Ok(Identity {
            is_anonymous: self.contact_mut(&contact_id)?.is_anonymous(),
            contact_id,
            token,
            token_ttl: self.contact_token_ttl,
        })
    }

    fn new_contact(&mut self, named_user_id: Option<String>) -> String {
        let id = Uuid::new_v4().to_string();
        self.add_contact(&id, named_user_id);
        id
    }

    /// An existing named user wins. Otherwise an anonymous contact is promoted and keeps its id,
    /// so nothing recorded before sign-in is lost.
    fn contact_for_named_user(&mut self, name: String, current: Option<String>) -> String {
        if let Some(id) = self.named_users().get(&name) {
            return id.clone();
        }
        let current = current.and_then(|id| self.contacts.get_mut(&id));
        match current.filter(|contact| contact.is_anonymous()) {
            Some(contact) => {
                contact.named_user_id = Some(name);
                contact.id.clone()
            }
            None => self.new_contact(Some(name)),
        }
    }

    fn move_channel(&mut self, channel_id: &str, contact_id: &str) -> Result<(), Rejection> {
        for contact in self.contacts.values_mut() {
            contact
                .channels
                .retain(|channel| channel.channel_id != channel_id);
        }
        self.contact_mut(contact_id)?
            .channels
            .push(AssociatedChannel {
                channel_id: channel_id.into(),
                device_type: "web".into(),
            });
        self.channel_mut(channel_id)?.contact_id = Some(contact_id.into());
        Ok(())
    }

    /// Named user id to contact id.
    pub fn named_users(&self) -> BTreeMap<String, String> {
        self.contacts
            .values()
            .filter_map(|contact| Some((contact.named_user_id.clone()?, contact.id.clone())))
            .collect()
    }

    /// Expiry is ordinary life for a client. A token that was never valid here is a mistake.
    pub fn check_contact_token(&self, token: &str, contact_id: &str) -> Result<(), Rejection> {
        match self.contact_tokens.get(token) {
            // Probably issued before this server restarted.
            None if self.adopt_unknown_ids => {
                Err(Rejection::expected(401, "unknown contact token"))
            }
            None => Err(Rejection::violation(
                401,
                "the bearer token is not a contact token",
            )),
            Some(grant) if grant.contact_id != contact_id => Err(Rejection::violation(
                401,
                format!(
                    "the contact token was issued to contact \"{}\"",
                    grant.contact_id
                ),
            )),
            Some(grant) if grant.expires <= Instant::now() => {
                Err(Rejection::expected(401, "the contact token has expired"))
            }
            Some(_) => Ok(()),
        }
    }

    pub fn expire_contact_tokens(&mut self) {
        for grant in self.contact_tokens.values_mut() {
            grant.expires = Instant::now();
        }
    }

    pub fn snapshot(&self) -> Value {
        json!({
            "time": time::utc_seconds(),
            "channels": self.channels,
            "contacts": self.contacts,
            "named_users": self.named_users(),
            "restricted_channels": self.restricted,
            "events": self.events,
            "web_events": self.web_events,
            "metered_usage": self.metered_usage,
            "violations": self.violations,
        })
    }
}
