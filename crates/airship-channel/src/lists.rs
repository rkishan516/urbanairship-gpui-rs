//! Subscription lists: what the server last said, with local edits applied on top.
//!
//! The server takes a while to reflect an edit, so delivered edits stay on top of fetched lists
//! for some time.

use std::collections::{BTreeMap, BTreeSet};

use airship_core::{ApiRequest, Feature, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    editors::Target,
    edits::{Scope, SubscriptionAction, SubscriptionMutation, is_recent},
    engine::Engine,
};

const CHANNEL_LISTS_PATH: &str = "/api/subscription_lists/channels";
const CONTACT_LISTS_PATH: &str = "/api/subscription_lists/contacts";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Membership {
    list_id: String,
    /// Absent for channels.
    scope: Option<Scope>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SubscriptionCache {
    pub channel: OwnerCache,
    pub contact: OwnerCache,
}

/// The lists of one channel or contact. Another owner starts it over.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct OwnerCache {
    owner: String,
    fetched: Option<Fetched>,
    delivered: Vec<Delivered>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Fetched {
    memberships: BTreeSet<Membership>,
    #[serde(default)]
    at_ms: i64,
    fresh_until_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Delivered {
    edit: SubscriptionMutation,
    at_ms: i64,
}

impl OwnerCache {
    fn belong_to(&mut self, owner: &str) {
        if self.owner != owner {
            *self = Self {
                owner: owner.to_owned(),
                ..Self::default()
            };
        }
    }

    pub fn delivered(&mut self, owner: &str, edits: &[SubscriptionMutation], now_ms: i64) {
        self.belong_to(owner);
        self.delivered
            .retain(|delivered| is_recent(delivered.at_ms, now_ms));
        self.delivered.extend(edits.iter().map(|edit| Delivered {
            edit: edit.clone(),
            at_ms: now_ms,
        }));
    }

    fn fetched(&self, owner: &str) -> Option<&Fetched> {
        self.fetched.as_ref().filter(|_| self.owner == owner)
    }

    fn is_fresh(&self, owner: &str, now_ms: i64) -> bool {
        self.fetched(owner)
            .is_some_and(|fetched| (fetched.at_ms..fetched.fresh_until_ms).contains(&now_ms))
    }

    fn store(&mut self, owner: &str, fetched: Fetched) {
        self.belong_to(owner);
        self.fetched = Some(fetched);
    }

    fn overlaid(
        &self,
        owner: &str,
        pending: &[SubscriptionMutation],
        now_ms: i64,
    ) -> BTreeSet<Membership> {
        let mut memberships = self
            .fetched(owner)
            .map(|fetched| fetched.memberships.clone())
            .unwrap_or_default();
        let delivered = self
            .delivered
            .iter()
            .filter(|delivered| self.owner == owner && is_recent(delivered.at_ms, now_ms))
            .map(|delivered| &delivered.edit);
        for edit in delivered.chain(pending) {
            let membership = Membership {
                list_id: edit.list_id.clone(),
                scope: edit.scope,
            };
            match edit.action {
                SubscriptionAction::Subscribe => memberships.insert(membership),
                SubscriptionAction::Unsubscribe => memberships.remove(&membership),
            };
        }
        memberships
    }
}

impl SubscriptionCache {
    fn of(&self, target: Target) -> &OwnerCache {
        match target {
            Target::Channel => &self.channel,
            Target::Contact => &self.contact,
        }
    }

    fn of_mut(&mut self, target: Target) -> &mut OwnerCache {
        match target {
            Target::Channel => &mut self.channel,
            Target::Contact => &mut self.contact,
        }
    }
}

impl Engine {
    pub(crate) async fn channel_lists(&self) -> Result<Vec<String>> {
        self.core.privacy.require(Feature::TagsAndAttributes)?;
        let id = loop {
            let id = self.state().channel.id.clone();
            match &id {
                Some(id) if !self.refresh_lists(Target::Channel, id.as_str()).await? => {}
                _ => break id,
            }
        };
        let state = self.state();
        let pending: Vec<_> = state
            .channel
            .edits
            .iter()
            .flat_map(|queued| queued.op.subscriptions.clone())
            .collect();
        let owner = id.as_ref().map_or("", |id| id.as_str());
        let memberships = state
            .subscriptions
            .channel
            .overlaid(owner, &pending, self.now_ms());
        Ok(memberships.into_iter().map(|m| m.list_id).collect())
    }

    pub(crate) async fn contact_lists(&self) -> Result<BTreeMap<String, BTreeSet<Scope>>> {
        self.core.privacy.require(Feature::Contacts)?;
        self.core.privacy.require(Feature::TagsAndAttributes)?;
        let contact = loop {
            let has_channel = self.state().channel.id.is_some();
            if !has_channel {
                break self.state().contact.latest_id().clone();
            }
            let id = self.contact_info().await?.contact_id;
            if self.refresh_lists(Target::Contact, id.as_str()).await? {
                break id;
            }
        };
        let state = self.state();
        let pending = state.contact.pending_edits(&contact).subscriptions;
        let memberships =
            state
                .subscriptions
                .contact
                .overlaid(contact.as_str(), &pending, self.now_ms());
        Ok(by_list(memberships))
    }

    /// Fetches the lists of `owner` unless the cached ones are fresh. Cached lists outlive a
    /// failed fetch.
    ///
    /// Returns false if another channel or contact took the place of `owner` meanwhile. The answer
    /// is ignored then.
    async fn refresh_lists(&self, target: Target, owner: &str) -> Result<bool> {
        let is_fresh = || {
            let now_ms = self.now_ms();
            let state = self.state();
            state.subscriptions.of(target).is_fresh(owner, now_ms)
        };
        if is_fresh() {
            return Ok(true);
        }
        let _single_flight = self.list_fetch.lock().await;
        if is_fresh() {
            return Ok(true);
        }

        let answer = self.fetch_lists(target, owner).await;
        let config = &self.core.config;
        let now_ms = self.now_ms();
        let mut state = self.state();
        self.core.privacy.require(Feature::TagsAndAttributes)?;
        let is_current = match target {
            Target::Channel => state
                .channel
                .id
                .as_ref()
                .is_some_and(|id| id.as_str() == owner),
            Target::Contact => state.contact.is_settled() && state.contact.id.as_str() == owner,
        };
        if !is_current {
            return Ok(false);
        }
        let stale = state.subscriptions.of(target).fetched(owner).cloned();
        let (memberships, ttl) = match (answer, stale) {
            (Ok(memberships), _) => (memberships, config.subscription_list_ttl),
            (Err(error), Some(stale)) => {
                tracing::debug!(%error, "serving cached subscription lists");
                (stale.memberships, config.subscription_list_stale_ttl)
            }
            (Err(error), None) => return Err(error),
        };
        let fetched = Fetched {
            memberships,
            at_ms: now_ms,
            fresh_until_ms: now_ms.saturating_add(ttl.as_millis() as i64),
        };
        state
            .subscriptions
            .settle(|lists| lists.of_mut(target).store(owner, fetched));
        Ok(true)
    }

    async fn fetch_lists(&self, target: Target, owner: &str) -> Result<BTreeSet<Membership>> {
        let path = match target {
            Target::Channel => CHANNEL_LISTS_PATH,
            Target::Contact => CONTACT_LISTS_PATH,
        };
        let request = ApiRequest::get(format!("{path}/{owner}"));
        Ok(match target {
            Target::Channel => {
                let lists: ChannelLists = self.core.api.send_json(request).await?;
                list_ids(&lists.list_ids, None).collect()
            }
            Target::Contact => {
                let lists: ContactLists = self.core.api.send_json(request).await?;
                lists.subscription_lists.iter().flat_map(scoped).collect()
            }
        })
    }
}

#[derive(Deserialize)]
struct ChannelLists {
    list_ids: Vec<Value>,
}

#[derive(Deserialize)]
struct ContactLists {
    subscription_lists: Vec<Value>,
}

/// Entries with an unknown scope or a wrong shape are skipped.
fn scoped(entry: &Value) -> Vec<Membership> {
    let scope = entry["scope"].as_str().and_then(|name| name.parse().ok());
    match (scope, entry["list_ids"].as_array()) {
        (Some(scope), Some(ids)) => list_ids(ids, Some(scope)).collect(),
        _ => Vec::new(),
    }
}

fn list_ids(ids: &[Value], scope: Option<Scope>) -> impl Iterator<Item = Membership> + '_ {
    ids.iter()
        .filter_map(Value::as_str)
        .map(move |id| Membership {
            list_id: id.to_owned(),
            scope,
        })
}

fn by_list(memberships: BTreeSet<Membership>) -> BTreeMap<String, BTreeSet<Scope>> {
    let mut lists: BTreeMap<String, BTreeSet<Scope>> = BTreeMap::new();
    for Membership { list_id, scope } in memberships {
        lists.entry(list_id).or_default().extend(scope);
    }
    lists
}
