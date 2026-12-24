use std::sync::Arc;

use airship::{
    ActionContext, ActionOutcome, Airship, Error, Result, preference_center::ContactLists,
};
use airship_preference_view::{
    PreferenceCenter, PreferenceCenterServices, PreferenceCenterView, SubscriptionEdit,
};
use async_trait::async_trait;
use futures::{StreamExt, stream};
use gpui::{App, AppContext, AsyncApp, Entity, Subscription, Task, WeakEntity, Window};
use serde_json::{Map, Value};

use crate::{
    sdk::{AirshipExt, Sdk},
    stage,
};

/// The preference center `id`, for a page or a window of the app.
///
/// It follows its definition, the notification opt-in and the contact. Give it a parent with a
/// height: it fills it and scrolls.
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
        let mut view = PreferenceCenterView::new(id, services, images, window, cx);
        view.set_theme(theme, cx);
        view.set_text(text, cx);
        view.set_conditions(airship.preference_centers().conditions(), cx);
        view
    });
    let follow = follow(view.downgrade(), airship, cx);
    keep(follow, &view, cx).detach();
    view
}

/// Shows the preference center `id` the way actions do: over the front window with an
/// [`AirshipLayer`](crate::AirshipLayer), or through
/// [`Options::on_open_preference_center`](crate::Options::on_open_preference_center).
pub fn open_preference_center(id: &str, cx: &mut App) -> Result<()> {
    let hooks = cx.try_global::<Sdk>().map(|sdk| &sdk.hooks);
    if let Some(open) = hooks.and_then(|hooks| hooks.open_preference_center.clone()) {
        open(id, cx);
        return Ok(());
    }
    let front = stage::front(cx)
        .ok_or_else(|| Error::UnsupportedContext("no window has an AirshipLayer".into()))?;
    let id = id.to_owned();
    // The caller may be in the middle of an update of that window.
    cx.defer(move |cx| {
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

fn follow(view: WeakEntity<PreferenceCenterView>, airship: Airship, cx: &mut App) -> Task<()> {
    enum Change {
        OptIn,
        Contact,
        Definition,
    }
    let opt_in = airship.push().opt_in_changes().map(|_| Change::OptIn);
    let contact = airship.contact().changes().map(|_| Change::Contact);
    let definitions = airship.preference_centers().changes();
    let definitions = definitions.map(|_| Change::Definition);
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
                Change::Definition => view.update(cx, |view, cx| view.refresh(cx)),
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
}
