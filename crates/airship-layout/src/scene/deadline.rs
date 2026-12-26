//! When time alone changes the scene next.

use std::time::Duration;

use super::field::Field;
use super::pager::Pager;
use super::{Life, SceneState};
use crate::model::Presentation;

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
        let pages = self
            .pagers
            .iter()
            .filter(|it| self.is_running(it))
            .filter_map(Pager::next_action);
        moments.chain(pages).min()
    }

    pub(super) fn banner_timeout(&self) -> Option<Duration> {
        let Presentation::Banner(banner) = &self.layout.presentation else {
            return None;
        };
        let since = self.first_displayed_at?;
        Some(since.saturating_add(seconds(banner.duration_seconds?)))
    }

    /// How long the scene takes to go off the screen, if its layout says so.
    pub(super) fn stated_exit(&self) -> Option<Duration> {
        let transition = match &self.layout.presentation {
            Presentation::Modal(it) => it.placements.resolve(&self.environment).transition,
            Presentation::Banner(it) => it.placements.resolve(&self.environment).transition,
            Presentation::Embedded(_) => return None,
        };
        let exit = transition?.exit?.duration_milliseconds?;
        Some(Duration::from_millis(exit))
    }

    /// Whether time passes on the current page.
    pub(super) fn is_running(&self, pager: &Pager) -> bool {
        pager.is_ready() && self.is_shown(pager.node)
    }
}
