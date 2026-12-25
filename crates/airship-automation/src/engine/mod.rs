//! One task that owns every schedule. Slow work runs beside it and reports back.

mod contact;
mod entry;
mod execute;
mod listing;
mod recent;
mod store;
mod turn;

use std::{collections::BTreeMap, panic::AssertUnwindSafe, sync::Arc, time::Duration};

use airship_audience::AdditionalAudienceCheckConfig;
use airship_core::{
    Clock, ContactId, CoreContext, EventStream, Feature, FeatureSet,
    seams::{
        AppEvent, Identity, RemoteDataFeed, RemoteDataPayload, RemoteDataSnapshot, RemoteDataSource,
    },
};
use futures::{FutureExt, future::BoxFuture};
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
};

use crate::{
    delay::{AppState, Surroundings},
    display::{Controls, DisplayOutcome, Renderer},
    embedded::{EmbeddedBoard, EmbeddedCall, Ticket},
    experiments::Experiment,
    history::DisplayHistory,
    ledger::{ExecutionResult, Ledger},
    limits::FrequencyLimits,
    prepare::{Preparation, Preparer},
    reporter::{Outbox, Withheld},
    schedule::Content,
    state::{ScheduleState, Transition},
    trigger::{SessionState, TriggerEvent, events_for},
};
use entry::{Entry, Stage};
use recent::RecentEvents;
use store::Dirty;

/// Clocks that count from the last wake stop during sleep, so look again now and then.
const LONGEST_NAP: Duration = Duration::from_secs(60 * 60);
/// How long the host may take to answer, or to handle one display hook.
const HOST_PATIENCE: Duration = Duration::from_secs(10);

/// A schedule as the engine sees it now, for debugging.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleStatus {
    pub id: String,
    /// The message name, unless the server decides the message later.
    pub name: Option<String>,
    pub group: Option<String>,
    pub metadata: Option<Value>,
    pub state: ScheduleState,
    /// Executions so far, including those that showed nothing but still counted.
    pub execution_count: u64,
    pub priority: i64,
    /// When the trigger fired that it is running for.
    pub triggered_ms: Option<i64>,
    pub end_ms: Option<i64>,
    /// Whether the server still lists it.
    pub is_listed: bool,
}

pub(crate) enum Command {
    /// The controls changed.
    Refresh,
    /// Whatever made the host refuse a message may be over.
    AskAgain,
    /// The host ended a pause.
    Resume,
    Observe(TriggerEvent),
    /// The features in effect or [chosen](airship_core::PrivacyManager::chosen) changed. Holds
    /// the chosen ones.
    Privacy(FeatureSet),
    Status(oneshot::Sender<Vec<ScheduleStatus>>),
}

/// What the engine works with and listens to.
pub(crate) struct Parts {
    pub core: CoreContext,
    pub identity: Arc<dyn Identity>,
    pub feed: Arc<dyn RemoteDataFeed>,
    pub renderer: Arc<dyn Renderer>,
    pub controls: Arc<Controls>,
    pub board: EmbeddedBoard,
    pub outbox: Outbox,
    pub commands: mpsc::UnboundedReceiver<Command>,
    pub embedded_calls: mpsc::UnboundedReceiver<EmbeddedCall>,
    pub app_events: EventStream<AppEvent>,
}

struct Engine {
    core: CoreContext,
    identity: Arc<dyn Identity>,
    feed: Arc<dyn RemoteDataFeed>,
    renderer: Arc<dyn Renderer>,
    controls: Arc<Controls>,
    board: EmbeddedBoard,
    outbox: Outbox,
    ledger: Ledger,
    limits: FrequencyLimits,
    history: DisplayHistory,
    preparer: Preparer,

    entries: BTreeMap<String, Entry>,
    experiments: Arc<[Experiment]>,
    additional_check: Option<AdditionalAudienceCheckConfig>,
    session: SessionState,
    version: store::AppVersion,
    sessions: store::Sessions,
    surroundings: Surroundings,
    recent_events: RecentEvents,
    is_enabled: bool,
    last_display_ended_ms: Option<i64>,
    /// How often [`Self::forget_refusals`] ran.
    refusals_forgotten: u64,
    /// The time of the last turn, to notice a clock that was set back.
    latest_ms: i64,
    /// Calls to the display delegate, made one after the other.
    hooks: mpsc::UnboundedSender<BoxFuture<'static, ()>>,
    /// When something is due next.
    wake_ms: Option<i64>,
    tasks: JoinSet<Done>,
    dirty: Dirty,
}

