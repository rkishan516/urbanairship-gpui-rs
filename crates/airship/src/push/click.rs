//! What a click on a notification or one of its buttons sets off.

use airship_analytics::{Analytics, CustomEvent};
use airship_core::{CoreContext, Feature, Result};
use airship_push::{
    ActionSubject, OpenTarget, PushActions, PushCustomEvent, PushMessage, SubscriptionChange,
};

use crate::{
    actions::SCENE_PAGE_PRODUCT,
    audience::{Audience, AudienceChange},
    navigation::Links,
    schedules::{LandingScene, LocalSchedules},
};

pub(crate) struct Clicks {
    pub core: CoreContext,
    pub audience: Audience,
    pub analytics: Analytics,
    pub schedules: LocalSchedules,
    pub links: Links,
}

impl Clicks {
    /// Changes the audience and reports the click before it returns, so that both come before
    /// whatever the app does next. The rest runs in the background, step by step. A step that
    /// fails does not stop the next one.
    pub fn handle(
        &self,
        push: &PushMessage,
        button_id: Option<&str>,
        actions: &PushActions,
    ) -> impl Future<Output = ()> + Send + use<> {
        let actions = actions.clone();
        let push_id = push.push_id.clone();
        if self.audience.is_enabled() {
            // Failures are logged one by one.
            let _ = self.audience.apply(audience_changes(&actions));
        }
        let can_report = self.core.privacy.is_enabled(Feature::Analytics) && !push_id.is_empty();
        if can_report {
            let reported = match button_id {
                Some(id) => self
                    .analytics
                    .notification_button_clicked(&push_id, id)
                    .map(drop),
                None => self.analytics.notification_clicked(&push_id),
            };
            log("click not reported", reported);
        }

        let url = match actions.open {
            Some(OpenTarget::Url(url)) => Some(url),
            Some(OpenTarget::App) | None => None,
        };
        let event = actions
            .custom_event
            .filter(|_| can_report)
            .map(|event| custom_event(event, url.as_deref()));
        let config = &self.core.config;
        let can_show_scene = config.in_app_automation_enabled
            && self.core.privacy.is_enabled(Feature::InAppAutomation);
        let scene = actions
            .scene
            .filter(|_| can_show_scene)
            .map(|scene| LandingScene {
                id: push_id,
                layout: scene.layout,
                reporting_context: scene.reporting_context,
                product_id: Some(SCENE_PAGE_PRODUCT.into()),
                is_from_push: true,
            });

        let (analytics, schedules, links) = (
            self.analytics.clone(),
            self.schedules.clone(),
            self.links.clone(),
        );
        let steps = self.core.runtime.run(async move {
            if let Some(event) = event {
                log("custom event not tracked", analytics.track(event).await);
            }
            if let Some(scene) = scene {
                log("scene not scheduled", schedules.show_scene(scene));
            }
            if let Some(url) = url {
                log("URL not opened", links.open(&url, true).await);
            }
            Ok(())
        });
        async move { steps.await.unwrap_or_default() }
    }
}

fn log<T>(what: &str, outcome: Result<T>) {
    if let Err(error) = outcome {
        tracing::warn!(%error, "after a click on a push: {what}");
    }
}

/// Tags come before subscription lists.
fn audience_changes(actions: &PushActions) -> Vec<AudienceChange> {
    let device_tags = [(true, &actions.add_tags), (false, &actions.remove_tags)];
    let device_tags = device_tags
        .into_iter()
        .filter(|(_, tags)| !tags.is_empty())
        .map(|(add, tags)| AudienceChange::Tags {
            subject: ActionSubject::Channel,
            add,
            group: airship_channel::DEVICE_GROUP.into(),
            tags: tags.clone(),
        });
    let tags = actions
        .tag_changes
        .iter()
        .map(|change| AudienceChange::Tags {
            subject: change.subject,
            add: change.add,
            group: change.group.clone(),
            tags: change.tags.clone(),
        });
    let lists = actions.subscription_changes.iter().filter_map(list_change);
    device_tags.chain(tags).chain(lists).collect()
}

fn list_change(change: &SubscriptionChange) -> Option<AudienceChange> {
    let list_id = change.list_id.clone();
    let subscribe = change.subscribe;
    Some(match change.subject {
        ActionSubject::Channel => AudienceChange::ChannelList { list_id, subscribe },
        ActionSubject::Contact => {
            let scope = change.scope.as_deref()?.parse();
            let Ok(scope) = scope else {
                tracing::warn!(list_id, "a push names an unknown subscription scope");
                return None;
            };
            AudienceChange::ContactList {
                list_id,
                subscribe,
                scope,
            }
        }
    })
}

fn custom_event(event: PushCustomEvent, url: Option<&str>) -> CustomEvent {
    let mut custom = CustomEvent::new(event.name).transaction_id(uuid::Uuid::new_v4().to_string());
    if let Some(value) = event.value {
        custom = custom.value(value);
    }
    if !event.properties.is_empty() {
        custom = custom.properties(event.properties);
    }
    match url {
        Some(url) => custom.interaction("url", url),
        None => custom,
    }
}
