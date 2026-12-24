//! Email, SMS and open channels that belong to the contact.
//!
//! These calls go out at once and report failures to the caller. They work before this
//! installation has a channel of its own.

use std::collections::BTreeMap;

use airship_core::{ApiRequest, ContactId, Error, Feature, Result, clock::iso8601};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    contact_channel_list::{ContactChannel, masked_email, masked_number},
    contact_lane::CONTACTS_PATH,
    contact_state::AssociatedChannel,
    engine::Engine,
    registration::timezone,
};

const REGISTER_PATH: &str = "/api/channels/restricted";
const SMS_FORMAT_PATH: &str = "/api/channels/sms/format";

/// The kinds of channel that can belong to a contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelPlatform {
    Web,
    Email,
    Sms,
    Open,
    Ios,
    Android,
    Amazon,
}

/// Whether the person agreed to commercial email.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CommercialConsent {
    #[default]
    Unknown,
    /// Agreed at this time, in milliseconds since the Unix epoch.
    OptedIn(i64),
    /// Airship asks for confirmation by email first.
    DoubleOptIn,
}

/// When the person allowed or refused tracking, in milliseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackingConsent {
    OptedIn(i64),
    OptedOut(i64),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EmailOptions {
    pub commercial: CommercialConsent,
    /// When the person agreed to transactional email, in milliseconds since the Unix epoch.
    pub transactional_opted_in_ms: Option<i64>,
    pub open_tracking: Option<TrackingConsent>,
    pub click_tracking: Option<TrackingConsent>,
    pub properties: Map<String, Value>,
}

/// How Airship picks the country a phone number belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmsSender {
    /// The number the app sends from.
    Sender(String),
    /// A country calling code.
    Prefix(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmsValidation {
    /// Holds the number in the form Airship expects.
    Valid {
        msisdn: String,
    },
    Invalid,
}

#[derive(Deserialize)]
struct Registered {
    channel_id: String,
}

#[derive(Deserialize)]
struct FormatAnswer {
    valid: bool,
    msisdn: Option<String>,
}

pub(crate) fn required(value: &str, what: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::Validation(format!("{what} must not be blank")));
    }
    Ok(())
}

impl Engine {
    /// The contact that a channel registered now belongs to.
    pub(crate) async fn contact_for_association(&self) -> Result<ContactId> {
        self.core.privacy.require(Feature::Contacts)?;
        {
            let state = self.state();
            state.ensure_open()?;
            if state.channel.id.is_none() {
                // An identify or reset can only be settled with a channel.
                return match state.contact.pending_identity() {
                    Some(_) => Err(Error::MissingChannel),
                    None => Ok(state.contact.id.clone()),
                };
            }
        }
        Ok(self.contact_info_now().await?.contact_id)
    }

    pub(crate) async fn associate(
        &self,
        contact: &ContactId,
        platform: ChannelPlatform,
        channel_id: &str,
    ) -> Result<()> {
        required(channel_id, "channel id")?;
        // Consent may have gone since the contact was chosen or the channel was registered.
        self.core.privacy.require(Feature::Contacts)?;
        let request = ApiRequest::post(format!("{CONTACTS_PATH}/{contact}")).json(&json!({
            "associate": [{ "channel_id": channel_id, "device_type": platform }],
        }))?;
        self.core.api.send_ok(request).await?;
        let mut state = self.state();
        state.recent_channels.forget(contact, channel_id);
        state.contact.settle(|record| {
            let channel = AssociatedChannel {
                platform,
                channel_id: channel_id.to_owned(),
            };
            record.record_association(contact, channel);
        });
        Ok(())
    }

    pub(crate) async fn register_email(
        &self,
        address: &str,
        options: EmailOptions,
    ) -> Result<String> {
        required(address, "email address")?;
        let is_opted_in = matches!(options.commercial, CommercialConsent::OptedIn(_));
        let body = email_body(address, options, self.whereabouts());
        let (contact, channel_id) = self
            .register_channel(ChannelPlatform::Email, "email", &body)
            .await?;
        let channel = ContactChannel {
            platform: ChannelPlatform::Email,
            channel_id: channel_id.clone(),
            address: masked_email(address),
            sender: None,
            is_opted_in,
        };
        self.note_added(&contact, channel);
        Ok(channel_id)
    }

    pub(crate) async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String> {
        required(msisdn, "phone number")?;
        required(sender, "sender")?;
        let mut body = Map::new();
        body.insert("msisdn".into(), json!(msisdn));
        body.insert("sender".into(), json!(sender));
        body.extend(self.whereabouts());
        let (contact, channel_id) = self
            .register_channel(ChannelPlatform::Sms, "sms", &Value::Object(body))
            .await?;
        let channel = ContactChannel {
            platform: ChannelPlatform::Sms,
            channel_id: channel_id.clone(),
            address: masked_number(msisdn),
            sender: Some(sender.to_owned()),
            is_opted_in: false,
        };
        self.note_added(&contact, channel);
        Ok(channel_id)
    }

