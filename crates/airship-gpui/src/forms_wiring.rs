use std::sync::Arc;

use airship::{Airship, Result};
use airship_forms::{
    Environment, ModalOptions, OptInPrompt, OptInServices, OptInStatus, PromptOptions,
    SubscriptionEvent, SubscriptionForm, SubscriptionModal, SubscriptionOptions, Theme,
};
use async_trait::async_trait;
use gpui::{App, AppContext, Entity, Window};

use crate::{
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
    let contact = Arc::new(cx.airship().contact().clone());
    let environment = environment(cx);
    follow_scheme(&mut options.theme, cx);
    let form = cx.new(|cx| SubscriptionForm::new(options, contact, environment, window, cx));
    announce_registrations(&form, cx);
    form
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
    let contact = Arc::new(cx.airship().contact().clone());
    let environment = environment(cx);
    follow_scheme(&mut options.theme, cx);
    let modal =
        cx.new(|cx| SubscriptionModal::new(options, modal, contact, environment, window, cx));
    announce_registrations(&modal.read(cx).form().clone(), cx);
    modal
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

fn announce_registrations(form: &Entity<SubscriptionForm>, cx: &mut App) {
    let Some(hear) = cx.global::<Sdk>().hooks.registration.clone() else {
        return;
    };
    cx.subscribe(form, move |_, event, cx| {
        if let SubscriptionEvent::Registered(registration) = event {
            hear(registration, cx);
        }
    })
    .detach();
}

struct OptIn(Airship);

#[async_trait]
impl OptInServices for OptIn {
    /// Never [`OptInStatus::Permitted`]: a user who opted out is asked, not opted in silently.
    async fn status(&self) -> OptInStatus {
        let push = self.0.push();
        if push.is_opted_in() {
            OptInStatus::OptedIn
        } else if self.0.can_register().await {
            OptInStatus::Undecided
        } else {
            OptInStatus::Unavailable
        }
    }

    async fn opt_in(&self) -> Result<()> {
        self.0.register().await.map(drop)
    }
}
