//! What actions ask of the desktop.

use std::sync::Arc;

use airship::{
    ActionContext, AppHost, Error, NavigationHandler, PermissionDelegate, PermissionStatus, Result,
    Storage,
};
use airship_core::StorageExt;
use async_trait::async_trait;
use gpui::{App, ClipboardItem};
use serde_json::{Map, Value};
use url::Url;

use crate::{
    foreground::Foreground,
    preferences::open_preference_center,
    sdk::{AirshipExt, Sdk},
    stage,
};

pub(crate) struct Desktop(pub Foreground);

#[async_trait]
impl AppHost for Desktop {
    async fn open_url(&self, url: &Url) -> Result<()> {
        let url = url.to_string();
        self.0.run(move |cx| cx.open_url(&url)).await
    }

    async fn share_text(&self, text: &str) -> Result<()> {
        let text = text.to_owned();
        self.0.run(move |cx| share(text, cx)).await
    }

    async fn copy_text(&self, text: &str) -> Result<()> {
        let item = ClipboardItem::new_string(text.to_owned());
        self.0.run(move |cx| cx.write_to_clipboard(item)).await
    }

    async fn open_preference_center(&self, id: &str) -> Result<()> {
        let id = id.to_owned();
        self.0
            .run(move |cx| open_preference_center(&id, cx))
            .await?
    }
}

fn share(text: String, cx: &mut App) {
    let hooks = &cx.global::<Sdk>().hooks;
    if let Some(share) = hooks.share.clone() {
        return share(&text, cx);
    }
    let copied = hooks.words.copied.clone();
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    if let Some(front) = stage::drawn_front(cx) {
        front.update(cx, |layer, _, cx| layer.say(copied, cx)).ok();
    }
}

/// Opens a link that the user clicked in a form or a preference center, the way actions do: the
/// app sees it first, and only addresses that are safe to hand to the system go there.
pub(crate) fn open_link(url: &str, cx: &mut App) {
    let open = Map::from_iter([("open_external_url_action".to_owned(), Value::from(url))]);
    // A page can be older than an `init` that failed.
    if let Some(airship) = cx.try_airship() {
        let actions = airship.actions();
        drop(actions.run(&open, ActionContext::user_interaction()));
    }
}

/// Asks the hook of the app before a URL leaves it.
pub(crate) struct AppNavigation(pub Foreground);

#[async_trait]
impl NavigationHandler for AppNavigation {
    async fn open_url(&self, url: &str, is_user_interaction: bool) -> bool {
        let url = url.to_owned();
        let handled = self.0.run(move |cx| {
            let open = cx.global::<Sdk>().hooks.open_url.clone();
            open.is_some_and(|open| open(&url, is_user_interaction, cx))
        });
        handled.await.unwrap_or(false)
    }
}

const AGREED: &str = "gpui.notifications_agreed";

/// Remembers that the user agreed to notifications.
///
/// GPUI cannot ask the system whether it lets the app notify. Desktops allow it until the user
/// turns it off in the settings, so what counts is that somebody said yes in the app.
pub(crate) struct NotificationPermission(pub Arc<dyn Storage>);

#[async_trait]
impl PermissionDelegate for NotificationPermission {
    async fn check(&self) -> PermissionStatus {
        match self.0.read(AGREED) {
            Ok(Some(true)) => PermissionStatus::Granted,
            _ => PermissionStatus::NotDetermined,
        }
    }

    async fn request(&self) -> PermissionStatus {
        if let Err(error) = self.0.write(AGREED, &true) {
            let error: Error = error;
            tracing::warn!(%error, "cannot remember that the user agreed to notifications");
        }
        PermissionStatus::Granted
    }
}
