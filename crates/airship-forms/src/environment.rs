use std::{sync::Arc, time::Duration};

use airship_core::{Clock, Locale, Storage, StorageExt};
use airship_ui::ImageLoader;
use gpui::{App, Context, Task};

use crate::timing::{History, Schedule, Step};

/// Opens a link that the user followed.
pub type OpenUrl = Arc<dyn Fn(&str, &mut App) + Send + Sync>;

/// What every view of this crate needs besides its own service.
#[derive(Clone)]
pub struct Environment {
    pub clock: Arc<dyn Clock>,
    /// Remembers when the user was asked, under keys that start with `forms.`.
    pub storage: Arc<dyn Storage>,
    /// Picks the translation.
    pub locale: Locale,
    /// Fetches banners and logos.
    pub images: ImageLoader,
    /// Opens a link in the terms or the footer of a form.
    pub open_url: OpenUrl,
}

impl Environment {
    /// An unreadable record counts as a user who was never asked.
    pub(crate) fn history(&self, id: &str) -> History {
        self.storage
            .read(&key(id))
            .inspect_err(|error| tracing::warn!(%error, id, "cannot read when the user was asked"))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub(crate) fn change_history(&self, id: &str, change: impl FnOnce(&mut History)) {
        let mut history = self.history(id);
        change(&mut history);
        if let Err(error) = self.storage.write(&key(id), &history) {
            tracing::warn!(%error, id, "cannot remember when the user was asked");
        }
    }

    /// Reports the steps of a started schedule until it ends or the task is dropped.
    pub(crate) fn follow<T: 'static>(
        &self,
        schedule: fn(&mut T) -> &mut Schedule,
        on_step: fn(&mut T, Step, &mut Context<T>),
        cx: &mut Context<T>,
    ) -> Task<()> {
        let clock = self.clock.clone();
        cx.spawn(async move |view, cx| {
            while let Ok(Some(next)) = view.update(cx, |view, _| schedule(view).next_at_ms()) {
                let wait = next.saturating_sub(clock.now_ms()).try_into().unwrap_or(0);
                if wait > 0 {
                    let timer = cx.background_executor().timer(Duration::from_millis(wait));
                    timer.await;
                }
                let now = clock.now_ms();
                let stepped = view.update(cx, |view, cx| {
                    if let Some(step) = schedule(view).advance(now) {
                        on_step(view, step, cx);
                    }
                });
                if stepped.is_err() {
                    return;
                }
            }
        })
    }
}

fn key(id: &str) -> String {
    format!("forms.{id}")
}
