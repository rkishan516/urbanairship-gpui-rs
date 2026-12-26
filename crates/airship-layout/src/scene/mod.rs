//! The behaviour of a scene that is on screen.
//!
//! [`SceneState::apply`] takes one [`SceneEvent`], moves the state on and
//! returns what the host has to do as [`SceneEffect`]s. Nothing here reads a
//! clock, draws or waits. Everything a renderer needs to know about a view is
//! a question to [`SceneState`], asked with the view's [`NodeId`].

mod appearance;
mod async_view;
mod context;
mod deadline;
mod field;
mod form;
mod gesture;
mod inference;
mod input;
mod opening;
mod outcome;
mod pager;
mod protocol;
mod query;
mod tree;
mod variables;
mod video;

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use crate::environment::Environment;
use crate::model::{AirshipLayout, EventKind, NodeId, Outcome, Palette, ViewKind};
use crate::report::{Cause, LayoutContext, PageView, Report, Resolution};

pub use appearance::{Description, LabelContent};
pub use async_view::AsyncViewPhase;
pub use field::FieldStatus;
pub use form::FormStatus;
pub use protocol::{
    AsyncViewError, AttributeChange, ChannelRegistration, InferenceRequestId, InputToValidate,
    InputVerdict, SceneEffect, SceneEvent, Swipe, ValidationRequestId,
};
pub use query::{PagerPosition, VideoPlayback};

use async_view::AsyncView;
use context::PredicateContext;
use field::Field;
use form::{Form, FormView};
use opening::Opening;
use outcome::{Origin, Step, Work};
use pager::{Pager, PagerState};
use tree::{Node, Scope};
use variables::Variables;
use video::Videos;

/// The state of one displayed layout.
///
/// To continue a scene at its next display, for a layout with a `restore_id`,
/// keep a clone from before the dismissal.
#[derive(Debug, Clone)]
pub struct SceneState {
    layout: Arc<AirshipLayout>,
    environment: Environment,
    palette: Palette,
    /// Decides the order of shuffled items.
    seed: String,

    nodes: HashMap<NodeId, Node>,
    variables: Variables,
    /// In the order in which the Web SDK gets to know them: one inside another comes first.
    state_controllers: Vec<NodeId>,
    forms: Vec<Form>,
    form_views: Vec<FormView>,
    fields: Vec<Field>,
    /// One for each controller.
    pagers: Vec<Pager>,
    /// One for each identifier of a pager.
    pager_states: Vec<PagerState>,
    /// The pagers in the order in which the Web SDK gets to know them: one
    /// inside another comes first.
    pager_order: Vec<usize>,
    videos: Videos,
    async_views: Vec<AsyncView>,
    /// Current width of each grid, once it is laid out.
    grids: Vec<(NodeId, Option<f64>)>,
    /// In the order in which they fire together on the web: one inside another comes first.
    triggers: Vec<Trigger>,
    /// How many steps after the triggers around all new pagers those look that see the values of a
    /// controller first. Zero once they have looked. See `new_pagers_around`.
    begins_at_step: usize,
    toggle_layouts: Vec<(NodeId, bool)>,
    /// One for each scope that has any views.
    contexts: Vec<PredicateContext>,

    /// Of the event that is being handled.
    cause: Cause,
    clock: Duration,
    /// The clock before the event that is being handled.
    event_began_at: Duration,
    /// The event is one in which the clock of a page ran an action.
    is_page_clock: bool,
    first_displayed_at: Option<Duration>,
    displayed_at: Duration,
    life: Life,
    opening: Option<Opening>,
    next_request: u64,
    /// The state of the pager whose page was viewed last, if it has a name.
    latest_pager: Option<usize>,
    /// The state of the pager that was switched on first. It stays the first when
    /// it is switched off.
    first_pager: Option<usize>,
    latest_form: Option<usize>,
    /// The forms that were ever switched on. One that comes back moves to the end.
    built_forms: Vec<usize>,
    /// Whether the app's model that reads text can be used. `None` until the
    /// host says that it has one.
    text_inference: Option<bool>,

