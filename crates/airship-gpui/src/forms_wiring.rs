use std::sync::Arc;

use airship::{Airship, Contact, EmailOptions, Result};
use airship_forms::{
    Environment, ModalOptions, OptInPrompt, OptInServices, OptInStatus, PromptOptions,
    Registration, SubscriptionForm, SubscriptionModal, SubscriptionOptions, SubscriptionServices,
    Theme,
};
use async_trait::async_trait;
use gpui::{App, AppContext, Entity, Window};

use crate::{
    foreground::Foreground,
    host::open_link,
    sdk::{AirshipExt, Sdk},
};

/// A form that registers an email address or a phone number with the contact.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn subscription_form(
    mut options: SubscriptionOptions,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SubscriptionForm> {
    let services = Arc::new(Subscriptions::new(cx));
    let environment = environment(cx);
    follow_scheme(&mut options.theme, cx);
    cx.new(|cx| SubscriptionForm::new(options, services, environment, window, cx))
}

/// The form in a dialog that the app opens, or that opens by itself after a while. Render the
/// entity anywhere in the window.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn subscription_modal(
    mut options: SubscriptionOptions,
    modal: ModalOptions,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SubscriptionModal> {
    let services = Arc::new(Subscriptions::new(cx));
    let environment = environment(cx);
    follow_scheme(&mut options.theme, cx);
    cx.new(|cx| SubscriptionModal::new(options, modal, services, environment, window, cx))
}

/// Asks the user to turn on notifications. Render the entity anywhere in the window.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn opt_in_prompt(mut options: PromptOptions, cx: &mut App) -> Entity<OptInPrompt> {
    let services = Arc::new(OptIn(cx.airship().clone()));
    let environment = environment(cx);
    follow_scheme(&mut options.theme, cx);
    cx.new(|cx| OptInPrompt::new(options, services, environment, cx))
}

fn environment(cx: &App) -> Environment {
    let sdk = cx.global::<Sdk>();
    let core = sdk.airship.core();
    Environment {
        clock: core.clock.clone(),
        storage: core.storage.clone(),
        locale: core.locale.get(),
        images: sdk.images.clone(),
        open_url: Arc::new(open_link),
    }
}

fn follow_scheme(theme: &mut Theme, cx: &App) {
    theme.scheme = theme.scheme.or(cx.global::<Sdk>().hooks.scheme);
}

/// The contact, and the app that hears of each address it gets. A form cannot tell the app, because
/// it may have left the screen before the answer comes.
struct Subscriptions {
    contact: Contact,
    foreground: Foreground,
}

impl Subscriptions {
    fn new(cx: &App) -> Self {
        let sdk = cx.global::<Sdk>();
        Self {
            contact: sdk.airship.contact().clone(),
            foreground: sdk.foreground.clone(),
        }
    }

    fn announce(&self, registration: Registration) {
        self.foreground.send(move |cx| {
            if let Some(hear) = cx.global::<Sdk>().hooks.registration.clone() {
                hear(&registration, cx);
            }
        });
    }
}

#[async_trait]
impl SubscriptionServices for Subscriptions {
    async fn register_email(&self, address: &str, options: EmailOptions) -> Result<String> {
        let channel_id = self.contact.register_email(address, options).await?;
        self.announce(Registration::Email {
            address: address.into(),
            channel_id: channel_id.clone(),
        });
        Ok(channel_id)
    }

    async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String> {
        let channel_id = self.contact.register_sms(msisdn, sender).await?;
        self.announce(Registration::Sms {
            msisdn: msisdn.into(),
            sender: sender.into(),
            channel_id: channel_id.clone(),
        });
        Ok(channel_id)
    }
}

struct OptIn(Airship);

#[async_trait]
impl OptInServices for OptIn {
    /// Never [`OptInStatus::Permitted`], so that nobody is opted in without a question.
    async fn status(&self) -> OptInStatus {
        let push = self.0.push();
        if push.is_opted_in() {
            OptInStatus::OptedIn
        } else if !self.0.can_register().await {
            OptInStatus::Unavailable
        } else if push.has_opted_out() {
            OptInStatus::OptedOut
        } else {
            OptInStatus::Undecided
        }
    }

    async fn opt_in(&self) -> Result<()> {
        self.0.register().await.map(drop)
    }
}
