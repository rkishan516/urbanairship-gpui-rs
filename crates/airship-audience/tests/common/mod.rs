use std::{collections::BTreeSet, sync::Arc};

use airship_core::{
    ChannelId, ContactId, Error, HttpResponse, Result,
    seams::{AudienceOverrides, ContactInfo, Identity},
    testing::json_response,
};
use async_trait::async_trait;
use serde_json::Value;

/// `None` for the channel is a registration that failed.
#[derive(Clone)]
pub struct FakeIdentity {
    pub channel_id: Option<&'static str>,
    pub contact_id: &'static str,
    pub tags: &'static [&'static str],
    pub push_opted_in: bool,
    pub installed_at_ms: i64,
    pub overrides: AudienceOverrides,
}

impl Default for FakeIdentity {
    fn default() -> Self {
        Self {
            channel_id: Some("some channel"),
            contact_id: "contactId",
            tags: &[],
            push_opted_in: false,
            installed_at_ms: 0,
            overrides: AudienceOverrides::default(),
        }
    }
}

impl FakeIdentity {
    pub fn shared(self) -> Arc<dyn Identity> {
        Arc::new(self)
    }
}

#[async_trait]
impl Identity for FakeIdentity {
    fn current_channel_id(&self) -> Option<ChannelId> {
        self.channel_id.map(ChannelId::from)
    }

    async fn channel_id(&self) -> Result<ChannelId> {
        self.current_channel_id().ok_or(Error::MissingChannel)
    }

    async fn contact(&self) -> Result<ContactInfo> {
        Ok(contact(self.contact_id))
    }

    async fn contact_token(&self) -> Result<(ContactId, String)> {
        Ok((self.contact_id.into(), "contact-token".into()))
    }

    async fn expire_contact_token(&self, _: &str) {}

    fn device_tags(&self) -> BTreeSet<String> {
        self.tags.iter().map(|tag| (*tag).to_owned()).collect()
    }

    fn is_push_opted_in(&self) -> bool {
        self.push_opted_in
    }

    fn audience_overrides(&self) -> AudienceOverrides {
        self.overrides.clone()
    }

    fn installed_at_ms(&self) -> i64 {
        self.installed_at_ms
    }
}

pub fn contact(id: &str) -> ContactInfo {
    ContactInfo {
        contact_id: ContactId::from(id),
        named_user_id: None,
        is_anonymous: true,
    }
}

#[allow(dead_code, reason = "only the request tests use it")]
pub fn response(status: u16, headers: &[(&str, &str)], body: Value) -> Result<HttpResponse> {
    let mut response = json_response(status, body)?;
    let headers = headers.iter().map(|(k, v)| ((*k).into(), (*v).into()));
    response.headers.extend(headers);
    Ok(response)
}
