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
use crate::name;
use crate::predicate::applies;
use crate::report::{
    Interaction, PageCount, PageSwipe, PageView, PagerCompletion, PagerContext, Report, ViewedPage,
};

/// What the pagers of one identifier have in common, like the Web SDK. Those
/// without an identifier are such pagers too.
#[derive(Debug, Clone)]
pub(super) struct PagerState {
    /// Nothing is reported about pagers without one.
    identifier: String,
    /// The pages from the first to the last one that "next" leads to, each at
    /// most once. With branching, the part after `position` is a forecast.
    pub path: Vec<usize>,
    pub position: usize,
    /// The pages that the user came past, in order, up to the current one. A
    /// page that branches lead back to is in here again.
    visited: Vec<usize>,
    is_completed: bool,
    pub is_paused: bool,
    /// How long the current page has been running.
    elapsed: Duration,
    /// Automated actions that ran on the current page.
    finished_actions: HashSet<usize>,
    /// By the identifier of the page.
    view_counts: HashMap<String, usize>,
    visits: Vec<Visit>,
    turn: Option<Turn>,
    /// Whether the last turn came to the last page of the path or left it.
    has_changed_end: bool,
    /// The pagers that are switched on, in the order of the layout with an inner one before the one
    /// around it.
    members: Vec<usize>,
    /// The pager whose pages decide where the path leads: the last member.
    /// When all are switched off, the one that was it before.
    ruler: usize,
    /// The pager whose page came on screen last. Only its automated actions run.
    running: Option<usize>,
    last_view: Option<LastView>,
    /// The pager is to be completed at the next page that has an identifier.
    owes_completion: bool,
}

#[derive(Debug, Clone)]
struct LastView {
    page_identifier: String,
    page_index: usize,
}

#[derive(Debug, Clone)]
pub(super) struct Pager {
    /// The pager, whose place in the layout decides what its outcomes act on.
    /// The controller until the pager is found.
    pub node: NodeId,
    /// Where its controller is, with the page of the pager around it.
    pub outer: Scope,
    /// Position in `SceneState::pager_states`.
    pub state: usize,
    /// Present when the path depends on the state.
    completions: Option<Vec<CompletionRule>>,
    pub pages: Vec<PagerItem>,
    /// The pages that the Web SDK has built and not taken away since.
    built: HashSet<usize>,
    /// The triggers have met it. Only the first time that it is built are its pages late.
    is_known: bool,
    /// With the page that each is on.
    loading_media: HashSet<(usize, NodeId)>,
    /// The current page has been reported and started. While a turn is open,
    /// this is about the page where it began.
    is_page_announced: bool,
    /// The page of this pager that was reported last.
    viewed: Option<usize>,
    /// It went on from there to a page without an identifier, or a longer pager of the same
    /// identifier to one that this pager does not have.
    is_past_its_view: bool,
    /// Its current page was reported as it came on screen.
    is_view_new: bool,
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

impl PagerState {
    pub fn new(identifier: String, ruler: usize) -> Self {
        Self {
            identifier,
            path: Vec::new(),
            position: 0,
            visited: Vec::new(),
            is_completed: false,
            is_paused: false,
            elapsed: Duration::ZERO,
            finished_actions: HashSet::new(),
            view_counts: HashMap::new(),
            visits: Vec::new(),
            turn: None,
            has_changed_end: true,
            members: Vec::new(),
            ruler,
            running: None,
            last_view: None,
            owes_completion: false,
        }
    }

    pub fn is_of(&self, identifier: &str) -> bool {
        self.identifier == identifier
    }

    fn is_named(&self) -> bool {
        name::is_given(&self.identifier)
    }

    /// Back to the first page, as if nothing had been seen. The history stays.
    fn start_over(&mut self, now: Duration) {
        self.end_visit(now);
        self.restart_clock();
        self.owes_completion = false;
        self.turn = None;
        self.position = 0;
        self.path.clear();
        self.visited.clear();
        self.is_completed = false;
        self.view_counts.clear();
    }