    queue: VecDeque<Work>,
    /// How much more work the event may lead to.
    steps_left: usize,
    /// Whether what happens now follows from the signal of a verdict.
    follows_verdict: bool,
    /// The signals of verdicts that the event led to, each with its situation.
    verdicts_seen: HashSet<u64>,
    /// Views of pages of completed pagers, with the state of the pager. The web
    /// SDK reports them after everything else that happens right now.
    completing_views: Vec<(usize, PageView, Origin)>,
    effects: Vec<SceneEffect>,
}

#[derive(Debug, Clone)]
enum Life {
    Open,
    /// Dismissed, and the host has not said yet that it is off the screen.
    Leaving {
        resolution: Resolution,
        cause: Cause,
        /// The end of the exit on the web. The host can say so a little later.
        until: Duration,
    },
    Over,
}

#[derive(Debug, Clone)]
struct Trigger {
    node: NodeId,
    index: usize,
    /// The pager that it can turn comes later in the layout, or is in its view.
    precedes_pager: bool,
    /// How many state controllers the Web SDK gets to know before it.
    controllers_before: usize,
    has_fired: bool,
    /// The revision of the state that it was last matched against.
    seen_revision: u64,
}

/// Outcomes and reports that one event may lead to, while the host waits. A
/// guard against outcomes that cause each other.
const MAX_STEPS: usize = 1000;
/// How often one event may set off triggers, while the host waits. A layout needs
/// far fewer. A circle ends long before, see `refresh_triggers`.
const MAX_ROUNDS: usize = 100;
/// Passes until derived state stops moving. Two or three are normal.
const MAX_PASSES: usize = 32;

impl SceneState {
    /// `seed` decides the order of shuffled items. Pass something that stays
    /// the same when the same message shows again to the same user, such as
    /// the channel id and the schedule id.
    pub fn new(layout: Arc<AirshipLayout>, host: Environment, seed: impl Into<String>) -> Self {
        let mut scene = Self {
            environment: layout.environment(host),
            palette: layout.references.colors.clone(),
            seed: seed.into(),
            nodes: HashMap::new(),
            variables: Variables::default(),
            state_controllers: Vec::new(),
            forms: Vec::new(),
            form_views: Vec::new(),
            fields: Vec::new(),
            pagers: Vec::new(),
            pager_states: Vec::new(),
            pager_order: Vec::new(),
            videos: Videos::default(),
            async_views: Vec::new(),
            grids: Vec::new(),
            triggers: Vec::new(),
            begins_at_step: 0,
            toggle_layouts: Vec::new(),
            contexts: Vec::new(),
            cause: Cause::Scene,
            clock: Duration::ZERO,
            event_began_at: Duration::ZERO,
            is_page_clock: false,
            first_displayed_at: None,
            displayed_at: Duration::ZERO,
            life: Life::Open,
            opening: Some(Opening::default()),
            next_request: 0,
            latest_pager: None,
            first_pager: None,
            latest_form: None,
            built_forms: Vec::new(),
            text_inference: None,
            queue: VecDeque::new(),
            steps_left: MAX_STEPS,
            follows_verdict: false,
            verdicts_seen: HashSet::new(),
            completing_views: Vec::new(),
            effects: Vec::new(),
            layout,
        };
        let root = scene.layout.view.clone();
        scene.add_view(&root, None, Scope::default());
        scene.run_to_rest();
        scene
    }

    /// Moves the scene on. Between `SceneEffect::Dismiss` and
    /// `SceneEvent::Gone` only time goes by, with all that follows from it, and
    /// after that nothing happens.
    pub fn apply(&mut self, event: SceneEvent) -> Vec<SceneEffect> {
        self.apply_all([event])
    }

    /// Applies events that one act of the user is, such as a tap on a pager that is on a page of
    /// another one. What follows from them runs after the last of them, so each counts, also if
    /// one closes the scene.
    pub fn apply_all(&mut self, events: impl IntoIterator<Item = SceneEvent>) -> Vec<SceneEffect> {
        let mut is_heard = false;
        self.is_page_clock = false;
        self.steps_left = MAX_STEPS;
        self.follows_verdict = false;
        self.verdicts_seen.clear();
        for event in events {
            let is_for_now = match &self.life {
                Life::Open => true,
                Life::Leaving { .. } => matches!(event, SceneEvent::Tick(_) | SceneEvent::Gone),
                Life::Over => false,
            };
            if is_for_now {
                is_heard = true;
                self.cause = event.cause();
                self.event_began_at = self.clock;
                self.handle(event);
            }
        }
        if is_heard {
            self.run_to_rest();
            self.report_completing_views();
        }
        std::mem::take(&mut self.effects)
    }

