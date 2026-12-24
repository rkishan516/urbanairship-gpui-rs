use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{crypto::SubscriptionKeys, transport::PushSubscription};

/// Everything the transport must remember between runs.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct State {
    /// Ids from one push service mean nothing to another.
    pub(super) server: String,
    /// The id the server knows this installation by.
    pub(super) uaid: Option<String>,
    pub(super) registration: Option<Registration>,
    /// Channels the server has not been told to drop yet.
    #[serde(default)]
    pub(super) retired: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Registration {
    pub(super) channel_id: String,
    pub(super) vapid_public_key: String,
    #[serde(flatten)]
    pub(super) keys: SubscriptionKeys,
    endpoint: Option<Endpoint>,
}

/// An endpoint dies together with the uaid it was issued to.
#[derive(Clone, Serialize, Deserialize)]
struct Endpoint {
    url: String,
    uaid: String,
}

impl State {
    pub(super) fn new(server: String) -> Self {
        Self {
            server,
            uaid: None,
            registration: None,
            retired: Vec::new(),
        }
    }

    pub(super) fn has_work(&self) -> bool {
        self.registration.is_some() || !self.retired.is_empty()
    }

    pub(super) fn is_for(&self, vapid_public_key: &str) -> bool {
        self.registration
            .as_ref()
            .is_some_and(|current| current.vapid_public_key == vapid_public_key)
    }

    /// Replaces the registration with a new one that the server has yet to confirm.
    pub(super) fn register(&mut self, vapid_public_key: &str) {
        self.retire();
        self.registration = Some(Registration {
            channel_id: Uuid::new_v4().to_string(),
            vapid_public_key: vapid_public_key.to_owned(),
            keys: SubscriptionKeys::generate(),
            endpoint: None,
        });
    }

    /// Without a uaid the server cannot know the channel, so there is nothing to undo there.
    pub(super) fn retire(&mut self) {
        if let Some(old) = self.registration.take()
            && self.uaid.is_some()
        {
            self.retired.push(old.channel_id);
        }
    }

    /// Takes the id from the server's hello. A new one means the server has forgotten every
    /// channel.
    pub(super) fn adopt_uaid(&mut self, uaid: String) {
        if self.uaid.as_ref() != Some(&uaid) {
            self.uaid = Some(uaid);
            self.retired.clear();
        }
    }

    pub(super) fn set_endpoint(&mut self, url: String) {
        if let (Some(registration), Some(uaid)) = (&mut self.registration, &self.uaid) {
            registration.endpoint = Some(Endpoint {
                url,
                uaid: uaid.clone(),
            });
        }
    }

    /// The registration the server still has to confirm.
    pub(super) fn unconfirmed(&self) -> Option<&Registration> {
        self.registration
            .as_ref()
            .filter(|registration| match &registration.endpoint {
                Some(endpoint) => Some(&endpoint.uaid) != self.uaid.as_ref(),
                None => true,
            })
    }

    /// The last known subscription. Stays in place while a replacement is being registered.
    pub(super) fn subscription(&self) -> Option<PushSubscription> {
        let registration = self.registration.as_ref()?;
        Some(PushSubscription {
            endpoint: registration.endpoint.as_ref()?.url.clone(),
            p256dh: registration.keys.p256dh(),
            auth: registration.keys.auth(),
        })
    }
}
