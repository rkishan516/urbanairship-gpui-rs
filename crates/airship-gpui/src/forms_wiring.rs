use std::sync::Arc;

use airship::{Airship, Result};
use airship_forms::{
    Environment, ModalOptions, OptInPrompt, OptInServices, OptInStatus, PromptOptions,
    SubscriptionForm, SubscriptionModal, SubscriptionOptions,
};
use async_trait::async_trait;
use gpui::{App, AppContext, Entity, Window};

use crate::sdk::{AirshipExt, Sdk};

/// A form that registers an email address or a phone number with the contact.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn subscription_form(
    options: SubscriptionOptions,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SubscriptionForm> {
    let contact = Arc::new(cx.airship().contact().clone());
    let environment = environment(cx);
    cx.new(|cx| SubscriptionForm::new(options, contact, environment, window, cx))
}

/// The form in a dialog that the app opens, or that opens by itself after a while. Render the
/// entity anywhere in the window.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn subscription_modal(
    options: SubscriptionOptions,
    modal: ModalOptions,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SubscriptionModal> {
    let contact = Arc::new(cx.airship().contact().clone());
    let environment = environment(cx);
    cx.new(|cx| SubscriptionModal::new(options, modal, contact, environment, window, cx))
}

/// Asks the user to turn on notifications. Render the entity anywhere in the window.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn opt_in_prompt(options: PromptOptions, cx: &mut App) -> Entity<OptInPrompt> {
    let services = Arc::new(OptIn(cx.airship().clone()));
    let environment = environment(cx);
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
    }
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
