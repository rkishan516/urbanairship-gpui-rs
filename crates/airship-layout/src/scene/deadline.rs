//! When time alone changes the scene next.

use std::time::Duration;

use super::field::Field;
use super::{Life, SceneState};
use crate::model::Presentation;

/// What the Web SDK takes when the layout does not say.
const DEFAULT_EXIT: Duration = Duration::from_millis(300);

/// A modal covers the app until it is gone, so that may not take forever.
const LONGEST_EXIT: Duration = Duration::from_secs(60);

/// A delay that the server sent. One that is too long to count never ends.
pub(super) fn seconds(value: f64) -> Duration {
    Duration::try_from_secs_f64(value.max(0.)).unwrap_or(Duration::MAX)
}

impl SceneState {
    /// How long the scene stays as it is unless something happens to it. A host
    /// may sleep that long and then send one `SceneEvent::Tick`. `None` when
    /// nothing is timed. Only [`PagerPosition::progress`] moves in between.
    ///
    /// Ask again after every event.
    ///
    /// [`PagerPosition::progress`]: super::PagerPosition::progress
    pub fn next_deadline(&self) -> Option<Duration> {
        if matches!(self.life, Life::Over) {
            return None;
        }
        let variables = self.variables.iter().filter_map(|it| it.next_expiry());
        let requests = self.async_views.iter().filter_map(|it| it.retry_at);
        let checks = self.fields.iter().filter_map(Field::next_check);
        let inferences = self.fields.iter().filter_map(Field::next_inference);
        let forms = (0..self.forms.len())
            .filter_map(|it| self.verdict_at(it).or_else(|| self.next_retry(it)));
        let moments = variables
            .chain(requests)
            .chain(checks)
            .chain(inferences)
            .chain(forms)
            .chain(self.banner_timeout().filter(|_| self.is_open()))
            .map(|at| at.saturating_sub(self.clock));
        let pages = (0..self.pagers.len()).filter_map(|it| self.next_page_action(it));
        moments.chain(pages).min()
    }

    pub(super) fn banner_timeout(&self) -> Option<Duration> {
        let Presentation::Banner(banner) = &self.layout.presentation else {
            return None;
        };
        let since = self.first_displayed_at?;
        Some(since.saturating_add(seconds(banner.duration_seconds?)))
    }

    /// How long the scene takes to go off the screen. A host sends
    /// `SceneEvent::Gone` that long after `SceneEffect::Dismiss`.
    pub fn exit_duration(&self) -> Duration {
        let transition = match &self.layout.presentation {
            Presentation::Modal(it) => it.placements.resolve(&self.environment).transition,
            Presentation::Banner(it) => it.placements.resolve(&self.environment).transition,
            Presentation::Embedded(_) => return Duration::ZERO,
        };
        let stated = transition.and_then(|it| it.exit?.duration_milliseconds);
        stated.map_or(DEFAULT_EXIT, |it| {
            Duration::from_millis(it).min(LONGEST_EXIT)
        })
    }
}
