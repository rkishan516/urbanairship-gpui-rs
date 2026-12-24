//! Pages, their path, their clock and what was seen of them.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use super::SceneState;
use super::deadline::seconds;
use super::outcome::Origin;
use super::protocol::SceneEffect;
use crate::model::{
    AtBoundary, AutomatedAction, NodeId, Outcome, PagerCompletion as CompletionRule,
    PagerController, PagerEnd, PagerItem, PagerPlayback, PagerStep,
};
use crate::predicate::applies;
use crate::report::{
    Interaction, PageCount, PageSwipe, PageView, PagerCompletion, PagerContext, Report, ViewedPage,
};

#[derive(Debug, Clone)]
pub(super) struct Pager {
    /// The pager, whose place in the layout decides what its outcomes act on.
    /// The controller until the pager is found.
    pub node: NodeId,
    identifier: String,
    /// Present when the path depends on the state.
    completions: Option<Vec<CompletionRule>>,
    pub pages: Vec<PagerItem>,
    /// The pages from the first to the last one that "next" leads to. With
    /// branching, the part after `position` is a forecast.
    pub path: Vec<usize>,
    pub position: usize,
    is_completed: bool,
    pub is_paused: bool,
    /// How long the current page has been running.
    elapsed: Duration,
    /// Automated actions that ran on the current page.
    finished_actions: HashSet<usize>,
    loading_media: HashSet<NodeId>,
    view_counts: HashMap<usize, usize>,
    visits: Vec<Visit>,
    /// The current page has been reported and started.
    pub is_page_announced: bool,
}

#[derive(Debug, Clone)]
struct Visit {
    page_identifier: String,
    page_index: usize,
    from: Duration,
    until: Option<Duration>,
}

impl Visit {
    fn viewed(&self, now: Duration) -> ViewedPage {
        ViewedPage {
            page_identifier: self.page_identifier.clone(),
            page_index: self.page_index,
            display_time: self.until.unwrap_or(now).saturating_sub(self.from),
        }
    }
}

impl Pager {
    pub fn new(node: NodeId, controller: &PagerController) -> Self {
        Self {
            node,
            identifier: controller.identifier.clone(),
            completions: controller
                .branching
                .as_ref()
                .map(|it| it.completions.clone()),
            pages: Vec::new(),
            path: Vec::new(),
            position: 0,
            is_completed: false,
            is_paused: false,
            elapsed: Duration::ZERO,
            finished_actions: HashSet::new(),
            loading_media: HashSet::new(),
            view_counts: HashMap::new(),
            visits: Vec::new(),
            is_page_announced: false,
        }
    }

    pub fn set_pages(&mut self, pager: NodeId, pages: &[PagerItem]) {
        self.node = pager;
        self.pages = pages.to_vec();
        self.path = if self.completions.is_some() {
            (0..pages.len().min(1)).collect()
        } else {
            (0..pages.len()).collect()
        };
    }

    pub fn page(&self) -> Option<usize> {
        self.path.get(self.position).copied()
    }

    pub fn has_next(&self) -> bool {
        self.position + 1 < self.path.len()
    }

    pub fn has_previous(&self) -> bool {
        self.position > 0
    }

    /// Whether the user is on `page` or came past it.
    pub fn has_reached(&self, page: usize) -> bool {
        self.path
            .iter()
            .take(self.position + 1)
            .any(|it| *it == page)
    }

    fn page_count(&self) -> PageCount {
        if self.completions.is_some() {
            PageCount::Branching
        } else {
            PageCount::Known(self.pages.len())
        }
    }

    /// Whether the clock of the current page may run, once the pager shows.
    pub fn is_ready(&self) -> bool {
        self.is_page_announced && !self.is_paused && self.loading_media.is_empty()
    }

    /// Automated actions of the current page that did not run yet.
    fn waiting_actions(&self) -> impl Iterator<Item = (usize, &AutomatedAction)> {
        let actions = self
            .page()
            .map(|it| self.pages[it].automated_actions.iter());
        actions
            .into_iter()
            .flatten()
            .enumerate()
            .filter(|(position, _)| !self.finished_actions.contains(position))
    }

    /// How long the current page runs until its next action.
    pub fn next_action(&self) -> Option<Duration> {
        self.waiting_actions()
            .map(|(_, it)| seconds(it.delay).saturating_sub(self.elapsed))
            .min()
    }

    /// How far the current page has run, from 0 to 1. Stays at 0 on a page
    /// that does not end by itself.
    pub fn progress(&self) -> f64 {
        match self.page().and_then(|it| self.pages[it].duration()) {
            Some(duration) if duration > 0.0 => (self.elapsed.as_secs_f64() / duration).min(1.0),
            Some(_) => 1.0,
            None => 0.0,
        }
    }