    fn end_visit(&mut self, now: Duration) {
        if let Some(visit) = self.visits.last_mut() {
            visit.until.get_or_insert(now);
        }
    }

    /// Stops everything that runs on the current page.
    fn restart_clock(&mut self) {
        self.elapsed = Duration::ZERO;
        self.finished_actions.clear();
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

    pub fn run_playback(&mut self, command: PagerPlayback) {
        self.is_paused = match command {
            PagerPlayback::Pause => true,
            PagerPlayback::Resume => false,
            PagerPlayback::Toggle => !self.is_paused,
        };
    }

    pub fn summary(&self, now: Duration) -> Option<Report> {
        (self.is_named() && !self.visits.is_empty()).then(|| Report::PagerSummary {
            pager_identifier: self.identifier.clone(),
            viewed_pages: self.visits.iter().map(|it| it.viewed(now)).collect(),
        })
    }

    pub fn report_context(&self, now: Duration) -> Option<PagerContext> {
        let is_told = name::is_told_in_contexts(&self.identifier);
        let page = self.last_view.as_ref().filter(|_| is_told)?;
        let count = self.view_counts.get(&page.page_identifier);
        Some(PagerContext {
            identifier: self.identifier.clone(),
            page_identifier: page.page_identifier.clone(),
            page_index: page.page_index,
            completed: self.is_completed,
            count: count.copied().unwrap_or(0),
            page_history: self.history(now),
        })
    }

    /// The pages that were seen before the last one.
    pub fn history(&self, now: Duration) -> Vec<ViewedPage> {
        let before = self.visits.split_last().map(|(_, before)| before);
        let before = before.unwrap_or_default().iter();
        before.map(|it| it.viewed(now)).collect()
    }

    fn is_at_end(&self) -> bool {
        self.position + 1 == self.path.len()
    }

    /// Completes a pager without branching once its last page was met.
    fn complete_at_end(&mut self, pager: &Pager, has_met_end: bool) -> Option<Report> {
        if pager.completions.is_some() || self.is_completed || !has_met_end {
            return None;
        }
        self.is_completed = true;
        self.completion(pager)
    }

    /// Reports the completion on the page of `pager`.
    fn completion(&self, pager: &Pager) -> Option<Report> {
        let page = pager.pages.get(self.page()?)?;
        self.is_named().then(|| {
            Report::PagerCompleted(PagerCompletion {
                pager_identifier: self.identifier.clone(),
                page_identifier: page.identifier.clone(),
                page_index: self.position,
                page_count: pager.page_count(),
            })
        })
    }
}

impl Pager {
    pub fn new(node: NodeId, controller: &PagerController, outer: Scope, state: usize) -> Self {
        Self {
            node,
            outer,
            state,
            completions: controller
                .branching
                .as_ref()
                .map(|it| it.completions.clone()),
            pages: Vec::new(),
            built: HashSet::new(),
            is_known: false,
            loading_media: HashSet::new(),
            is_page_announced: false,
            viewed: None,
            is_past_its_view: false,
            is_view_new: false,
        }
    }

    /// Its page starts anew when it comes on screen again.
    fn put_away(&mut self) {
        self.built.clear();
        self.is_page_announced = false;
        self.viewed = None;
        self.is_past_its_view = false;
    }

    /// Where a turn ends, the Web SDK builds the page, the one before it and the one after it. It
    /// keeps them until they are off the path.
    fn build_pages(&mut self, state: &PagerState) {
        self.built.retain(|page| state.path.contains(page));
        let before = state.position.saturating_sub(1);
        self.built
            .extend(state.path.iter().take(state.position + 2).skip(before));
    }

    /// `page` and those that branches lead to from it, up to the first that
    /// would come twice.
    fn way_on(&self, page: Option<usize>, state: &Value) -> Vec<usize> {
        let mut way = Vec::new();
        let mut next = page;
        while let Some(page) = next.filter(|it| !way.contains(it)) {
            way.push(page);
            let branches = self.pages.get(page).map(|it| it.next_page.iter());
            next = branches
                .into_iter()
                .flatten()
                .find(|it| applies(it.when_state_matches.as_ref(), state))
                .and_then(|it| self.pages.iter().position(|page| it.leads_to(page)));
        }
        way
    }

