//! Connects a displayed scene to the rest of the SDK.

use std::time::Duration;

use airship_automation::{EmbeddedMessage, InAppReporter, PreparedMessage};
use airship_channel::{
    AttributeValue, CommercialConsent, Contact, EmailOptions, SmsSender, SmsValidation,
    TrackingConsent,
};
use airship_core::{CoreContext, Error, HttpRequest, Method, Result};
use airship_layout::{
    model::{self, AsyncViewAuth, EmailOptIn, EmailRegistration, SmsRegistration},
    report::{Cause, LayoutContext, Report},
    scene::{AsyncViewError, AttributeChange, ChannelRegistration, InputToValidate, InputVerdict},
};
use airship_push::ActionSubject as Subject;
use serde_json::{Map, Value};

use crate::{
    actions::{ActionContext, ActionOutcome, Actions, SceneOrigin},
    audience::{Audience, AudienceChange},
    navigation::Links,
};

const ASYNC_VIEW_TIMEOUT: Duration = Duration::from_secs(60);

/// What scenes need while they are on screen, to be called from any thread or executor.
#[derive(Clone)]
pub struct Scenes {
    pub(crate) core: CoreContext,
    pub(crate) contact: Contact,
    pub(crate) audience: Audience,
    pub(crate) actions: Actions,
    pub(crate) links: Links,
}

impl Scenes {
    /// Starts one display of `message`.
    pub fn session(&self, message: &PreparedMessage) -> SceneSession {
        SceneSession {
            scenes: self.clone(),
            reporter: message.reporter.clone(),
            embedded: None,
        }
    }

    /// Like [`session`](Self::session), for a message in an embedded view. Dismiss the message
    /// itself with [`EmbeddedMessage::dismiss`].
    pub fn embedded_session(&self, message: &EmbeddedMessage) -> SceneSession {
        SceneSession {
            embedded: Some(message.clone()),
            ..self.session(&message.message)
        }
    }

    /// Checks an address the user typed. Phone numbers are checked by Airship.
    pub fn validate_input(
        &self,
        input: InputToValidate,
    ) -> impl Future<Output = InputVerdict> + Send + use<> {
        let contact = self.contact.clone();
        async move {
            let (number, sender) = match input {
                InputToValidate::Email(address) => return email_verdict(&address),
                InputToValidate::Sms {
                    number,
                    sender_id: Some(sender),
                    ..
                } => (number, SmsSender::Sender(sender)),
                InputToValidate::Sms { number, prefix, .. } => (number, SmsSender::Prefix(prefix)),
            };
            match contact.validate_sms(&number, sender).await {
                Ok(SmsValidation::Valid { msisdn }) => InputVerdict::Valid(msisdn),
                Ok(SmsValidation::Invalid) => InputVerdict::Invalid,
                Err(error) => {
                    tracing::warn!(%error, "could not check a phone number");
                    InputVerdict::Unavailable
                }
            }
        }
    }

    /// Fetches content a scene loads while it is on screen.
    ///
    /// Like the web SDK it sends no credentials, and fails for a view that asks for them.
    pub fn load_async_view(
        &self,
        url: &str,
        auth: Option<AsyncViewAuth>,
    ) -> impl Future<Output = Result<Value, AsyncViewError>> + Send + use<> {
        let transport = self.core.transport.clone();
        let request = HttpRequest {
            method: Method::Get,
            url: url.to_owned(),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: None,
            timeout: ASYNC_VIEW_TIMEOUT,
        };
        let content = self.core.runtime.run(async move {
            if auth.is_some() {
                return Err(Error::UnsupportedContext(
                    "scene content that needs credentials".into(),
                ));
            }
            let response = transport.send(request).await?.into_success()?;
            response.json::<Value>()
        });
        async move {
            content.await.map_err(|error| {
                tracing::warn!(%error, "scene content not loaded");
                match error {
                    Error::Http { status, .. } => AsyncViewError::Server { status },
                    Error::Timeout => AsyncViewError::Timeout,
                    _ => AsyncViewError::Client,
                }
            })
        }
    }
}

/// One display of one scene. Takes what `airship_layout` returns as effects.
///
/// The scene keeps count of its own pages and forms, so do not call the message's reporter as
/// well. Views that show the same embedded message have a session each, and their pages are
/// reported as one history.
#[derive(Clone)]
pub struct SceneSession {
    scenes: Scenes,
    reporter: InAppReporter,
    embedded: Option<EmbeddedMessage>,
}

impl SceneSession {
    /// Sends what the scene reports about itself. Call it for each report among its effects.
    pub fn report(&self, report: &Report, context: &LayoutContext) {
        if let (Report::Displayed, Some(embedded)) = (report, &self.embedded) {
            return embedded.scene_displayed(context.to_json());
        }
        self.reporter
            .scene_reported(report.event_type(), report.body(), context.to_json());
    }

    /// Runs actions in the background.
    pub fn run_actions(&self, actions: &Map<String, Value>, context: &LayoutContext) {
        // They run on without the future, which only carries their outcomes.
        drop(self.run_actions_for_outcomes(actions, context));
    }

    /// Like [`Self::run_actions`], and tells how each action ended.
    ///
    /// They run to their end even if the returned future is dropped.
    pub fn run_actions_for_outcomes(
        &self,
        actions: &Map<String, Value>,
        context: &LayoutContext,
    ) -> impl Future<Output = Vec<(String, ActionOutcome)>> + Send + use<> {
        let origin = SceneOrigin {
            reporter: self.reporter.clone(),
            layout: context.to_json(),
        };
        let is_user_interaction = context.cause == Cause::User;
        let context = ActionContext::of_scene(is_user_interaction, origin);
        self.scenes.actions.run(actions, context)
    }