    pub fn run_playback(&mut self, command: PagerPlayback) {
        self.is_paused = match command {
            PagerPlayback::Pause => true,
            PagerPlayback::Resume => false,
            PagerPlayback::Toggle => !self.is_paused,
        };
    }

    pub fn summary(&self, now: Duration) -> Option<Report> {
        (!self.visits.is_empty()).then(|| Report::PagerSummary {
            pager_identifier: self.identifier.clone(),
            viewed_pages: self.visits.iter().map(|it| it.viewed(now)).collect(),
        })
    }

    pub fn report_context(&self, now: Duration) -> Option<PagerContext> {
        let page = self.page()?;
        let before = self
            .visits
            .split_last()
            .map_or(&[][..], |(_, before)| before);
        Some(PagerContext {
            identifier: self.identifier.clone(),
            page_identifier: self.pages[page].identifier.clone(),
            page_index: self.position,
            completed: self.is_completed,
            count: self.view_counts.get(&page).copied().unwrap_or(0),
            page_history: before.iter().map(|it| it.viewed(now)).collect(),
        })
    }

    fn completion(&self) -> Option<Report> {
        Some(Report::PagerCompleted(PagerCompletion {
            pager_identifier: self.identifier.clone(),
            page_identifier: self.pages[self.page()?].identifier.clone(),
            page_index: self.position,
            page_count: self.page_count(),
        }))
    }
}

impl PagerItem {
    /// Seconds until the page ends by itself. `None` when it does not.
    pub fn duration(&self) -> Option<f64> {
        self.automated_actions
            .iter()
            .filter(|it| it.outcomes.iter().any(Outcome::ends_page))
            .map(|it| it.delay)
            .min_by(f64::total_cmp)
    }
}

impl SceneState {
    /// Works out the path and the completion of pagers with branching.
    pub(super) fn refresh_pagers(&mut self) -> bool {
        let mut has_changed = false;
        for index in 0..self.pagers.len() {
            let pager = &self.pagers[index];
            let Some(rules) = &pager.completions else {
                continue;
            };
            let state = self.context(pager.node);
            let mut path = pager.path.clone();
            path.truncate(pager.position + 1);
            while let Some(next) = path.last().and_then(|last| {
                let selector = pager.pages[*last]
                    .next_page
                    .iter()
                    .find(|it| applies(it.when_state_matches.as_ref(), state))?;
                pager
                    .pages
                    .iter()
                    .position(|it| it.identifier == selector.page_id)
            }) {
                if path.contains(&next) {
                    break;
                }
                path.push(next);
            }
            let outcomes: Vec<_> = rules
                .iter()
                .filter(|it| !pager.is_completed && applies(it.when_state_matches.as_ref(), state))
                .map(|it| it.outcomes.clone())
                .collect();
            if path != pager.path {
                self.pagers[index].path = path;
                has_changed = true;
            }
            // Completion counts from the first page view on.
            if !outcomes.is_empty() && self.pagers[index].is_page_announced {
                self.pagers[index].is_completed = true;
                has_changed = true;
                let origin = self.origin(self.pagers[index].node);
                if let Some(report) = self.pagers[index].completion() {
                    self.report(report, &origin);
                }
                for outcomes in outcomes {
                    self.enqueue(&outcomes, &origin);
                }
            }
        }
        has_changed
    }

    /// Reports the page that came on screen and starts it.
    pub(super) fn announce_page(&mut self, index: usize) {
        let now = self.clock;
        self.latest_pager = Some(index);
        let pager = &mut self.pagers[index];
        pager.is_page_announced = true;
        let Some(page) = pager.page() else { return };
        let completes = pager.completions.is_none()
            && !pager.is_completed
            && pager.position + 1 == pager.pages.len();
        pager.is_completed |= completes;
        let count = pager.view_counts.entry(page).or_default();
        *count += 1;
        let viewed_count = *count;
        let item = pager.pages[page].clone();
        let page_history = pager.visits.iter().map(|it| it.viewed(now)).collect();
        pager.visits.push(Visit {
            page_identifier: item.identifier.clone(),
            page_index: pager.position,
            from: now,
            until: None,
        });
        let viewed = Report::PageViewed(PageView {
            pager_identifier: pager.identifier.clone(),
            page_identifier: item.identifier.clone(),
            page_index: pager.position,
            viewed_count,
            page_count: pager.page_count(),
            completed: pager.is_completed,
            page_history,
        });
        let completion = pager.completion().filter(|_| completes);
        let origin = self.origin(self.pagers[index].node);
        self.report(viewed, &origin);
        if let Some(completion) = completion {
            self.report(completion, &origin);
        }
        self.enqueue(&item.on_display, &origin);
        self.advance_pager(index, Duration::ZERO);
    }