    fn handle(&mut self, event: SceneEvent) {
        match event {
            SceneEvent::Gone => self.end(),
            SceneEvent::Displayed => {
                let is_first = self.first_displayed_at.is_none();
                self.first_displayed_at.get_or_insert(self.clock);
                self.displayed_at = self.clock;
                // The web SDK reports what comes on screen with the scene
                // before the scene itself.
                if is_first {
                    self.refresh_shown();
                    self.run_to_rest();
                } else {
                    self.forget_requests();
                }
                self.report(Report::Displayed, &Origin::default());
                self.finish_opening();
            }
            SceneEvent::Tick(elapsed) => self.tick(elapsed),
            SceneEvent::EnvironmentChanged(host) => {
                self.environment = self.layout.environment(host);
                self.forget_unseen_fields();
            }
            SceneEvent::Tapped(node) => self.tap(node),
            SceneEvent::LinkTapped(url) => self.effects.push(SceneEffect::OpenUrl(url)),
            SceneEvent::TextChanged { input, text } => self.change_text(input, text),
            SceneEvent::SmsLocaleSelected { input, index } => self.select_locale(input, index),
            SceneEvent::OptionSelected { dropdown, index } => self.select_option(dropdown, index),
            SceneEvent::OptionCleared { dropdown } => self.clear_option(dropdown),
            SceneEvent::ScoreSelected { input, score } => self.select_score(input, score),
            SceneEvent::PagerSwiped { pager, swipe } => self.swipe_pager(pager, swipe),
            SceneEvent::PagerTapped { pager, x, y } => self.tap_pager(pager, x, y),
            SceneEvent::PagerHeld { pager, is_pressed } => self.hold_pager(pager, is_pressed),
            SceneEvent::PagerResumed(pager) => self.resume_pager(pager),
            SceneEvent::PageAccessibilityAction { pager, index } => {
                self.run_page_accessibility_action(pager, index);
            }
            SceneEvent::MediaLoading(media) => self.set_media_ready(media, false),
            SceneEvent::MediaReady(media) => self.set_media_ready(media, true),
            SceneEvent::VideoPlayingChanged { media, is_playing } => {
                if let Some((scope, identifier)) = self.video_of(media) {
                    self.videos
                        .set_playing(scope, identifier.as_deref(), is_playing);
                }
            }
            SceneEvent::VideoMutedChanged { media, is_muted } => {
                if let Some((scope, identifier)) = self.video_of(media) {
                    self.videos
                        .set_muted(scope, identifier.as_deref(), is_muted);
                }
            }
            SceneEvent::InputValidated { request, verdict } => {
                self.input_validated(request, verdict);
            }
            SceneEvent::TextInferenceChanged { is_available } => {
                self.text_inference = Some(is_available);
                self.forget_unseen_fields();
            }
            SceneEvent::TextInferred { request, output } => self.text_inferred(request, output),
            SceneEvent::AsyncViewLoaded {
                controller,
                content,
            } => self.async_view_loaded(controller, content),
            SceneEvent::AsyncViewFailed { controller, error } => {
                self.async_view_failed(controller, error);
            }
            SceneEvent::GridResized { grid, width } => {
                if let Some(entry) = self.grids.iter_mut().find(|(node, _)| *node == grid) {
                    entry.1 = Some(width);
                }
            }
            SceneEvent::MessageTapped => {
                if let Some(actions) = self.tap_actions().cloned() {
                    self.dismiss(Resolution::MessageClick, false);
                    self.enqueue(&[Outcome::RunActions { actions }], &Origin::default());
                }
            }
            SceneEvent::DismissRequested(resolution) => self.dismiss(resolution, false),
        }
    }