struct Done {
    ticket: Ticket,
    news: News,
}

enum News {
    Prepared {
        /// Whom it was asked for.
        contact: Option<ContactId>,
        preparation: Preparation,
    },
    Confirmed(Confirmation),
    Ended(DisplayOutcome),
    /// Nobody waits for it.
    Nothing,
}

#[derive(Clone, Copy)]
enum Confirmation {
    Go,
    Refused,
    Outdated,
}

/// Runs until the handle that sends the commands is gone.
pub(crate) async fn run(parts: Parts) {
    let Parts {
        core,
        identity,
        feed,
        renderer,
        controls,
        board,
        outbox,
        mut commands,
        mut embedded_calls,
        mut app_events,
    } = parts;
    let mut listings = feed.watch();
    listings.mark_changed();
    let limits = FrequencyLimits::load(core.clone());
    let (hooks, queued_hooks) = mpsc::unbounded_channel();
    let version = store::AppVersion::load(&core);
    let mut engine = Engine {
        ledger: Ledger::load(core.clone()),
        history: DisplayHistory::load(core.clone()),
        preparer: Preparer::new(
            core.clone(),
            identity.clone(),
            feed.clone(),
            renderer.clone(),
            limits.clone(),
        ),
        entries: store::load(&core),
        experiments: Arc::from([]),
        additional_check: None,
        session: SessionState {
            session_id: None,
            new_version: version.new_one(),
        },
        version,
        sessions: store::Sessions::load(&core),
        surroundings: Surroundings {
            app_state: AppState::Foreground,
            screen: None,
        },
        recent_events: RecentEvents::default(),
        is_enabled: core.privacy.is_enabled(Feature::InAppAutomation),
        last_display_ended_ms: None,
        refusals_forgotten: 0,
        latest_ms: core.clock.now_ms(),
        hooks,
        wake_ms: None,
        tasks: JoinSet::new(),
        dirty: Dirty::default(),
        core,
        identity,
        feed,
        renderer,
        controls,
        board,
        outbox,
        limits,
    };
    engine.spawn_aside(run_hooks(engine.core.clock.clone(), queued_hooks));
    engine.recover();
    if !engine
        .core
        .privacy
        .chosen()
        .contains(&Feature::InAppAutomation)
    {
        engine.stand_down();
    }

    // It comes from the cache, and may be older than the running version of the app.
    let first_listing = listings.borrow().clone();
    let mut has_new_listing = true;
    loop {
        has_new_listing |= listings.has_changed().unwrap_or(false);
        if engine.is_enabled && std::mem::take(&mut has_new_listing) {
            let snapshot = listings.borrow_and_update().clone();
            engine.apply_listing(&snapshot);
            let is_from_server = app_payloads(&snapshot).ne(app_payloads(&first_listing));
            engine.version.note(&engine.core, is_from_server);
        }
        engine.turn();
        store::save(&engine.core, &engine.entries, &mut engine.dirty);
        if engine.is_enabled {
            engine.sessions.save(&engine.core);
        }

        let nap = engine.nap();
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => engine.obey(command),
                None => return,
            },
            Some(call) = embedded_calls.recv() => engine.on_embedded_call(call),
            Some(event) = app_events.recv() => engine.on_app_event(event),
            Ok(()) = listings.changed() => has_new_listing = true,
            Some(done) = engine.tasks.join_next() => {
                // The only error is that the task was stopped.
                if let Ok(done) = done {
                    engine.on_done(done);
                }
            }
            () = engine.core.clock.sleep(nap) => {}
        }
    }
}

/// Not the ones for the contact, which change without a word about the app.
fn app_payloads(snapshot: &RemoteDataSnapshot) -> impl Iterator<Item = &RemoteDataPayload> {
    let payloads = snapshot.payloads.iter();
    payloads.filter(|payload| payload.info.source == RemoteDataSource::App)
}

