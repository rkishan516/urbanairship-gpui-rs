use std::sync::Arc;

use airship::{
    ActionContext, ActionOutcome, Airship, ChannelPlatform, CommercialConsent, EmailOptions, Error,
    Result, SmsSender, SmsValidation, preference_center::ContactLists,
};
use airship_preference_view::{
    AddedChannel, ContactChannel, ContactChannelKind, ContactChannelServices, NewContactChannel,
    PreferenceCenter, PreferenceCenterServices, PreferenceCenterView, SubscriptionEdit,
};
use async_trait::async_trait;
use futures::{StreamExt, stream};
use gpui::{App, AppContext, AsyncApp, Entity, Subscription, Task, WeakEntity, Window};
use serde_json::{Map, Value};

use crate::{
    host::open_link,
    sdk::{AirshipExt, Sdk},
    stage,
};

/// The preference center `id`, for a page or a window of the app.
///
/// It loads when it is drawn for the first time, and follows its definition, the notification
/// opt-in and the contact. Give it a parent with a height: it fills it and scrolls.
///
/// # Panics
///
/// Before [`init`](crate::init) succeeded.
pub fn preference_center(
    id: impl Into<String>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PreferenceCenterView> {
    let id = id.into();
    let airship = cx.airship().clone();
    let sdk = cx.global::<Sdk>();
    let images = sdk.images.clone();
    let theme = sdk.hooks.preference_center_theme.clone();
    let text = sdk.hooks.preference_center_text.clone();
    let view = cx.new(|cx| {
        let services = Arc::new(Services(airship.clone()));
        let mut view = PreferenceCenterView::new(id.clone(), services, images, window, cx);
        view.set_theme(theme, cx);
        view.set_text(text, cx);
        view.set_conditions(airship.preference_centers().conditions(), cx);
        view
    });
    let follow = follow(view.downgrade(), id, airship, cx);
    keep(follow, &view, cx).detach();
    view
}

/// Shows the preference center `id` the way actions do: over the front window with an
/// [`AirshipLayer`](crate::AirshipLayer), or through
/// [`Options::on_open_preference_center`](crate::Options::on_open_preference_center).
///
/// Fails if there is no layer, or if the app has stopped drawing the ones there are.
pub fn open_preference_center(id: &str, cx: &mut App) -> Result<()> {
    let hooks = cx.try_global::<Sdk>().map(|sdk| &sdk.hooks);
    if let Some(open) = hooks.and_then(|hooks| hooks.open_preference_center.clone()) {
        open(id, cx);
        return Ok(());
    }
    let front = stage::usable_front(cx)
        .ok_or_else(|| Error::UnsupportedContext("no window draws an AirshipLayer".into()))?;
    let id = id.to_owned();
    // The caller may be in the middle of an update of that window.
    cx.defer(move |cx| {
        if cx.try_airship().is_none() {
            return;
        }
        let open = front.update(cx, |layer, window, cx| {
            layer.open_preference_center(&id, window, cx);
        });
        if let Err(error) = open {
            tracing::warn!(%error, "the window closed before the preference center opened");
        }
    });
    Ok(())
}

/// Ends the task with the view.
fn keep(task: Task<()>, view: &Entity<PreferenceCenterView>, cx: &mut App) -> Subscription {
    cx.observe_release(view, move |_, _| drop(task))
}

fn follow(
    view: WeakEntity<PreferenceCenterView>,
    id: String,
    airship: Airship,
    cx: &mut App,
) -> Task<()> {
    enum Change {
        OptIn,
        Contact,
        Definition(Option<PreferenceCenter>),
    }
    let opt_in = airship.push().opt_in_changes().map(|_| Change::OptIn);
    let contact = airship.contact().changes().map(|_| Change::Contact);
    let definitions = airship.preference_centers().changes();
    let definitions = definitions.map(move |centers| {
        let mut centers = centers.into_iter();
        Change::Definition(centers.find(|center| center.id == id))
    });
    let mut changes = stream::select(stream::select(opt_in, contact), definitions);
    cx.spawn(async move |cx: &mut AsyncApp| {
        let centers = airship.preference_centers();
        while let Some(change) = changes.next().await {
            let is_open = match change {
                Change::OptIn => {
                    let conditions = centers.conditions();
                    view.update(cx, |view, cx| view.set_conditions(conditions, cx))
                }
                Change::Contact => view.update(cx, |view, cx| view.contact_changed(cx)),
                Change::Definition(center) => {
                    view.update(cx, |view, cx| view.definition_changed(center, cx))
                }
            };
            if is_open.is_err() {
                return;
            }
        }
    })
}

struct Services(Airship);

#[async_trait]
impl PreferenceCenterServices for Services {
    async fn center(&self, id: &str) -> Result<Option<PreferenceCenter>> {
        self.0.preference_centers().get(id).await
    }

    async fn channel_lists(&self) -> Result<Vec<String>> {
        self.0.preference_centers().channel_lists().await
    }

    async fn contact_lists(&self) -> Result<ContactLists> {
        self.0.preference_centers().contact_lists().await
    }

    async fn save(&self, edits: Vec<SubscriptionEdit>) -> Result<()> {
        self.0.preference_centers().save(&edits)
    }

    async fn run_actions(&self, actions: Map<String, Value>) -> Result<()> {
        let context = ActionContext::user_interaction();
        for (name, outcome) in self.0.actions().run(&actions, context).await {
            match outcome {
                ActionOutcome::Done => {}
                ActionOutcome::Failed(error) => return Err(error),
                ActionOutcome::Unknown => {
                    return Err(Error::InvalidValue(format!("there is no action {name}")));
                }
            }
        }
        Ok(())
    }

    fn open_url(&self, url: &str, cx: &mut App) {
        open_link(url, cx);
    }

    fn contact_channels(&self) -> Option<&dyn ContactChannelServices> {
        Some(self)
    }
}

#[async_trait]
impl ContactChannelServices for Services {
    async fn list(&self) -> Result<Vec<ContactChannel>> {
        let channels = self.0.contact().channels().await?;
        Ok(channels.into_iter().filter_map(shown).collect())
    }

    async fn add(&self, channel: NewContactChannel) -> Result<AddedChannel> {
        let added = match channel {
            NewContactChannel::Email {
                address,
                properties,
            } => {
                let options = EmailOptions {
                    commercial: CommercialConsent::DoubleOptIn,
                    properties,
                    ..EmailOptions::default()
                };
                let contact = self.0.contact();
                contact.register_email(&address, options).await.map(|_| ())
            }
            NewContactChannel::Sms { number, sender } => {
                self.add_number(&number, sender.sender_id).await
            }
        };
        match added {
            Ok(()) => Ok(AddedChannel::Added),
            Err(error) if matches!(error.status(), Some(400 | 422)) => Ok(AddedChannel::Invalid),
            Err(Error::Validation(_)) => Ok(AddedChannel::Invalid),
            Err(error) => Err(error),
        }
    }

    async fn resend_opt_in(&self, channel: ContactChannel) -> Result<()> {
        let contact = self.0.contact();
        contact
            .resend_opt_in(platform(channel.kind), &channel.channel_id)
            .await
    }

    async fn remove(&self, channel: ContactChannel) -> Result<()> {
        let contact = self.0.contact();
        contact
            .disassociate_channel(platform(channel.kind), &channel.channel_id)
            .await
    }
}

impl Services {
    async fn add_number(&self, number: &str, sender: String) -> Result<()> {
        let contact = self.0.contact();
        let owner = contact.named_user_id();
        let from = SmsSender::Sender(sender.clone());
        let SmsValidation::Valid { msisdn } = contact.validate_sms(number, from).await? else {
            return Err(Error::Validation("not a phone number".into()));
        };
        if contact.named_user_id() != owner {
            // Somebody else has logged in. The number is not theirs.
            return Err(Error::UnsupportedContext(
                "the contact changed meanwhile".into(),
            ));
        }
        contact.register_sms(&msisdn, &sender).await.map(|_| ())
    }
}

fn shown(channel: airship::ContactChannel) -> Option<ContactChannel> {
    let kind = match channel.platform {
        ChannelPlatform::Email => ContactChannelKind::Email,
        ChannelPlatform::Sms => ContactChannelKind::Sms,
        _ => return None,
    };
    Some(ContactChannel {
        channel_id: channel.channel_id,
        kind,
        address: channel.address,
        is_opted_in: channel.is_opted_in,
    })
}

fn platform(kind: ContactChannelKind) -> ChannelPlatform {
    match kind {
        ContactChannelKind::Email => ChannelPlatform::Email,
        ContactChannelKind::Sms => ChannelPlatform::Sms,
    }
}