    fn tick(&mut self, elapsed: Duration) {
        self.clock = self.clock.saturating_add(elapsed);
        let now = self.clock;
        self.variables.expire(now);
        self.retry_async_views();
        let waiting = self.queue.len();
        for pager in self.pagers_in_turn() {
            self.advance_pager(pager, elapsed);
        }
        self.is_page_clock = self.queue.len() > waiting;
        if self.banner_timeout().is_some_and(|at| at <= now) {
            self.dismiss(Resolution::TimedOut, false);
        }
    }

    /// Gives the state the values of the first controller that is built, unless it has begun.
    /// The pages of a pager are built after what is around it.
    ///
    /// The triggers that are built along with that controller look at the state while it is still
    /// empty, but if it is on a page, those on the pages of a pager in there come too late for that.
    /// If one that comes before the controller sets something, the state begins with that, and the
    /// controller adds nothing.
    fn begin_state(&mut self) -> bool {
        if self.variables.has_begun() {
            return false;
        }
        let controllers = self.state_controllers.iter().enumerate();
        let built = controllers.filter(|(_, it)| self.has_built(**it, false));
        let Some((place, first)) = built
            .map(|(index, it)| ((self.new_pagers_around(*it), index), *it))
            .min_by_key(|(place, _)| *place)
        else {
            return false;
        };
        let depth = self.pagers_around(first);
        let first = self.nodes.get(&first).map(|it| it.view.clone());
        let Some(ViewKind::StateController(first)) = first.as_deref().map(|it| &it.kind) else {
            return false;
        };
        let mut looking: Vec<(usize, usize)> = (0..self.triggers.len())
            .filter(|it| {
                let it = &self.triggers[*it];
                it.seen_revision == 0
                    && self.has_built(it.node, true)
                    && (depth == 0 || self.pagers_around(it.node) <= depth)
                    && self.is_set_off(it)
            })
            .map(|it| (self.new_pagers_around(self.triggers[it].node), it))
            .collect();
        looking.sort_by_key(|(step, _)| *step);
        let comes_after =
            |(step, it): &(usize, usize)| (*step, self.triggers[*it].controllers_before) > place;
        let split = looking
            .iter()
            .position(comes_after)
            .unwrap_or(looking.len());
        let looking: Vec<usize> = looking.into_iter().map(|(_, it)| it).collect();
        let (before, after) = looking.split_at(split);
        self.begins_at_step = place.0 + 1;
        for index in &looking {
            self.triggers[*index].has_fired = true;
        }
        let waiting = self.queue.len();
        self.fire(before);
        for work in self.queue.split_off(waiting) {
            match work.step {
                Step::Run(Outcome::StateAction { action }) => {
                    self.run_state_action(action, &work.origin);
                }
                _ => self.queue.push_back(work),
            }
        }
        if !self.variables.has_begun() {
            self.variables.begin(&first.initial_state);
        }
        self.fire(after);
        self.begin_opening();
        true
    }

    /// How many pagers are around the view.
    fn pagers_around(&self, node: NodeId) -> usize {
        self.with_parents(node)
            .filter(|it| matches!(it.kind, ViewKind::Pager(_)))
            .count()
    }

    /// Runs queued work, with derived state brought up to date in between, and builds the pages
    /// that it leads to. The state can begin with a controller on one of them, and more follows
    /// from that.
    fn run_to_rest(&mut self) {
        if matches!(self.life, Life::Over) {
            return;
        }
        self.settle();
        let mut seen = HashSet::new();
        for _ in 0..MAX_ROUNDS {
            self.run_queue();
            if !self.queue.is_empty() {
                break;
            }
            self.refresh_built_pages();
            if self.load_async_views() {
                self.settle();
            }
            if self.begin_state() {
                self.settle();
                continue;
            }
            // What a tap sets and changes again at once is of no interest to
            // the triggers. What it leaves behind is, also if it closes the
            // scene.
            let has_more = self.refresh_triggers(&mut seen);
            if !has_more && self.queue.is_empty() {
                self.start_pages();
            }
            if !has_more && self.queue.is_empty() {
                return;
            }
            self.pass_on_verdict(0);
        }
        self.stop_short(&mut seen);
    }