impl Engine {
    /// Settles what the last run left behind.
    fn recover(&mut self) {
        let now_ms = self.core.clock.now_ms();
        self.clamp_times(now_ms);
        for entry in self.entries.values_mut() {
            if let Some(firing) = &mut entry.record.firing {
                let charged = self.limits.charged_by(&firing.session_id);
                firing.charged.extend(charged);
                if let Some(execution) = self.ledger.execution_in(&firing.session_id) {
                    entry.conclude(&execution, &self.ledger, now_ms);
                    self.dirty.records = true;
                    continue;
                }
            }
            match entry.record.state {
                ScheduleState::Prepared => {
                    entry.apply(Transition::Invalidate, &self.ledger, now_ms);
                }
                ScheduleState::Executing => {
                    let report = entry.record.execution.clone();
                    match report.filter(|report| !report.is_embedded) {
                        // Nobody chose to end an embedded message, and actions leave no trace.
                        None => entry.apply(Transition::Retry, &self.ledger, now_ms),
                        Some(report) => {
                            let interrupted = ExecutionResult::Interrupted;
                            entry.record_execution(&self.ledger, interrupted, false, now_ms);
                            report.withheld(&self.outbox, Withheld::Interrupted);
                            entry.apply(Transition::Complete, &self.ledger, now_ms)
                        }
                    };
                }
                _ => continue,
            }
            self.dirty.records = true;
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Refresh => {}
            Command::AskAgain => self.forget_refusals(),
            Command::Resume => {
                self.controls
                    .change(|settings| settings.holds_messages = settings.is_paused);
                self.forget_refusals();
            }
            Command::Observe(event) => self.observe(event, self.core.clock.now_ms()),
            Command::Privacy(chosen) => self.on_privacy_change(&chosen),
            Command::Status(reply) => {
                let statuses = self.entries.values().map(|entry| self.status(entry));
                let _ = reply.send(statuses.collect());
            }
        }
    }

    fn status(&self, entry: &Entry) -> ScheduleStatus {
        let schedule = &entry.schedule;
        ScheduleStatus {
            id: schedule.id.clone(),
            name: match &schedule.content {
                Content::Message(message) => Some(message.name.clone()),
                Content::Actions(_) | Content::Deferred(_) => None,
            },
            group: schedule.group.clone(),
            metadata: schedule.metadata.clone(),
            state: entry.record.state,
            execution_count: self.ledger.execution_count(&schedule.id),
            priority: schedule.priority,
            triggered_ms: entry.record.firing.as_ref().map(|firing| firing.at_ms),
            end_ms: schedule.active.end_ms,
            is_listed: entry.is_listed,
        }
    }

    /// Whatever one event triggers gets the same time, since an earlier trigger shows first.
    fn on_app_event(&mut self, event: AppEvent) {
        let now_ms = self.core.clock.now_ms();
        let begins_session = matches!(event, AppEvent::AppInit | AppEvent::Foreground);
        match &event {
            AppEvent::AppInit => self.begin_session(now_ms),
            AppEvent::Foreground => {
                self.surroundings.app_state = AppState::Foreground;
                self.begin_session(now_ms);
                self.forget_refusals();
            }
            AppEvent::Background => {
                self.surroundings.app_state = AppState::Background;
                self.sessions.leave(now_ms);
                self.session.session_id = None;
            }
            AppEvent::ScreenView { name } => {
                self.surroundings.screen.clone_from(name);
                self.forget_refusals();
            }
            _ => {}
        }
        for event in events_for(event) {
            self.observe(event, now_ms);
        }
        if begins_session {
            self.observe(TriggerEvent::State(self.session.clone()), now_ms);
        }
    }

    fn begin_session(&mut self, now_ms: i64) {
        let session = self.sessions.arrive(now_ms);
        self.session.session_id = Some(session);
    }

    fn observe(&mut self, event: TriggerEvent, now_ms: i64) {
        if !self.is_enabled {
            return;
        }
        self.observe_with_all(&event, now_ms);
        let doer = self.present_doer();
        self.recent_events.push(event, doer, now_ms);
    }

    fn observe_with_all(&mut self, event: &TriggerEvent, now_ms: i64) {
        for entry in self.entries.values_mut() {
            let before = entry.record.state;
            self.dirty.progress |=
                entry.observe(event, now_ms, &self.session, &self.ledger, now_ms);
            self.dirty.records |= entry.record.state != before;
        }
    }

    fn on_privacy_change(&mut self, chosen: &FeatureSet) {
        let was_enabled = self.is_enabled;
        self.is_enabled = self.core.privacy.is_enabled(Feature::InAppAutomation);
        if !chosen.contains(&Feature::InAppAutomation) {
            self.stand_down();
        } else if was_enabled && !self.is_enabled {
            self.hold_back();
        }
        if !chosen.is_superset(&[Feature::InAppAutomation, Feature::Contacts].into()) {
            self.forget_contact_on_screen();
        }
    }

    /// What is on screen stays, but its record no longer says for whom.
    fn forget_contact_on_screen(&mut self) {
        for entry in self.entries.values_mut() {
            if !matches!(entry.stage, Stage::Running { .. }) {
                continue;
            }
            let report = entry.record.execution.as_mut();
            self.dirty.records |= report.is_some_and(|it| it.contact_id.take().is_some());
        }
    }

