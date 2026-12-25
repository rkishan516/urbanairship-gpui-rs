//! Stands in for Airship: it answers from memory, fails on request, and can keep a call waiting.

use std::sync::{Arc, Mutex, MutexGuard};

use airship_core::{Error, Result};
use airship_preference_view::{
    AddedChannel, ContactChannel, ContactChannelKind, ContactChannelServices, ContactLists,
    NewContactChannel, PreferenceCenter, PreferenceCenterServices, SubscriptionEdit,
};
use async_trait::async_trait;
use futures::channel::oneshot;
use gpui::App;
use serde_json::{Map, Value};

#[derive(Default)]
pub struct Server {
    pub center: Option<PreferenceCenter>,
    pub channel_lists: Vec<String>,
    pub contact_lists: ContactLists,
    pub offline: bool,
    pub icons_offline: bool,
    pub addresses_offline: bool,
    /// How often a definition was asked for.
    pub loads: usize,
    /// How often an icon was asked for.
    pub icon_loads: usize,
    pub opened_links: Vec<String>,
    /// Every batch that arrived, in order, whether or not it succeeded.
    pub saves: Vec<Vec<SubscriptionEdit>>,
    pub saving_now: usize,
    pub actions: Vec<Map<String, Value>>,
    /// The contact's addresses. The host does not manage them while this is `None`.
    pub addresses: Option<Vec<ContactChannel>>,
    /// Every address that somebody tried to add.
    pub added: Vec<NewContactChannel>,
    pub takes_no_address: bool,
    pub resent: Vec<String>,
    hold: bool,
    waiting: Vec<oneshot::Sender<()>>,
}

#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<Server>>);

pub fn down() -> Error {
    Error::Network("offline".into())
}

impl Server {
    /// Keeps the calls that wait now waiting, and lets new ones through.
    pub fn release_later_calls(&mut self) {
        self.hold = false;
    }
}

impl Fake {
    pub fn new(center: Value) -> Self {
        let fake = Self::default();
        fake.define(center);
        fake
    }

    pub fn server(&self) -> MutexGuard<'_, Server> {
        self.0.lock().unwrap()
    }

    pub fn define(&self, center: Value) {
        self.server().center = Some(serde_json::from_value(center).unwrap());
    }

    /// Keeps every call from now on waiting until [`answer`](Self::answer).
    pub fn hold(&self) {
        self.server().hold = true;
    }

    /// Lets the calls that wait now go on. Later ones wait again.
    pub fn answer(&self) {
        for waiting in std::mem::take(&mut self.server().waiting) {
            let _ = waiting.send(());
        }
    }

    /// Lets the call that has waited longest go on, and no other.
    pub fn answer_first(&self) {
        let first = self.server().waiting.remove(0);
        let _ = first.send(());
    }

    /// Lets everything through from now on.
    pub fn flow(&self) {
        self.server().hold = false;
        self.answer();
    }

    async fn arrive(&self) -> Result<()> {
        let waiting = {
            let mut server = self.server();
            server.hold.then(|| {
                let (sender, receiver) = oneshot::channel();
                server.waiting.push(sender);
                receiver
            })
        };
        if let Some(waiting) = waiting {
            let _ = waiting.await;
        }
        match self.server().offline {
            true => Err(down()),
            false => Ok(()),
        }
    }
}

#[async_trait]
impl PreferenceCenterServices for Fake {
    async fn center(&self, id: &str) -> Result<Option<PreferenceCenter>> {
        let center = {
            let mut server = self.server();
            server.loads += 1;
            server.center.clone().filter(|center| center.id == id)
        };
        self.arrive().await?;
        Ok(center)
    }

    async fn channel_lists(&self) -> Result<Vec<String>> {
        let lists = self.server().channel_lists.clone();
        self.arrive().await?;
        Ok(lists)
    }

    async fn contact_lists(&self) -> Result<ContactLists> {
        let lists = self.server().contact_lists.clone();
        self.arrive().await?;
        Ok(lists)
    }

    async fn save(&self, edits: Vec<SubscriptionEdit>) -> Result<()> {
        {
            let mut server = self.server();
            assert_eq!(server.saving_now, 0, "two saves at the same time");
            server.saving_now += 1;
            server.saves.push(edits.clone());
        }
        let result = self.arrive().await;
        let mut server = self.server();
        server.saving_now -= 1;
        result?;
        for edit in edits {
            match edit {
                SubscriptionEdit::Channel { list_id, subscribe } => {
                    server.channel_lists.retain(|list| *list != list_id);
                    if subscribe {
                        server.channel_lists.push(list_id);
                    }
                }
                SubscriptionEdit::Contact {
                    list_id,
                    scopes,
                    subscribe,
                } => {
                    let subscribed = server.contact_lists.entry(list_id).or_default();
                    if subscribe {
                        subscribed.extend(scopes);
                    } else {
                        subscribed.retain(|scope| !scopes.contains(scope));
                    }
                }
            }
        }
        Ok(())
    }

    async fn run_actions(&self, actions: Map<String, Value>) -> Result<()> {
        self.server().actions.push(actions);
        self.arrive().await
    }

    fn open_url(&self, url: &str, _: &mut App) {
        self.server().opened_links.push(url.into());
    }

    fn contact_channels(&self) -> Option<&dyn ContactChannelServices> {
        self.server().addresses.is_some().then_some(self)
    }
}

#[async_trait]
impl ContactChannelServices for Fake {
    async fn list(&self) -> Result<Vec<ContactChannel>> {
        let addresses = self.server().addresses.clone();
        self.arrive().await?;
        if self.server().addresses_offline {
            return Err(down());
        }
        Ok(addresses.unwrap_or_default())
    }

    async fn add(&self, channel: NewContactChannel) -> Result<AddedChannel> {
        self.server().added.push(channel.clone());
        self.arrive().await?;
        let mut server = self.server();
        if server.takes_no_address {
            return Ok(AddedChannel::Invalid);
        }
        let (kind, address) = match channel {
            NewContactChannel::Email { address, .. } => (ContactChannelKind::Email, address),
            NewContactChannel::Sms { number, .. } => (ContactChannelKind::Sms, number),
        };
        server
            .addresses
            .get_or_insert_default()
            .push(ContactChannel {
                channel_id: format!("id of {address}"),
                kind,
                address,
                is_opted_in: false,
            });
        Ok(AddedChannel::Added)
    }

    async fn resend_opt_in(&self, channel: ContactChannel) -> Result<()> {
        self.server().resent.push(channel.channel_id);
        self.arrive().await
    }

    async fn remove(&self, channel: ContactChannel) -> Result<()> {
        self.arrive().await?;
        let mut server = self.server();
        let addresses = server.addresses.get_or_insert_default();
        addresses.retain(|it| it.channel_id != channel.channel_id);
        Ok(())
    }
}