    /// Stores the answers of a form as attributes. Returns the first failure.
    pub fn set_attributes(&self, changes: &[AttributeChange]) -> Result<()> {
        let changes = changes.iter().flat_map(|change| {
            let value: AttributeValue = match &change.value {
                model::AttributeValue::Text(text) => text.as_str().into(),
                model::AttributeValue::Number(number) => (*number).into(),
            };
            let names = [
                (Subject::Channel, &change.name.channel),
                (Subject::Contact, &change.name.contact),
            ];
            names.into_iter().filter_map(move |(subject, name)| {
                Some(AudienceChange::Attribute {
                    subject,
                    name: name.clone()?,
                    value: Some(value.clone()),
                })
            })
        });
        self.scenes.audience.apply(changes.collect())
    }

    /// Registers the addresses of a form in the background, one after the other.
    pub fn register_channels(&self, registrations: Vec<ChannelRegistration>) {
        let core = &self.scenes.core;
        let contact = self.scenes.contact.clone();
        let now_ms = core.clock.now_ms();
        drop(core.runtime.run(async move {
            for registration in registrations {
                let outcome = match registration {
                    ChannelRegistration::Email { address, options } => {
                        contact
                            .register_email(&address, email_options(options, now_ms))
                            .await
                    }
                    ChannelRegistration::Sms {
                        address,
                        options: SmsRegistration::OptIn { sender_id },
                    } => contact.register_sms(&address, &sender_id).await,
                };
                if let Err(error) = outcome {
                    tracing::warn!(%error, "an address from a form was not registered");
                }
            }
            Ok(())
        }));
    }

    /// Opens a link in a text of the scene, in the background. The
    /// [`NavigationHandler`](crate::NavigationHandler) is asked first.
    pub fn open_url(&self, url: &str) {
        let (links, url) = (self.scenes.links.clone(), url.to_owned());
        drop(self.scenes.core.runtime.run(async move {
            let outcome = links.open(&url, true).await;
            outcome.inspect_err(|error| tracing::warn!(%error, "a link was not opened"))
        }));
    }
}

/// Asks no more than the web SDK does: something before the `@`, and a domain with a dot.
fn email_verdict(address: &str) -> InputVerdict {
    let address = address.trim();
    let is_valid = address.split_once('@').is_some_and(|(user, host)| {
        let labels = host.split_once('.');
        let is_host =
            labels.is_some_and(|(name, rest)| !name.trim().is_empty() && !rest.trim().is_empty());
        !user.trim().is_empty() && is_host
    });
    if is_valid {
        InputVerdict::Valid(address.to_owned())
    } else {
        InputVerdict::Invalid
    }
}

fn email_options(registration: EmailRegistration, now_ms: i64) -> EmailOptions {
    let tracking = |is_opted_in: Option<bool>| {
        is_opted_in.map(|is_opted_in| match is_opted_in {
            true => TrackingConsent::OptedIn(now_ms),
            false => TrackingConsent::OptedOut(now_ms),
        })
    };
    EmailOptions {
        commercial: match registration.opt_in {
            EmailOptIn::DoubleOptIn => CommercialConsent::DoubleOptIn,
            EmailOptIn::Commercial if registration.commercial_opted_in == Some(true) => {
                CommercialConsent::OptedIn(now_ms)
            }
            EmailOptIn::Commercial | EmailOptIn::Transactional => CommercialConsent::Unknown,
        },
        open_tracking: tracking(registration.open_tracking_opted_in),
        click_tracking: tracking(registration.click_tracking_opted_in),
        properties: registration.properties.unwrap_or_default(),
        ..EmailOptions::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_email_address_needs_a_user_and_a_domain_with_a_dot() {
        for address in ["ada@ferry.example", " ada@ferry.example\n", "a+b@c.d.e"] {
            let expected = InputVerdict::Valid(address.trim().into());
            assert_eq!(email_verdict(address), expected, "{address}");
        }
        for address in [
            "",
            "ada",
            "ada@",
            "ada@ferry",
            "@ferry.example",
            "ada@.example",
            "ada@ferry.",
        ] {
            assert_eq!(email_verdict(address), InputVerdict::Invalid, "{address}");
        }
    }

    #[test]
    fn a_form_decides_which_consent_an_address_carries() {
        let registration = |opt_in, commercial_opted_in| EmailRegistration {
            opt_in,
            commercial_opted_in,
            open_tracking_opted_in: Some(false),
            click_tracking_opted_in: None,
            properties: None,
        };
        for (opt_in, flag, expected) in [
            (
                EmailOptIn::Commercial,
                Some(true),
                CommercialConsent::OptedIn(5),
            ),
            (
                EmailOptIn::Commercial,
                Some(false),
                CommercialConsent::Unknown,
            ),
            (
                EmailOptIn::Transactional,
                Some(true),
                CommercialConsent::Unknown,
            ),
            (
                EmailOptIn::DoubleOptIn,
                None,
                CommercialConsent::DoubleOptIn,
            ),
        ] {
            let options = email_options(registration(opt_in, flag), 5);
            assert_eq!(options.commercial, expected, "{opt_in:?} {flag:?}");
            assert_eq!(options.open_tracking, Some(TrackingConsent::OptedOut(5)));
            assert_eq!(options.click_tracking, None);
        }
    }
}