    fn page_count(&self) -> PageCount {
        if self.completions.is_some() {
            PageCount::Branching
        } else {
            PageCount::Known(self.pages.len())
        }
    }

    /// Whether the page has an identifier, or is none of this pager.
    fn has_name(&self, page: usize) -> bool {
        let page = self.pages.get(page);
        page.is_none_or(|it| name::is_given(&it.identifier))
    }

    /// Seconds until a page ends by itself.
    pub fn duration(&self, page: usize) -> Option<f64> {
        self.pages.get(page)?.duration()
    }
}

/// How a turn stands that the pagers of one state may be in.
#[derive(Clone, Copy)]
enum TurnEnd {
    Waits,
    /// It led back to the page where it began.
    StaysHere,
    Arrived {
        has_met_end: bool,
    },
}

fn is_step(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::PagerStep { .. } | Outcome::PagerJump { .. }
    )
}

fn is_page_action(work: &Work) -> bool {
    matches!(work.step, Step::Report(Report::PageActionRun(_)))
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
    pub(super) fn add_pager(
        &mut self,
        node: NodeId,
        controller: &PagerController,
        outer: Scope,
    ) -> usize {
        let index = self.pagers.len();
        let identifier = &controller.identifier;
        let known = self.pager_states.iter().position(|it| it.is_of(identifier));
        let state = known.unwrap_or_else(|| {
            self.pager_states
                .push(PagerState::new(identifier.clone(), index));
            self.pager_states.len() - 1
        });
        self.pagers.push(Pager::new(node, controller, outer, state));
        index
    }

    /// Takes the pages of a pager and starts from the first. Content that
    /// arrives late can bring other pages than its placeholder had.
    pub(super) fn set_pages(&mut self, index: usize, node: NodeId, pages: &[PagerItem]) {
        let state = self.pagers[index].state;
        let is_alone = self.pagers.iter().filter(|it| it.state == state).count() == 1;
        let pager = &mut self.pagers[index];
        pager.node = node;
        pager.pages = pages.to_vec();
        pager.loading_media.clear();
        pager.put_away();
        if is_alone {
            self.pager_states[state].start_over(self.clock);
        }
    }

    pub(super) fn state_of_pager(&self, pager: usize) -> &PagerState {
        &self.pager_states[self.pagers[pager].state]
    }

    pub(super) fn state_of_pager_mut(&mut self, pager: usize) -> &mut PagerState {
        &mut self.pager_states[self.pagers[pager].state]
    }

    /// Whether the user is on `page` or came past it. Without branching these
    /// are all pages up to this one, also those that a jump went over.
    pub(super) fn has_reached_page(&self, pager: usize, page: usize) -> bool {
        let state = self.state_of_pager(pager);
        if self.pagers[pager].completions.is_some() {
            state.visited.contains(&page)
        } else {
            page <= state.position
        }
    }

    /// The pages of `pager` and of those around it.
    pub(super) fn pages_around(&self, pager: Option<usize>) -> Vec<Option<usize>> {
        std::iter::successors(pager, |it| self.pagers[*it].outer.pager)
            .map(|it| self.state_of_pager(it).page())
            .collect()
    }

    pub(super) fn is_turning(&self) -> bool {
        self.pager_states.iter().any(|it| it.turn.is_some())
    }

    /// How far the current page of a pager has run, from 0 to 1. Stays at 0 on
    /// a page that does not end by itself.
    pub(super) fn page_progress(&self, pager: usize) -> f64 {
        let state = self.state_of_pager(pager);
        let duration = state.page().and_then(|it| self.pagers[pager].duration(it));
        match duration {
            Some(duration) if duration > 0.0 => (state.elapsed.as_secs_f64() / duration).min(1.0),
            Some(_) => 1.0,
            None => 0.0,
        }
    }

    /// Whether time passes on the current page of a pager.
    fn is_running(&self, index: usize) -> bool {
        let pager = &self.pagers[index];
        let state = self.state_of_pager(index);
        let is_loading = |page| pager.loading_media.iter().any(|(it, _)| *it == page);
        pager.is_page_announced
            && state.running == Some(index)
            && !state.is_paused
            && !state.page().is_some_and(is_loading)
            && self.is_shown(pager.node)
    }

    /// Automated actions of the current page that did not run yet. The Web SDK runs those of the
    /// first page, and else only those of a page that it reports.
    fn waiting_actions(&self, pager: usize) -> impl Iterator<Item = (usize, &AutomatedAction)> {
        let state = self.state_of_pager(pager);
        let is_reported = state.is_named() && self.pagers[pager].is_view_new;
        let page = state.page().filter(|it| is_reported || *it == 0);
        let page = page.and_then(|it| self.pagers[pager].pages.get(it));
        page.into_iter()
            .flat_map(|it| it.automated_actions.iter().enumerate())
            .filter(|(position, _)| !state.finished_actions.contains(position))
    }

    /// How long the page of a pager runs until its next action. `None` when it
    /// does not run.
    pub(super) fn next_page_action(&self, pager: usize) -> Option<Duration> {
        if !self.is_running(pager) {
            return None;
        }
        let elapsed = self.state_of_pager(pager).elapsed;
        self.waiting_actions(pager)
            .map(|(_, it)| seconds(it.delay).saturating_sub(elapsed))
            .min()
    }

    /// Finds out which pagers are switched on. One that comes back ends the pause
    /// of its identifier.
    pub(super) fn refresh_registrations(&mut self) -> bool {
        let mut has_changed = false;
        let is_at_rest = self.queue.is_empty();
        if self.first_displayed_at.is_none() {
            self.first_pager = None;
        }
        if self.first_pager.is_none() {
            let mut pagers = self.pagers.iter();
            let first = pagers.find(|it| !it.pages.is_empty() && self.is_built(it.node));
            self.first_pager = first.map(|it| it.state);
        }
        for index in 0..self.pager_states.len() {
            let mut members = std::mem::take(&mut self.pager_states[index].members);
            members.retain(|it| {
                let is_member = !is_at_rest || self.is_built(self.pagers[*it].node);
                if !is_member {
                    self.pagers[*it].put_away();
                }
                is_member
            });
            let mut has_new = false;
            for pager in &self.pager_order {
                let it = &self.pagers[*pager];
                let is_new = it.state == index && !members.contains(pager);
                if is_new && !it.pages.is_empty() && self.is_built(it.node) {
                    members.push(*pager);
                    has_new = true;
                }
            }
            members.sort_by_key(|it| self.pager_order.iter().position(|pager| pager == it));
            let state = &mut self.pager_states[index];
            has_changed |= has_new && std::mem::take(&mut state.is_paused);
            state.ruler = members.last().copied().unwrap_or(state.ruler);
            state.members = members;
            let ruler = &self.pagers[state.ruler];
            if state.visited.is_empty() && !ruler.pages.is_empty() {
                state.visited.push(0);
                state.path = vec![0];
            }
            if ruler.completions.is_none() {
                state.path = (0..ruler.pages.len()).collect();
            }
        }
        has_changed
    }

    /// Works out the path and the completion of pagers with branching.
    pub(super) fn refresh_pagers(&mut self) -> bool {
        let mut has_changed = false;
        for index in 0..self.pager_states.len() {
            let pager_state = &self.pager_states[index];
            let pager = &self.pagers[pager_state.ruler];
            let Some(rules) = &pager.completions else {
                continue;
            };
            let state = self.context(pager.node);
            let ahead = pager.way_on(pager_state.page(), state);
            let mut path = pager_state.way_here();
            path.retain(|it| !ahead.contains(it));
            let position = path.len();
            path.extend(ahead);
            let is_completed = pager_state.is_completed;
            let outcomes: Vec<_> = rules
                .iter()
                .filter(|it| !is_completed && applies(it.when_state_matches.as_ref(), state))
                .map(|it| it.outcomes.clone())
                .collect();
            // Completion counts from the first page view on, and names the page
            // where a turn ends.
            let is_named = pager_state.page().is_some_and(|it| pager.has_name(it));
            let is_at_rest = pager.is_page_announced && is_named && pager_state.turn.is_none();
            let origin = self.origin(pager.node);
            let pager_state = &mut self.pager_states[index];
            if path != pager_state.path || position != pager_state.position {
                pager_state.path = path;
                pager_state.position = position;
                has_changed = true;
            }
            if !outcomes.is_empty() && is_at_rest && !self.has_ahead(index, is_step) {
                has_changed = true;
                let pager_state = &mut self.pager_states[index];
                pager_state.is_completed = true;
                if let Some(report) = pager_state.completion(&self.pagers[pager_state.ruler]) {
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
            let is_on = self.is_built(self.pagers[index].node);
            let pager = &mut self.pagers[index];
            if is_on {
                pager.build_pages(&self.pager_states[pager.state]);
            } else {
                pager.built.clear();
            }
        }
    }

    /// How many pagers are around the view that the triggers have not met. The Web SDK builds the
    /// pages of a new one a step after what is around it.
    pub(super) fn new_pagers_around(&self, node: NodeId) -> usize {
        let around = self.with_parents(node).skip(1);
        around
            .filter(|view| {
                let mut pagers = self.pagers.iter();
                pagers.any(|it| it.node == view.id && !it.is_known)
            })
            .count()
    }

    /// Lets the triggers meet the pages of the new pagers that are in no other new one. Returns
    /// whether there were any.
    pub(super) fn meet_pagers(&mut self) -> bool {
        let is_known: Vec<bool> = self
            .pagers
            .iter()
            .map(|it| {
                let is_met = self.has_built(it.node, false) && self.new_pagers_around(it.node) == 0;
                it.is_known || is_met
            })
            .collect();
        let mut has_met = false;
        for (pager, is_known) in self.pagers.iter_mut().zip(is_known) {
            has_met |= is_known && !pager.is_known;
            pager.is_known = is_known;
        }
        has_met
    }

    /// Whether the Web SDK has built `page` of the pager `node`, counted into `Pager::items`.
    pub(crate) fn has_built_page(&self, node: NodeId, page: usize) -> bool {
        let pager = self.nodes.get(&node).and_then(|it| it.scope.pager);
        pager.is_none_or(|it| self.pagers[it].built.contains(&page))
    }

    /// Ends the turns whose commands have run, and announces the pages that are
    /// new on screen. Pagers that are switched off do so when they are back.
    pub(super) fn refresh_pages(&mut self) -> bool {
        // As the scene opens an outer pager has the first place, but of one state the inner one goes
        // first.
        let mut places = self.pagers_in_turn();
        places.retain(|it| {
            let pager = &self.pagers[*it];
            self.pager_states[pager.state].members.contains(it) && self.is_built(pager.node)
        });
        let mut has_changed = false;
        let mut ends = vec![None; self.pager_states.len()];
        let mut taken = vec![0; self.pager_states.len()];
        for place in &places {
            let state = self.pagers[*place].state;
            let members = &self.pager_states[state].members;
            let mut members = members.iter().copied().filter(|it| places.contains(it));
            let Some(pager) = members.nth(taken[state]) else {
                continue;
            };
            taken[state] += 1;
            let end = match ends[state] {
                Some(end) => end,
                None => *ends[state].insert(self.end_turn(state)),
            };
            match end {
                TurnEnd::Waits => {}
                TurnEnd::StaysHere => has_changed = true,
                TurnEnd::Arrived { has_met_end } => {
                    has_changed |= self.refresh_page(pager, has_met_end);
                }
            }
        }
        has_changed
    }

    /// Ends the turn of the pagers of one state, unless commands of it wait.
    fn end_turn(&mut self, index: usize) -> TurnEnd {
        let mut has_met_end = false;
        if self.pager_states[index].turn.is_some() {
            // A change of the state can switch the pager off, and a pause of the same moment ends
            // with the turn.
            let is_awaited = |it: &Outcome| {
                let is_change = matches!(it, Outcome::StateAction { .. });
                is_step(it) || is_change || matches!(it, Outcome::PagerPlayback { .. })
            };
            if self.has_ahead(index, is_awaited) {
                return TurnEnd::Waits;
            }
            // Actions of one moment are all reported from the page that ran them.
            if self.queue.iter().any(is_page_action) {
                return TurnEnd::Waits;
            }
            let state = &mut self.pager_states[index];
            if let Some(turn) = state.turn.take() {
                has_met_end = turn.has_met_end;
                let announced = state
                    .members
                    .iter()
                    .find(|it| self.pagers[**it].is_page_announced);
                if turn.visited.last() != state.visited.last() {
                    let was_at_end = turn.position + 1 == state.path.len();
                    state.has_changed_end = was_at_end != state.is_at_end();
                    // The page before one without an identifier counts on.
                    let page = state.page().unwrap_or(0);
                    if state
                        .members
                        .iter()
                        .all(|it| self.pagers[*it].has_name(page))
                    {
                        state.end_visit(self.clock);
                    }
                    state.restart_clock();
                    state.is_paused = false;
                    for pager in self.pagers.iter_mut().filter(|it| it.state == index) {
                        pager.is_page_announced = false;
                    }
                    self.resume_inside(index);
                } else if let Some(pager) = announced {
                    let pager = &self.pagers[*pager];
                    let completion = state.complete_at_end(pager, has_met_end);
                    let origin = self.origin(pager.node);
                    if let Some(completion) = completion {
                        self.report(completion, &origin);
                    }
                    return TurnEnd::StaysHere;
                }
            }
        }
        TurnEnd::Arrived { has_met_end }
    }

    /// Ends the pauses of the pagers on the pages of this one.
    fn resume_inside(&mut self, outer: usize) {
        for pager in &self.pagers {
            let around = |it: &usize| self.pagers[*it].outer.pager;
            if std::iter::successors(pager.outer.pager, around)
                .any(|it| self.pagers[it].state == outer)
            {
                self.pager_states[pager.state].is_paused = false;
            }
        }
    }

    /// Announces the page of a pager if it is new on screen.
    fn refresh_page(&mut self, index: usize, has_met_end: bool) -> bool {
        // A view that waits for the actions of its page goes out before the
        // next page comes, as its report names the page that came last.
        let is_view = |it: &Work| matches!(it.step, Step::ViewPage { .. });
        let pager = &self.pagers[index];
        let is_new = !pager.is_page_announced && self.is_shown(pager.node);
        if !is_new || self.queue.iter().any(is_view) {
            return false;
        }
        self.announce_page(index, has_met_end);
        true
    }

    /// Whether such an outcome of something in the pagers of this state waits
    /// to be run.
    fn has_ahead(&self, state: usize, is_such: impl Fn(&Outcome) -> bool) -> bool {
        self.queue.iter().any(|it| {
            matches!(&it.step, Step::Run(outcome) if is_such(outcome))
                && it.origin.scope.pager.map(|it| self.pagers[it].state) == Some(state)
        })
    }

    /// Reports the page that came on screen.
    fn announce_page(&mut self, index: usize, has_met_end: bool) {
        let now = self.clock;
        let pager = &mut self.pagers[index];
        pager.is_page_announced = true;
        let origin_node = pager.node;
        let state_index = pager.state;
        let state = &mut self.pager_states[state_index];
        let Some(page) = state.page() else { return };
        let Some(item) = pager.pages.get(page).cloned() else {
            pager.is_past_its_view = true;
            return;
        };
        let is_named = name::is_given(&item.identifier);
        let is_seen = std::mem::take(&mut pager.is_past_its_view) && pager.viewed == Some(page);
        pager.is_view_new = is_named && !is_seen;
        if !is_named {
            pager.is_past_its_view = true;
            state.running = Some(index);
            state.owes_completion |= has_met_end || state.is_at_end();
            let origin = self.origin(origin_node);
            self.enqueue(&item.on_display, &origin);
            return;
        }
        let is_due = !is_seen && (has_met_end || state.is_at_end());
        let is_due = std::mem::take(&mut state.owes_completion) || is_due;
        let completion = state.complete_at_end(pager, is_due);
        if is_seen {
            // The Web SDK does not take it for another page than before.
            let origin = self.origin(origin_node);
            if let Some(completion) = completion {
                self.report(completion, &origin);
            }
            self.enqueue(&item.on_display, &origin);
            return;
        }
        pager.viewed = Some(page);
        let count = state
            .view_counts
            .entry(item.identifier.clone())
            .or_default();
        *count += 1;
        let viewed_count = *count;
        state.end_visit(now);
        state.restart_clock();
        state.visits.push(Visit {
            page_identifier: item.identifier.clone(),
            page_index: state.position,
            from: now,
            until: None,
        });
        state.running = Some(index);
        state.last_view = Some(LastView {
            page_identifier: item.identifier.clone(),
            page_index: state.position,
        });
        let view = PageView {
            pager_identifier: state.identifier.clone(),
            page_identifier: item.identifier.clone(),
            page_index: state.position,
            viewed_count,
            page_count: pager.page_count(),
            completed: state.is_completed,
            page_history: state.history(now),
        };
        let is_undecided = pager.completions.is_some() && !state.is_completed;
        if state.is_named() {
            self.latest_pager = Some(state_index);
        }
        let origin = self.origin(origin_node);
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
            }
            self.report_page_view(index, view, origin.clone());
            self.enqueue(&item.on_display, &origin);
        }
    }

    /// Starts the actions without a delay of the pages that are still there
    /// once the scene is at rest. A page that was left at once runs none.
    pub(super) fn start_pages(&mut self) {
        for index in self.pagers_in_turn() {
            self.advance_pager(index, Duration::ZERO);
        }
    }

    /// The pagers in the order in which the Web SDK comes to them. As the scene
    /// opens, the outer one is before the one inside, and after it from then on.
    pub(super) fn pagers_in_turn(&self) -> Vec<usize> {
        if self.opening.is_some() {
            (0..self.pagers.len()).collect()
        } else {
            self.pager_order.clone()
        }
    }

    /// Whether `start_pages` has something to start.
    pub(super) fn has_page_to_start(&self) -> bool {
        (0..self.pagers.len()).any(|it| self.next_page_action(it) == Some(Duration::ZERO))
    }

    /// Reports the view of a page, with a completed pager only after all else.
    pub(super) fn report_page_view(&mut self, pager: usize, mut view: PageView, origin: Origin) {
        let state = self.state_of_pager(pager);
        if !state.is_named() {
            return;
        }
        view.completed = state.is_completed;
        if view.completed {
            let state = self.pagers[pager].state;
            self.completing_views.push((state, view, origin));
        } else {
            self.report(Report::PageViewed(view), &origin);
        }
    }

    /// The page views that waited for all else. After a turn to the last page or away from it each
    /// has the history and the count as they are by now, with the pages that came along with it. That
    /// is what the Web SDK 2.25.2 was seen to do with 2 to 7 pages.
    pub(super) fn report_completing_views(&mut self) {
        for (state, mut view, origin) in std::mem::take(&mut self.completing_views) {
            let state = &self.pager_states[state];
            if state.has_changed_end {
                view.page_history = state.history(self.clock);
                view.viewed_count = state.view_counts[&view.page_identifier];
            }
            self.report(Report::PageViewed(view), &origin);
        }
    }

    /// Lets time pass on the current page and starts the actions that are due.
    pub(super) fn advance_pager(&mut self, index: usize, elapsed: Duration) {
        if !self.is_running(index) {
            return;
        }
        let state = self.state_of_pager_mut(index);
        state.elapsed = state.elapsed.saturating_add(elapsed);
        let elapsed = state.elapsed;
        let mut due: Vec<_> = self
            .waiting_actions(index)
            .filter(|(_, it)| seconds(it.delay) <= elapsed)
            .map(|(position, it)| (position, it.clone()))
            .collect();
        due.sort_by(|(_, left), (_, right)| left.delay.total_cmp(&right.delay));
        let origin = self.origin(self.pagers[index].node);
        // What ends the page lets the others of its moment run, but no later
        // ones. Those come with the next round if the page is still there.
        let mut last_delay = f64::INFINITY;
        for (position, action) in due {
            if action.delay > last_delay {
                break;
            }
            self.state_of_pager_mut(index)
                .finished_actions
                .insert(position);
            let ran = Report::PageActionRun(Interaction {
                identifier: action.identifier,
                reporting_metadata: action.reporting_metadata,
            });
            self.enqueue_report(ran, &origin);
            self.enqueue(&action.outcomes, &origin);
            if action.outcomes.iter().any(Outcome::ends_page) {
                last_delay = action.delay;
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
        let state = self.state_of_pager_mut(index);
        match at_boundary {
            _ if state.beside(direction).is_some() => self.step(index, direction),
            // The web SDK looks at the boundary only on the way on.
            _ if direction == PagerStep::Previous => {}
            AtBoundary::Ignore => {}
            AtBoundary::Dismiss => {
                // The scene closes from the page where the turn began.
                if let Some(turn) = state.turn.take() {
                    state.visited = turn.visited;
                    state.position = turn.position;
                }
                self.dismiss(origin.resolution(), false);
            }
            AtBoundary::Wrap => self.jump_pager(index, PagerEnd::Start),
        }
    }

    pub(super) fn jump_pager(&mut self, index: usize, end: PagerEnd) {
        let state = self.state_of_pager(index);
        let mut visited = state.visited.clone();
        match end {
            PagerEnd::Start => visited.truncate(1),
            PagerEnd::End => visited.extend(state.path.last()),
        }
        self.go_to(index, visited);
    }

    fn step(&mut self, index: usize, direction: PagerStep) {
        let state = self.state_of_pager(index);
        let Some(page) = state.beside(direction) else {
            return;
        };
        let mut visited = state.visited.clone();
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
        let state = self.state_of_pager_mut(index);
        let page = visited.last();
        if state.visited.last() == page {
            return;
        }
        // With branching the path follows once the scene settles.
        let position = state.path.iter().position(|it| Some(it) == page);
        let from = std::mem::replace(&mut state.position, position.unwrap_or(0));
        let way = std::mem::replace(&mut state.visited, visited);
        let is_at_end = state.is_at_end();
        let turn = state.turn.get_or_insert(Turn {
            visited: way,
            position: from,
            has_met_end: false,
        });
        turn.has_met_end |= is_at_end;
        self.effects.push(SceneEffect::ClearFocus);
    }

    /// Moves by one page because the user swiped.
    pub(super) fn turn_page(&mut self, index: usize, direction: PagerStep) {
        let (pager, state) = (&self.pagers[index], self.state_of_pager(index));
        let (Some(from), Some(to)) = (state.page(), state.beside(direction)) else {
            return;
        };
        let own_pages = pager.pages.get(from).zip(pager.pages.get(to));
        if let Some((from, to)) = own_pages.filter(|_| state.is_named()) {
            let report = Report::PageSwiped(PageSwipe {
                pager_identifier: state.identifier.clone(),
                from_page_identifier: from.identifier.clone(),
                from_page_index: state.position,
                to_page_identifier: to.identifier.clone(),
                to_page_index: match direction {
                    PagerStep::Next => state.position + 1,
                    PagerStep::Previous => state.position - 1,
                },
            });
            let origin = self.origin(pager.node);
            self.report(report, &origin);
        }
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
        let page = self.state_of_pager(index).page();
        let outcomes = page
            .and_then(|it| pager.pages.get(it)?.accessibility_actions.get(action))
            .map(|it| it.outcomes.clone());
        if let Some(outcomes) = outcomes {
            self.enqueue(&outcomes, &self.origin(self.pagers[index].node));
        }
    }
}
