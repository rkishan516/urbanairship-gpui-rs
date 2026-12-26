//! Pages, their path, their clock and what was seen of them. How branches make
//! a path follows the Airship Android SDK (Apache-2.0).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::time::Duration;

use serde_json::Value;

use super::SceneState;
use super::deadline::seconds;
use super::outcome::{Origin, Step, Work};
use super::protocol::SceneEffect;
use super::tree::Scope;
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
    /// Where its controller is, with the page of the pager around it.
    pub outer: Scope,
    identifier: String,
    /// Present when the path depends on the state.
    completions: Option<Vec<CompletionRule>>,
    pub pages: Vec<PagerItem>,
    /// The pages from the first to the last one that "next" leads to, each at
    /// most once. With branching, the part after `position` is a forecast.
    pub path: Vec<usize>,
    pub position: usize,
    /// The pages that the Web SDK has built and not taken away since.
    built: HashSet<usize>,
    /// The pages that the user came past, in order, up to the current one. A
    /// page that branches lead back to is in here again.
    visited: Vec<usize>,
    is_completed: bool,
    pub is_paused: bool,
    /// How long the current page has been running.
    elapsed: Duration,
    /// Automated actions that ran on the current page.
    finished_actions: HashSet<usize>,
    /// With the page that each is on.
    loading_media: HashSet<(usize, NodeId)>,
    view_counts: HashMap<usize, usize>,
    visits: Vec<Visit>,
    /// The current page has been reported and started. While a turn is open,
    /// this is about the page where it began.
    is_page_announced: bool,
    /// The pager was switched off since then, so its page starts anew when it
    /// is back.
    is_put_away: bool,
    turn: Option<Turn>,
}

/// Steps that follow each other at once are one turn. The Web SDK looks at the
/// page only after all of them, so nobody saw the pages in between.
#[derive(Debug, Clone)]
struct Turn {
    /// The way to the page where it began, and the position of that page.
    visited: Vec<usize>,
    position: usize,
    /// It came to the last page, also when it went on from there.
    has_met_end: bool,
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
    pub fn new(node: NodeId, controller: &PagerController, outer: Scope) -> Self {
        Self {
            node,
            outer,
            identifier: controller.identifier.clone(),
            completions: controller
                .branching
                .as_ref()
                .map(|it| it.completions.clone()),
            pages: Vec::new(),
            path: Vec::new(),
            position: 0,
            built: HashSet::new(),
            visited: Vec::new(),
            is_completed: false,
            is_paused: false,
            elapsed: Duration::ZERO,
            finished_actions: HashSet::new(),
            loading_media: HashSet::new(),
            view_counts: HashMap::new(),
            visits: Vec::new(),
            is_page_announced: false,
            is_put_away: false,
            turn: None,
        }
    }

    /// Takes the pages of a pager and starts from the first. Content that
    /// arrives late can bring other pages than its placeholder had.
    pub fn set_pages(&mut self, pager: NodeId, pages: &[PagerItem], now: Duration) {
        self.end_visit(now);
        self.turn = None;
        self.node = pager;
        self.pages = pages.to_vec();
        self.path = if self.completions.is_some() {
            (0..pages.len().min(1)).collect()
        } else {
            (0..pages.len()).collect()
        };
        self.position = 0;
        self.built.clear();
        self.visited = (0..pages.len().min(1)).collect();
        self.is_completed = false;
        self.loading_media.clear();
        self.view_counts.clear();
    }

    /// Stops everything that runs on the current page.
    fn end_visit(&mut self, now: Duration) {
        if let Some(visit) = self.visits.last_mut() {
            visit.until.get_or_insert(now);
        }
        self.elapsed = Duration::ZERO;
        self.finished_actions.clear();
        self.is_page_announced = false;
        self.is_put_away = false;
    }

    pub fn page(&self) -> Option<usize> {
        self.visited.last().copied()
    }