    fn run_queue(&mut self) {
        while self.steps_left > 0 {
            let Some(work) = self.queue.pop_front() else {
                return;
            };
            self.steps_left -= 1;
            self.follows_verdict = work.origin.is_verdict;
            let waiting = self.queue.len();
            self.run(work);
            self.settle();
            self.pass_on_verdict(waiting);
        }
    }

    /// Marks the work from this place of the queue on, which the last work led to.
    fn pass_on_verdict(&mut self, first: usize) {
        for work in self.queue.iter_mut().skip(first) {
            work.origin.is_verdict |= self.follows_verdict;
        }
    }

    /// Drops the outcomes that one event led to beyond the limit. What was
    /// waiting to be reported still is, and so is the page that the scene
    /// stopped on. Nothing is left that time alone would wake.
    fn stop_short(&mut self, seen: &mut HashSet<u64>) {
        let is_outcome = |it: &Work| matches!(it.step, Step::Run(_));
        self.queue.retain(|it| !is_outcome(it));
        self.settle();
        self.refresh_triggers(seen);
        self.start_pages();
        self.queue.retain(|it| !is_outcome(it));
        for work in std::mem::take(&mut self.queue) {
            self.run(work);
        }
    }

    /// Brings everything that follows from something else up to date.
    fn settle(&mut self) {
        for _ in 0..MAX_PASSES {
            // All that follows sees the new contexts, so they alone are no
            // reason for another pass.
            self.refresh_contexts();
            if self.begin_state() {
                self.refresh_contexts();
            }
            let mut has_changed = self.refresh_registrations();
            has_changed |= self.refresh_pagers();
            has_changed |= self.refresh_checks();
            has_changed |= self.refresh_forms();
            has_changed |= self.refresh_inferences();
            has_changed |= self.refresh_toggle_layouts();
            has_changed |= self.refresh_shown();
            if !has_changed {
                return;
            }
        }
    }

    /// Fires the triggers whose state changed to what they wait for. One fires
    /// again after the state was different, or after its reset matched. While
    /// the reset matches it never fires. The Web SDK knows a trigger only while its view is built,
    /// and one that is built again starts over.
    ///
    /// Triggers that set each other off never end on the web, where each firing
    /// is a task of its own. Here the host waits for them, so they stop when the
    /// scene comes to a situation that is in `seen`.
    ///
    /// Triggers on the pages of a new pager look a step later than those around it. Returns whether
    /// there is such a step to come.
    fn refresh_triggers(&mut self, seen: &mut HashSet<u64>) -> bool {
        for _ in 0..std::mem::take(&mut self.begins_at_step) {
            self.meet_pagers();
        }
        let mut firing = Vec::new();
        for index in 0..self.triggers.len() {
            let trigger = &self.triggers[index];
            let node = trigger.node;
            let Some(it) = self.nodes.get(&node) else {
                continue;
            };
            let revision = self.contexts[it.context].revision;
            if !self.has_built(node, true) {
                let trigger = &mut self.triggers[index];
                trigger.has_fired = false;
                trigger.seen_revision = 0;
                continue;
            }
            if trigger.seen_revision == revision {
                continue;
            }
            if trigger.seen_revision == 0 && self.new_pagers_around(node) > 0 {
                continue;
            }
            let is_on = self.is_set_off(trigger);
            if is_on && !trigger.has_fired {
                firing.push(index);
            }
            let trigger = &mut self.triggers[index];
            trigger.has_fired = is_on;
            trigger.seen_revision = revision;
        }
        let has_more = self.meet_pagers();
        if !firing.is_empty() && seen.insert(self.situation(&firing)) {
            self.fire(&firing);
        }
        self.begin_opening();
        has_more
    }

    /// Whether the state is what the trigger waits for. It never is while the reset matches.
    fn is_set_off(&self, trigger: &Trigger) -> bool {
        let Some(it) = self.nodes.get(&trigger.node) else {
            return false;
        };
        let state = &self.contexts[it.context].state;
        let rule = &it.view.common.state_triggers[trigger.index];
        let reset = rule.reset_when_state_matches.as_ref();
        !reset.is_some_and(|it| it.matches(state)) && rule.trigger_when_state_matches.matches(state)
    }