    pub(crate) async fn register_open(
        &self,
        address: &str,
        platform_name: &str,
        identifiers: BTreeMap<String, String>,
    ) -> Result<String> {
        required(address, "address")?;
        required(platform_name, "open platform name")?;
        let mut open = Map::new();
        open.insert("open_platform_name".into(), json!(platform_name));
        if !identifiers.is_empty() {
            open.insert("identifiers".into(), json!(identifiers));
        }
        let mut channel = Map::new();
        channel.insert("type".into(), json!("open"));
        channel.insert("address".into(), json!(address));
        channel.insert("opt_in".into(), json!(true));
        channel.insert("open".into(), Value::Object(open));
        channel.extend(self.whereabouts());
        let body = json!({ "channel": channel });
        let (_, channel_id) = self
            .register_channel(ChannelPlatform::Open, "open", &body)
            .await?;
        Ok(channel_id)
    }

    pub(crate) async fn validate_sms(
        &self,
        msisdn: &str,
        sender: SmsSender,
    ) -> Result<SmsValidation> {
        self.core.privacy.require(Feature::Contacts)?;
        required(msisdn, "phone number")?;
        let body = match sender {
            SmsSender::Sender(sender) => json!({ "msisdn": msisdn, "sender": sender }),
            SmsSender::Prefix(prefix) => json!({ "msisdn": msisdn, "prefix": prefix }),
        };
        let request = ApiRequest::post(SMS_FORMAT_PATH).json(&body)?;
        let answer: FormatAnswer = self.core.api.send_json(request).await?;
        Ok(match answer {
            FormatAnswer {
                valid: true,
                msisdn: formatted,
            } => SmsValidation::Valid {
                msisdn: formatted.unwrap_or_else(|| msisdn.to_owned()),
            },
            FormatAnswer { valid: false, .. } => SmsValidation::Invalid,
        })
    }

    async fn register_channel(
        &self,
        platform: ChannelPlatform,
        path: &str,
        body: &Value,
    ) -> Result<(ContactId, String)> {
        // Chosen first, so a contact change meanwhile cannot redirect the new channel.
        let contact = self.contact_for_association().await?;
        let request = ApiRequest::post(format!("{REGISTER_PATH}/{path}")).json(body)?;
        let registered: Registered = self.core.api.send_json(request).await?;
        self.associate(&contact, platform, &registered.channel_id)
            .await?;
        Ok((contact, registered.channel_id))
    }

    fn whereabouts(&self) -> Map<String, Value> {
        let locale = self.core.locale.get();
        let mut fields = Map::new();
        fields.insert("timezone".into(), json!(timezone()));
        fields.insert(
            "locale_country".into(),
            json!(locale.country().unwrap_or_default()),
        );
        fields.insert("locale_language".into(), json!(locale.language()));
        fields
    }
}

fn email_body(address: &str, options: EmailOptions, whereabouts: Map<String, Value>) -> Value {
    let mut channel = Map::new();
    let mut date = |field: &str, at_ms: i64| {
        channel.insert(field.to_owned(), json!(iso8601(at_ms)));
    };
    if let CommercialConsent::OptedIn(at_ms) = options.commercial {
        date("commercial_opted_in", at_ms);
    }
    if let Some(at_ms) = options.transactional_opted_in_ms {
        date("transactional_opted_in", at_ms);
    }
    match options.open_tracking {
        Some(TrackingConsent::OptedIn(at_ms)) => date("open_tracking_opted_in", at_ms),
        Some(TrackingConsent::OptedOut(at_ms)) => date("open_tracking_opted_out", at_ms),
        None => {}
    }
    match options.click_tracking {
        Some(TrackingConsent::OptedIn(at_ms)) => date("click_tracking_opted_in", at_ms),
        Some(TrackingConsent::OptedOut(at_ms)) => date("click_tracking_opted_out", at_ms),
        None => {}
    }
    channel.insert("type".into(), json!("email"));
    channel.insert("address".into(), json!(address));
    channel.extend(whereabouts);

    let mut body = json!({
        "channel": channel,
        "operation_metadata": { "source": "SDK" },
    });
    if options.commercial == CommercialConsent::DoubleOptIn {
        body["opt_in_mode"] = json!("double");
    }
    if !options.properties.is_empty() {
        body["properties"] = Value::Object(options.properties);
    }
    body
}