    /// What decides where its commands lead.
    pub fn place(&self) -> impl Hash + '_ {
        (self.page(), &self.path, self.is_completed)
    }

    /// The page that a step leads to.
    fn beside(&self, direction: PagerStep) -> Option<usize> {
        let position = match direction {
            PagerStep::Next => self.position + 1,
            PagerStep::Previous => self.position.checked_sub(1)?,
        };
        self.path.get(position).copied()
    }

    pub fn has_next(&self) -> bool {
        self.beside(PagerStep::Next).is_some()
    }

    pub fn has_previous(&self) -> bool {
        self.beside(PagerStep::Previous).is_some()
    }

    /// Whether the user is on `page` or came past it. Without branching these are all pages up to
    /// this one, also those that a jump went over.
    pub fn has_reached(&self, page: usize) -> bool {
        if self.completions.is_some() {
            self.visited.contains(&page)
        } else {
            page <= self.position
        }
    }

    /// The way that led to the current page, without the rounds it made.
    fn way_here(&self) -> Vec<usize> {
        let mut way = Vec::new();
        for page in &self.visited {
            if let Some(round) = way.iter().position(|it| it == page) {
                way.truncate(round);
            }
            way.push(*page);
        }
        way.pop();
        way
    }

    /// The current page and those that branches lead to from it, up to the
    /// first that would come twice.
    fn way_on(&self, state: &Value) -> Vec<usize> {
        let mut way = Vec::new();
        let mut next = self.page();
        while let Some(page) = next.filter(|it| !way.contains(it)) {
            way.push(page);
            next = self.pages[page]
                .next_page
                .iter()
                .find(|it| applies(it.when_state_matches.as_ref(), state))
                .and_then(|it| {
                    self.pages
                        .iter()
                        .position(|page| page.identifier == it.page_id)
                });
        }
        way
    }

    /// Where a turn ends, the Web SDK builds the page, the one before it and the one after it. It
    /// keeps them until they are off the path.
    fn build_pages(&mut self) {
        let Self { path, built, .. } = self;
        built.retain(|page| path.contains(page));
        let before = self.position.saturating_sub(1);
        built.extend(path.iter().take(self.position + 2).skip(before));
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
        let is_loading = |page| self.loading_media.iter().any(|(it, _)| *it == page);
        self.is_page_announced && !self.is_paused && !self.page().is_some_and(is_loading)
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
        let turn = self.turn.as_ref().filter(|_| self.is_page_announced);
        let (page, page_index) = match turn {
            Some(turn) => (*turn.visited.last()?, turn.position),
            None => (self.page()?, self.position),
        };
        let before = self
            .visits
            .split_last()
            .map_or(&[][..], |(_, before)| before);
        Some(PagerContext {
            identifier: self.identifier.clone(),
            page_identifier: self.pages[page].identifier.clone(),
            page_index,
            completed: self.is_completed,
            count: self.view_counts.get(&page).copied().unwrap_or(0),
            page_history: before.iter().map(|it| it.viewed(now)).collect(),
        })
    }

    fn is_at_end(&self) -> bool {
        self.position + 1 == self.pages.len()
    }

    /// Completes a pager without branching once its last page was met.
    fn complete_at_end(&mut self, has_met_end: bool) -> Option<Report> {
        if self.completions.is_some() || self.is_completed || !has_met_end {
            return None;
        }
        self.is_completed = true;
        self.completion()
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

fn is_step(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::PagerStep { .. } | Outcome::PagerJump { .. }
    )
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
            let ahead = pager.way_on(state);
            let mut path = pager.way_here();
            path.retain(|it| !ahead.contains(it));
            let position = path.len();
            path.extend(ahead);
            let outcomes: Vec<_> = rules
                .iter()
                .filter(|it| !pager.is_completed && applies(it.when_state_matches.as_ref(), state))
                .map(|it| it.outcomes.clone())
                .collect();
            if path != pager.path || position != pager.position {
                self.pagers[index].path = path;
                self.pagers[index].position = position;
                has_changed = true;
            }
            // Completion counts from the first page view on, and names the page
            // where a turn ends.
            let pager = &self.pagers[index];
            let is_at_rest = pager.is_page_announced && pager.turn.is_none();
            if !outcomes.is_empty() && is_at_rest && !self.has_ahead(index, is_step) {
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

    /// Keeps track of the pages that are built. A pager that is switched off has none.
    pub(super) fn refresh_built_pages(&mut self) {
        for index in 0..self.pagers.len() {
            if self.is_built(self.pagers[index].node) {
                self.pagers[index].build_pages();
            } else {
                self.pagers[index].built.clear();
            }
        }
    }

    /// Whether the Web SDK has built `page` of the pager `node`, counted into `Pager::items`.
    pub(crate) fn has_built_page(&self, node: NodeId, page: usize) -> bool {
        let pager = self.nodes.get(&node).and_then(|it| it.scope.pager);
        pager.is_none_or(|it| self.pagers[it].built.contains(&page))
    }

    /// Ends the turn of a pager once its commands have run, and announces a page
    /// that is new on screen. A pager that is switched off does so when it is
    /// back.
    pub(super) fn refresh_page(&mut self, index: usize) -> bool {
        if !self.is_built(self.pagers[index].node) {
            let is_at_rest = self.queue.is_empty();
            let pager = &mut self.pagers[index];
            pager.is_put_away |= is_at_rest && pager.is_page_announced;
            return false;
        }
        let mut has_met_end = false;
        if self.pagers[index].turn.is_some() {
            // A change of the state can switch the pager off.
            let is_change = |it: &Outcome| matches!(it, Outcome::StateAction { .. });
            if self.has_ahead(index, |it| is_step(it) || is_change(it)) {
                return false;
            }
            let now = self.clock;
            let pager = &mut self.pagers[index];
            if let Some(turn) = pager.turn.take() {
                has_met_end = turn.has_met_end;
                if turn.visited.last() != pager.visited.last() {
                    pager.end_visit(now);
                } else if pager.is_page_announced && !pager.is_put_away {
                    let completion = pager.complete_at_end(has_met_end);
                    let origin = self.origin(self.pagers[index].node);
                    if let Some(completion) = completion {
                        self.report(completion, &origin);
                    }
                    return true;
                }
            }
        }
        if self.pagers[index].is_put_away {
            self.pagers[index].end_visit(self.clock);
        }
        let pager = &self.pagers[index];
        if pager.is_page_announced || !self.is_shown(pager.node) {
            return false;
        }
        self.announce_page(index, has_met_end);
        true
    }

    /// Whether such an outcome of something in this pager waits to be run.
    fn has_ahead(&self, pager: usize, is_such: impl Fn(&Outcome) -> bool) -> bool {
        self.queue.iter().any(|it| {
            matches!(&it.step, Step::Run(outcome) if is_such(outcome))
                && it.origin.scope.pager == Some(pager)
        })
    }

    /// Reports the page that came on screen.
    fn announce_page(&mut self, index: usize, has_met_end: bool) {
        let now = self.clock;
        self.latest_pager = Some(index);
        let pager = &mut self.pagers[index];
        pager.is_page_announced = true;
        let Some(page) = pager.page() else { return };
        let completion = pager.complete_at_end(has_met_end || pager.is_at_end());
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
        let view = PageView {
            pager_identifier: pager.identifier.clone(),
            page_identifier: item.identifier.clone(),
            page_index: pager.position,
            viewed_count,
            page_count: pager.page_count(),
            completed: pager.is_completed,
            page_history,
        };
        let is_undecided = pager.completions.is_some() && !pager.is_completed;
        let origin = self.origin(self.pagers[index].node);
        if is_undecided {
            self.enqueue(&item.on_display, &origin);
            let pager = index;
            self.queue.push_back(Work {
                step: Step::ViewPage { pager, view },
                origin,
            });
        } else {
            if let Some(completion) = completion {
                self.report(completion, &origin);
                self.completing_views.push((view, origin.clone()));
            } else {
                self.report(Report::PageViewed(view), &origin);
            }
            self.enqueue(&item.on_display, &origin);
        }
    }

    /// Starts the actions without a delay of the pages that are still there
    /// once the scene is at rest. A page that was left at once runs none.
    pub(super) fn start_pages(&mut self) {
        for index in 0..self.pagers.len() {
            self.advance_pager(index, Duration::ZERO);
        }
    }

    /// Whether `start_pages` has something to start.
    pub(super) fn has_page_to_start(&self) -> bool {
        self.pagers
            .iter()
            .any(|it| self.is_running(it) && it.next_action() == Some(Duration::ZERO))
    }

    /// Reports the view of a page whose own actions have run.
    pub(super) fn report_page_view(&mut self, pager: usize, mut view: PageView, origin: Origin) {
        view.completed = self.pagers[pager].is_completed;
        if view.completed {
            self.completing_views.push((view, origin));
        } else {
            self.report(Report::PageViewed(view), &origin);
        }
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
        match at_boundary {
            _ if self.pagers[index].beside(direction).is_some() => self.step(index, direction),
            // The web SDK looks at the boundary only on the way on.
            _ if direction == PagerStep::Previous => {}
            AtBoundary::Ignore => {}
            AtBoundary::Dismiss => {
                // The scene closes from the page where the turn began.
                let pager = &mut self.pagers[index];
                if let Some(turn) = pager.turn.take() {
                    pager.visited = turn.visited;
                    pager.position = turn.position;
                }
                self.dismiss(origin.resolution(), false);
            }
            AtBoundary::Wrap => self.jump_pager(index, PagerEnd::Start),
        }
    }

    pub(super) fn jump_pager(&mut self, index: usize, end: PagerEnd) {
        let pager = &self.pagers[index];
        let mut visited = pager.visited.clone();
        match end {
            PagerEnd::Start => visited.truncate(1),
            PagerEnd::End => visited.extend(pager.path.last()),
        }
        self.go_to(index, visited);
    }

    fn step(&mut self, index: usize, direction: PagerStep) {
        let pager = &self.pagers[index];
        let Some(page) = pager.beside(direction) else {
            return;
        };
        let mut visited = pager.visited.clone();
        if direction == PagerStep::Previous {
            visited.pop();
            let before = visited.iter().rposition(|it| *it == page);
            visited.truncate(before.unwrap_or(visited.len()));
        }
        visited.push(page);
        self.go_to(index, visited);
    }

    /// Shows the last of the pages that the user has then come past.
    fn go_to(&mut self, index: usize, visited: Vec<usize>) {
        let pager = &mut self.pagers[index];
        let page = visited.last();
        if pager.visited.last() == page {
            return;
        }
        // With branching the path follows once the scene settles.
        let position = pager.path.iter().position(|it| Some(it) == page);
        let from = std::mem::replace(&mut pager.position, position.unwrap_or(0));
        let way = std::mem::replace(&mut pager.visited, visited);
        let is_at_end = pager.is_at_end();
        let turn = pager.turn.get_or_insert(Turn {
            visited: way,
            position: from,
            has_met_end: false,
        });
        turn.has_met_end |= is_at_end;
        self.effects.push(SceneEffect::ClearFocus);
    }

    /// Moves by one page because the user swiped.
    pub(super) fn turn_page(&mut self, index: usize, direction: PagerStep) {
        let pager = &self.pagers[index];
        let (Some(from), Some(to)) = (pager.page(), pager.beside(direction)) else {
            return;
        };
        let report = Report::PageSwiped(PageSwipe {
            pager_identifier: pager.identifier.clone(),
            from_page_identifier: pager.pages[from].identifier.clone(),
            from_page_index: pager.position,
            to_page_identifier: pager.pages[to].identifier.clone(),
            to_page_index: match direction {
                PagerStep::Next => pager.position + 1,
                PagerStep::Previous => pager.position - 1,
            },
        });
        let origin = self.origin(self.pagers[index].node);
        self.report(report, &origin);
        self.step(index, direction);
    }

    pub(super) fn set_media_ready(&mut self, media: NodeId, is_ready: bool) {
        let scope = self.origin(media).scope;
        let (Some(index), Some(page)) = (scope.pager, scope.page) else {
            return;
        };
        let loading = &mut self.pagers[index].loading_media;
        if is_ready {
            loading.remove(&(page, media));
        } else {
            loading.insert((page, media));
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