    /// Stands for everything that decides what `firing` leads to, which are triggers or the signal
    /// of an input.
    fn situation(&self, firing: impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        firing.hash(&mut hasher);
        for trigger in &self.triggers {
            trigger.has_fired.hash(&mut hasher);
        }
        for context in &self.contexts {
            context.state.hash(&mut hasher);
        }
        for pager in &self.pager_states {
            pager.place().hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Things that happen when a view first comes on screen.
    fn refresh_shown(&mut self) -> bool {
        if self.first_displayed_at.is_none() {
            return false;
        }
        let mut has_changed = self.refresh_pages();
        // The pages around a form are reported before it.
        if self.queue.is_empty() && !self.has_page_to_start() {
            has_changed |= self.refresh_displayed_forms();
        }
        has_changed
    }

    /// Asks for the content of the views that the Web SDK has built.
    fn load_async_views(&mut self) -> bool {
        if self.first_displayed_at.is_none() {
            return false;
        }
        let mut has_changed = false;
        for view in 0..self.async_views.len() {
            let it = &self.async_views[view];
            if it.phase == AsyncViewPhase::Idle && self.has_built(it.node, false) {
                self.load_async_view(view);
                has_changed = true;
            }
        }
        has_changed
    }

    /// Only the first dismissal counts.
    fn dismiss(&mut self, resolution: Resolution, cancel: bool) {
        if self.is_open() {
            self.life = Life::Leaving {
                resolution,
                cause: self.cause,
                until: self.clock.saturating_add(self.exit_duration()),
            };
            self.effects.push(SceneEffect::Dismiss { cancel });
        }
    }

    /// Reports the end of the scene. Nothing comes after it.
    fn end(&mut self) {
        let resolution = match std::mem::replace(&mut self.life, Life::Over) {
            Life::Leaving {
                resolution, cause, ..
            } => {
                self.cause = cause;
                resolution
            }
            Life::Open | Life::Over => Resolution::UserDismissed,
        };
        let origin = Origin {
            button: match &resolution {
                Resolution::ButtonClick { button_identifier } => Some(button_identifier.clone()),
                _ => None,
            },
            ..Origin::default()
        };
        // The web SDK reports every end of a scene like this, a button or a
        // timeout too. Only the classic messages tell them apart.
        let resolution = if self.layout.legacy.is_some() {
            resolution
        } else {
            Resolution::UserDismissed
        };
        let report = Report::Resolved {
            resolution,
            display_time: self.clock.saturating_sub(self.displayed_at),
        };
        self.report(report, &origin);
        for pager in 0..self.pager_states.len() {
            if let Some(summary) = self.pager_states[pager].summary(self.clock) {
                self.report(summary, &origin);
            }
        }
    }

    fn report(&mut self, report: Report, origin: &Origin) {
        let context = self.layout_context(origin);
        self.effects.push(SceneEffect::Report { report, context });
        self.restart_validations();
    }

    fn layout_context(&self, origin: &Origin) -> LayoutContext {
        LayoutContext {
            cause: self.cause,
            // The page that was viewed last, also when the report comes from
            // another pager.
            pager: self
                .latest_pager
                .and_then(|it| self.pager_states[it].report_context(self.clock)),
            button_identifier: origin.button.clone(),
            form: self.latest_form.and_then(|it| self.form_context(it)),
        }
    }

    fn tap(&mut self, node: NodeId) {
        let Some(view) = self.nodes.get(&node).map(|it| it.view.clone()) else {
            return;
        };
        let runs_handlers = self.runs_tap_handlers(node);
        if !self.is_enabled(node) && !runs_handlers {
            return;
        }
        let mut outcomes: Vec<_> = view
            .common
            .event_handlers
            .iter()
            .filter(|it| it.event == EventKind::Tap && runs_handlers)
            .flat_map(|it| it.outcomes.iter().cloned())
            .collect();
        if let ViewKind::Button(button) = &view.kind {
            outcomes.extend(button.outcomes.iter().cloned());
            self.tap_button(node, button, outcomes);
        } else {
            self.enqueue(&outcomes, &self.origin(node));
            self.tap_input(node);
        }
    }
}
