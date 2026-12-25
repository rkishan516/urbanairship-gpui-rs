use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use airship::{
    DisplayOutcome, Error, InAppMessage, PreparedMessage, Renderer, Result, Scenes,
    layout::model::{AirshipLayout, MediaType, ViewKind},
};
use airship_scene_view::HostNeed;
use async_trait::async_trait;
use futures::{channel::oneshot, future};
use gpui::App;

use crate::{
    foreground::Foreground,
    scene::layout_of,
    sdk::Sdk,
    stage::{self, Display},
};

/// Shows in-app messages in the app's windows.
pub(crate) struct Presenter {
    scenes: Scenes,
    foreground: Foreground,
    shown: AtomicU64,
}

impl Presenter {
    pub fn new(scenes: Scenes, foreground: Foreground) -> Self {
        Self {
            scenes,
            foreground,
            shown: AtomicU64::new(0),
        }
    }
}

#[async_trait]
impl Renderer for Presenter {
    async fn prepare(&self, message: &InAppMessage) -> Result<()> {
        if let Ok(layout) = layout_of(message) {
            self.foreground.send(move |cx| announce(&layout, cx));
        }
        if message.embedded_id().is_some() {
            return Ok(());
        }
        let (ready, is_ready) = oneshot::channel();
        self.foreground.send(|cx| stage::when_ready(ready, cx));
        is_ready
            .await
            .map_err(|_| Error::UnsupportedContext("no window has an AirshipLayer".into()))
    }

    async fn display(&self, message: PreparedMessage) -> DisplayOutcome {
        let layout = match layout_of(&message.message) {
            Ok(layout) => Arc::new(layout),
            Err(reason) => return DisplayOutcome::NotDisplayable(reason),
        };
        let id = self.shown.fetch_add(1, Ordering::Relaxed);
        let session = self.scenes.session(&message);
        let _withdraw = Withdraw {
            id,
            foreground: self.foreground.clone(),
        };
        let (done, outcome) = oneshot::channel();
        self.foreground.send(move |cx| {
            let display = Display {
                id,
                message,
                layout,
                session,
                done,
            };
            stage::present(display, cx);
        });
        match outcome.await {
            Ok(outcome) => outcome,
            // Nobody has seen it, and the app quits. Any answer would count as a display.
            Err(_) => future::pending().await,
        }
    }
}

/// Tells the app which pages and videos it is going to be asked for.
fn announce(layout: &AirshipLayout, cx: &mut App) {
    let extensions = cx.global::<Sdk>().hooks.scenes.clone();
    layout.view.walk(&mut |view| {
        let need = match &view.kind {
            ViewKind::WebView(page) => HostNeed::WebView { url: &page.url },
            ViewKind::Media(media) if media.media_type != MediaType::Image => {
                HostNeed::Video(media.media_type)
            }
            _ => return,
        };
        extensions.prepare(need, cx);
    });
}

/// Closes a message whose display nobody waits for any more.
struct Withdraw {
    id: u64,
    foreground: Foreground,
}

impl Drop for Withdraw {
    fn drop(&mut self) {
        let id = self.id;
        self.foreground.send(move |cx| stage::withdraw(id, cx));
    }
}