    /// Lets time pass on the current page and starts the actions that are due.
    pub(super) fn advance_pager(&mut self, index: usize, elapsed: Duration) {
        if !self.is_running(&self.pagers[index]) {
            return;
        }
        let pager = &mut self.pagers[index];
        pager.elapsed = pager.elapsed.saturating_add(elapsed);
        let mut due: Vec<_> = pager
            .waiting_actions()
            .filter(|(_, it)| seconds(it.delay) <= pager.elapsed)
            .map(|(position, it)| (position, it.clone()))
            .collect();
        due.sort_by(|(_, left), (_, right)| left.delay.total_cmp(&right.delay));
        let origin = self.origin(self.pagers[index].node);
        for (position, action) in due {
            self.pagers[index].finished_actions.insert(position);
            let ran = Report::PageActionRun(Interaction {
                identifier: action.identifier,
                reporting_metadata: action.reporting_metadata,
            });
            self.enqueue_report(ran, &origin);
            self.enqueue(&action.outcomes, &origin);
            if action.outcomes.iter().any(Outcome::ends_page) {
                break;
            }
        }
    }

    pub(super) fn step_pager(
        &mut self,
        direction: PagerStep,
        at_boundary: AtBoundary,
        origin: &Origin,
    ) {
        let Some(index) = origin.scope.pager else {
            return;
        };
        let pager = &self.pagers[index];
        let position = pager.position;
        match (direction, at_boundary) {
            (PagerStep::Next, _) if pager.has_next() => self.go_to(index, position + 1),
            (PagerStep::Previous, _) if pager.has_previous() => self.go_to(index, position - 1),
            (_, AtBoundary::Ignore) => {}
            (_, AtBoundary::Dismiss) => self.dismiss(origin.resolution(), false),
            (PagerStep::Next, AtBoundary::Wrap) => self.jump_pager(index, PagerEnd::Start),
            (PagerStep::Previous, AtBoundary::Wrap) => self.jump_pager(index, PagerEnd::End),
        }
    }

    pub(super) fn jump_pager(&mut self, index: usize, end: PagerEnd) {
        let position = match end {
            PagerEnd::Start => 0,
            PagerEnd::End => self.pagers[index].path.len().saturating_sub(1),
        };
        self.go_to(index, position);
    }

    fn go_to(&mut self, index: usize, position: usize) {
        let now = self.clock;
        let pager = &mut self.pagers[index];
        if pager.position == position || position >= pager.path.len() {
            return;
        }
        if let Some(visit) = pager.visits.last_mut() {
            visit.until.get_or_insert(now);
        }
        pager.position = position;
        pager.elapsed = Duration::ZERO;
        pager.finished_actions.clear();
        pager.loading_media.clear();
        pager.is_page_announced = false;
        self.effects.push(SceneEffect::ClearFocus);
    }

    /// Moves by one page because the user swiped.
    pub(super) fn turn_page(&mut self, index: usize, direction: PagerStep) {
        let pager = &self.pagers[index];
        let from = pager.position;
        let to = match direction {
            PagerStep::Next if pager.has_next() => from + 1,
            PagerStep::Previous if pager.has_previous() => from - 1,
            _ => return,
        };
        let identifier = |position: usize| pager.pages[pager.path[position]].identifier.clone();
        let report = Report::PageSwiped(PageSwipe {
            pager_identifier: pager.identifier.clone(),
            from_page_identifier: identifier(from),
            from_page_index: from,
            to_page_identifier: identifier(to),
            to_page_index: to,
        });
        let origin = self.origin(self.pagers[index].node);
        self.report(report, &origin);
        self.go_to(index, to);
    }

    pub(super) fn set_media_ready(&mut self, media: NodeId, is_ready: bool) {
        let scope = self.origin(media).scope;
        let Some(index) = scope.pager else { return };
        let pager = &mut self.pagers[index];
        if is_ready {
            pager.loading_media.remove(&media);
        } else if scope.page.is_some() && scope.page == pager.page() {
            pager.loading_media.insert(media);
        }
    }

    pub(super) fn run_page_accessibility_action(&mut self, pager: NodeId, action: usize) {
        let Some(index) = self.origin(pager).scope.pager else {
            return;
        };
        let pager = &self.pagers[index];
        let outcomes = pager
            .page()
            .and_then(|it| pager.pages[it].accessibility_actions.get(action))
            .map(|it| it.outcomes.clone());
        if let Some(outcomes) = outcomes {
            self.enqueue(&outcomes, &self.origin(self.pagers[index].node));
        }
    }
}
