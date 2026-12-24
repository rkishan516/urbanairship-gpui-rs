//! The endpoint table: which paths exist, how each is called and what its body must look like.

use crate::reply::Rejection;
use crate::schema::{Report, channel, contact, deferred, events, usage, web_events};
use crate::state::RestrictedKind;
use serde_json::Value;

type BodyCheck<'a> = Box<dyn Fn(&Value, &mut Report) + 'a>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Endpoint<'a> {
    CreateChannel,
    UpdateChannel(&'a str),
    ChangeChannel(&'a str),
    ChannelSubscriptions(&'a str),
    FormatSms,
    RegisterRestricted(RestrictedKind),
    IdentifyContact,
    ChangeContact(&'a str),
    ContactSubscriptions(&'a str),
    ContactChannels(&'a str),
    DisassociateChannel(&'a str),
    ResendOptIn,
    AppRemoteData(&'a str),
    ContactRemoteData(&'a str),
    Analytics,
    WebEvents,
    MeteredUsage,
    DeferredFlag,
    DeferredAutomation,
    AudienceCheck,
}

/// Which credentials an endpoint wants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Auth<'a> {
    App,
    Contact(&'a str),
}

impl<'a> Endpoint<'a> {
    pub fn find(method: &str, path: &'a str) -> Result<Self, Rejection> {
        let (expected, endpoint) = Self::at(path)?;
        if method != expected {
            let reason = format!("wrong method {method}, this endpoint takes {expected}");
            return Err(Rejection::violation(405, reason));
        }
        Ok(endpoint)
    }

    fn at(path: &'a str) -> Result<(&'static str, Self), Rejection> {
        let segments: Vec<&str> = path.split('/').skip(1).collect();
        Ok(match segments.as_slice() {
            ["api", "web-channels"] => ("POST", Self::CreateChannel),
            ["api", "web-channels", id] if !id.is_empty() => ("PUT", Self::UpdateChannel(id)),
            ["api", "channels", "sdk", "batch", id] => ("PUT", Self::ChangeChannel(id)),
            ["api", "channels", "sms", "format"] => ("POST", Self::FormatSms),
            ["api", "channels", "restricted", "email"] => {
                ("POST", Self::RegisterRestricted(RestrictedKind::Email))
            }
            ["api", "channels", "restricted", "sms"] => {
                ("POST", Self::RegisterRestricted(RestrictedKind::Sms))
            }
            ["api", "channels", "restricted", "open"] => {
                ("POST", Self::RegisterRestricted(RestrictedKind::Open))
            }
            ["api", "contacts", "identify", "v2_web"] => ("POST", Self::IdentifyContact),
            ["api", "channels", "resend"] => ("POST", Self::ResendOptIn),
            ["api", "contacts", "associated_types", id] => ("GET", Self::ContactChannels(id)),
            ["api", "contacts", "disassociate", id] => ("POST", Self::DisassociateChannel(id)),
            ["api", "contacts", id] if !id.is_empty() => ("POST", Self::ChangeContact(id)),
            ["api", "subscription_lists", "channels", id] => {
                ("GET", Self::ChannelSubscriptions(id))
            }
            ["api", "subscription_lists", "contacts", id] => {
                ("GET", Self::ContactSubscriptions(id))
            }
            ["api", "remote-data", "app", app_key, "web", ""] => {
                ("GET", Self::AppRemoteData(app_key))
            }
            ["api", "remote-data-contact", "web", id] => ("GET", Self::ContactRemoteData(id)),
            ["warp9", ""] => ("POST", Self::Analytics),
            ["api", "web-events"] => ("POST", Self::WebEvents),
            ["api", "metered-usage"] => ("POST", Self::MeteredUsage),
            ["deferred", "flags", _] => ("POST", Self::DeferredFlag),
            ["deferred", "automations", _] => ("POST", Self::DeferredAutomation),
            ["audience-check"] => ("POST", Self::AudienceCheck),
            _ => return Err(Rejection::violation(404, why_unknown(&segments))),
        })
    }

    pub fn auth(&self) -> Auth<'a> {
        match self {
            Self::ContactRemoteData(id)
            | Self::ContactChannels(id)
            | Self::DisassociateChannel(id) => Auth::Contact(id),
            _ => Auth::App,
        }
    }

    pub fn accept(&self) -> &'static str {
        match self {
            Self::Analytics => "application/json",
            _ => "application/vnd.urbanairship+json; version=3",
        }
    }

    pub fn required_headers(&self) -> &'static [&'static str] {
        match self {
            Self::IdentifyContact => &["x-ua-channel-id"],
            Self::Analytics => &["x-ua-channel-id", "x-ua-device-family", "x-ua-sent-at"],
            Self::MeteredUsage => &["x-ua-appkey", "x-ua-device-family"],
            Self::AudienceCheck => &["x-ua-contact-id", "x-ua-device-family"],
            _ => &[],
        }
    }

    pub fn is_remote_data(&self) -> bool {
        matches!(self, Self::AppRemoteData(_) | Self::ContactRemoteData(_))
    }

    /// The schema of the body, or `None` for a GET.
    pub fn check_body(&self) -> Option<BodyCheck<'a>> {
        Some(match self {
            Self::CreateChannel => Box::new(channel::create),
            Self::UpdateChannel(id) => Box::new(channel::update(id)),
            Self::ChangeChannel(_) => Box::new(channel::batch),
            Self::FormatSms => Box::new(channel::sms_format),
            Self::RegisterRestricted(RestrictedKind::Email) => Box::new(channel::restricted_email),
            Self::RegisterRestricted(RestrictedKind::Sms) => Box::new(channel::restricted_sms),
            Self::RegisterRestricted(RestrictedKind::Open) => Box::new(channel::restricted_open),
            Self::IdentifyContact => Box::new(contact::identify),
            Self::ChangeContact(_) => Box::new(contact::batch),
            Self::DisassociateChannel(_) => Box::new(contact::disassociation),
            Self::ResendOptIn => Box::new(channel::resend),
            Self::Analytics => Box::new(events::analytics),
            Self::WebEvents => Box::new(web_events::web_events),
            Self::MeteredUsage => Box::new(usage::metered_usage),
            Self::DeferredFlag => Box::new(deferred::flag),
            Self::DeferredAutomation => Box::new(deferred::automation),
            Self::AudienceCheck => Box::new(deferred::audience_check),
            Self::ChannelSubscriptions(_)
            | Self::ContactSubscriptions(_)
            | Self::ContactChannels(_)
            | Self::AppRemoteData(_)
            | Self::ContactRemoteData(_) => return None,
        })
    }
}

fn why_unknown(segments: &[&str]) -> &'static str {
    match segments {
        ["api", "web-events", "ff_interaction"] => {
            "Web SDK 2.25.2 never calls this, flag interactions are \
             feature_flag_interaction events on /warp9/"
        }
        ["api", "web-channels", "tags"]
        | ["api", "channels", "attributes" | "subscription_lists"]
        | ["api", "named_users", ..] => {
            "replaced by /api/channels/sdk/batch/{id} and /api/contacts/{id}"
        }
        ["warp9"] => "unknown endpoint, did you mean /warp9/",
        ["api", "remote-data", "app", _, "web"] => "unknown endpoint, the path ends in /web/",
        _ => "unknown endpoint",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_resolves_to_its_endpoint_or_to_a_reason() {
        assert_eq!(
            Endpoint::find("PUT", "/api/channels/sdk/batch/abc").unwrap(),
            Endpoint::ChangeChannel("abc")
        );
        let status = |method, path| Endpoint::find(method, path).unwrap_err().status;
        assert_eq!(status("POST", "/api/channels/sdk/batch/abc"), 405);
        assert_eq!(status("POST", "/warp9"), 404);
        assert_eq!(status("POST", "/api/web-events/ff_interaction"), 404);
        assert_eq!(status("PUT", "/api/web-channels/"), 404);
    }
}