    /// Takes back what is prepared or on offer. It is prepared again once the feature is back.
    fn hold_back(&mut self) {
        let ids: Vec<_> = self.entries.keys().cloned().collect();
        for id in ids {
            self.withdraw(&id);
            self.apply(&id, Transition::Invalidate);
        }
    }

    /// Gives up everything that fired, except for a message the user is looking at, and forgets
    /// what the user did.
    fn stand_down(&mut self) {
        self.recent_events.clear();
        let ids: Vec<_> = self.entries.keys().cloned().collect();
        for id in ids {
            self.withdraw(&id);
            self.apply(&id, Transition::CancelDelay);
            let entry = self.entries.get_mut(&id);
            if let Some(firing) = entry.and_then(|entry| entry.record.firing.as_mut()) {
                firing.context = Value::Null;
                self.dirty.records = true;
            }
        }
    }

    /// The host may answer differently now.
    fn forget_refusals(&mut self) {
        self.refusals_forgotten += 1;
        for entry in self.entries.values_mut() {
            if let Stage::Ready {
                refused_until_ms, ..
            } = &mut entry.stage
            {
                *refused_until_ms = 0;
            }
        }
    }

    fn on_done(&mut self, done: Done) {
        self.withdraw_from_former_contact();
        let current = self.entries.get(&done.ticket.schedule_id);
        if current.is_none_or(|entry| entry.ticket() != done.ticket) {
            return;
        }
        let id = done.ticket.schedule_id;
        match done.news {
            News::Prepared {
                contact,
                preparation,
            } if !self.has_left(contact.as_ref()) => self.on_prepared(&id, preparation),
            News::Prepared { .. } => self.prepare_for_next_contact(&id),
            News::Confirmed(confirmation) => self.on_confirmed(&id, confirmation),
            News::Ended(outcome) => self.on_ended(&id, outcome),
            News::Nothing => {}
        }
    }

    /// Runs `work` beside the engine. A panic, likely in code of the host, reads as `otherwise`.
    fn spawn(
        &mut self,
        ticket: Ticket,
        otherwise: News,
        work: impl Future<Output = News> + Send + 'static,
    ) -> AbortHandle {
        let work = AssertUnwindSafe(work).catch_unwind();
        let task = async move {
            let news = work.await.unwrap_or(otherwise);
            Done { ticket, news }
        };
        self.tasks
            .spawn_on(task, &tokio::runtime::Handle::current())
    }

    /// Nothing that lies behind may seem to lie ahead because the clock was set back, or
    /// whatever counts from it would wait for that time to come again.
    fn clamp_times(&mut self, now_ms: i64) {
        for entry in self.entries.values_mut() {
            let record = &mut entry.record;
            let fired_ms = record.firing.as_mut().map(|firing| &mut firing.at_ms);
            for at_ms in fired_ms.into_iter().chain([&mut record.changed_ms]) {
                self.dirty.records |= *at_ms > now_ms;
                *at_ms = now_ms.min(*at_ms);
            }
        }
        self.last_display_ended_ms = self.last_display_ended_ms.map(|at_ms| at_ms.min(now_ms));
        self.recent_events.clamp(now_ms);
        self.limits.clamp_times(now_ms);
    }

    fn wake_at(&mut self, at_ms: i64) {
        self.wake_ms = Some(self.wake_ms.map_or(at_ms, |wake_ms| wake_ms.min(at_ms)));
    }

    fn nap(&self) -> Duration {
        let now_ms = self.core.clock.now_ms();
        self.wake_ms
            // The time may have come during the turn that asked for it.
            .map(|wake_ms| u64::try_from(wake_ms - now_ms).unwrap_or(0))
            .map(Duration::from_millis)
            .map_or(LONGEST_NAP, |nap| nap.min(LONGEST_NAP))
    }
}

/// Runs the hooks in the order they came. One that panics or hangs is given up.
async fn run_hooks(
    clock: Arc<dyn Clock>,
    mut hooks: mpsc::UnboundedReceiver<BoxFuture<'static, ()>>,
) {
    while let Some(hook) = hooks.recv().await {
        tokio::select! {
            result = AssertUnwindSafe(hook).catch_unwind() => if result.is_err() {
                tracing::warn!("the display delegate panicked");
            },
            () = clock.sleep(HOST_PATIENCE) => {
                tracing::warn!("the display delegate did not return in time");
            }
        }
    }
}
