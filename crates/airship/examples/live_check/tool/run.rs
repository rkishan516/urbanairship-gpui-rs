//! One run: the SDK set up as an app sets it up, the steps of the flow, and an orderly end.

use std::{
    collections::BTreeSet,
    fs,
    future::Future,
    path::{Path, PathBuf},
    pin::{Pin, pin},
    sync::Arc,
    time::{Duration, Instant},
};

use airship::{
    Airship, AttributeEditor, Config, CoreContext, Credential, CustomEvent, DisplayType, Locale,
    Runtime, ScheduleState, ScheduleStatus, Storage, TagEditor,
};
use airship_core::{FileStorage, ReqwestTransport, SystemClock};
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::{
    flow::{Action, AttributeEdit, Awaited, Flow, Settings, Step, TagEdit},
    out::{Output, create_dir},
    project::{self, Project},
    record::{Exchange, Recorder, Stopwatch},
    stage::{Arrival, DelegateCall, Stage},
};

pub const RESULT: &str = "result.json";
/// What the result calls the times before the first step and after the last one.
pub const START: &str = "(start)";
pub const END: &str = "(end)";
const RUNNER: &str = "gpui-headless";
/// How long one call into the SDK may take.
const CALL_LIMIT: Duration = Duration::from_secs(60);
/// The SDK is idle when nothing was sent or answered for this long. Analytics gathers what it
/// reports for half a second, so a window of that length could end just before a report
/// leaves.
const QUIET: Duration = Duration::from_millis(750);
/// A call that only queues its work returns before the SDK sends anything. Each step is given
/// this long without a request before the next one begins: a request is then listed under the
/// step that set it off, and it has its answer before the run goes on or ends. The SDK gathers
/// events and edits for longer than this. They leave later, together as in an app.
const FOLLOW: Duration = Duration::from_millis(150);
/// A step is not followed for longer than this. A request that takes longer is still listed
/// under the step in which it started.
const FOLLOW_LIMIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(25);
const LOOK_LIMIT: Duration = Duration::from_secs(2);
/// How long the SDK may take to send what it still holds when the run ends.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(10);
const SETTLE_LIMIT: Duration = Duration::from_secs(2);
const LANDING_LIMIT: Duration = Duration::from_secs(3);
const RELEASE_LIMIT: Duration = Duration::from_secs(5);

/// What a run did. Its members are the members of `result.json`.
#[derive(Serialize)]
pub struct Report {
    pub flow: String,
    pub runner: &'static str,
    pub site: String,
    pub steps: Vec<StepReport>,
    pub saved: Map<String, Value>,
    pub delegate_calls: Vec<DelegateCall>,
    /// The steps that ran and failed.
    pub failed: usize,
    /// A required step failed, and the steps after it did not run.
    pub stopped: bool,
    /// Where the run was interrupted. The steps after that did not run.
    pub interrupted: Option<String>,
    /// What went wrong out of sight of the steps. Most calls only queue what the SDK sends
    /// later, so the step works although the server refuses the request.
    pub problems: Vec<Problem>,
    /// The messages that the SDK handed over for display, which is where a window would have
    /// drawn them.
    pub ready_to_display: Vec<Arrival>,
    pub embedded: Vec<Embedded>,
    pub schedules: Vec<Schedule>,
    /// What the SDK sent on its own before the first step began.
    pub before_first_step: Vec<Exchange>,
    /// What it sent after the last step was over, while it shut down.
    pub after_last_step: Vec<Exchange>,
    pub shutdown: Shutdown,
    pub storage: Install,
    pub requests: Counts,
    pub project: Served,
    pub files: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Serialize)]
pub struct StepReport {
    pub index: usize,
    pub op: String,
    pub ok: bool,
    pub ms: u64,
    pub skipped: bool,
    pub error: Option<String>,
    pub note: Option<String>,
    /// When the step began.
    pub t_ms: u64,
    /// The requests that started from the start of this step to the start of the next one.
    pub requests: Vec<Exchange>,
}

/// A request that was refused or got no answer, or a shutdown that did not work.
#[derive(Serialize)]
pub struct Problem {
    /// The step during which it happened. Absent at the start and at the end.
    pub step: Option<usize>,
    pub op: String,
    /// The request in the recording. Absent for the shutdown, as are its method and path.
    pub seq: Option<u64>,
    pub method: Option<&'static str>,
    pub path: Option<String>,
    pub status: Option<u16>,
    pub error: Option<String>,
}

/// A message that the SDK put into an embedded view.
#[derive(Debug, Clone, Serialize)]
pub struct Embedded {
    /// When the tool saw it there. It looks after each step.
    pub t_ms: u64,
    pub embedded_id: String,
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub display_type: DisplayType,
    pub priority: i64,
}

/// A schedule as the engine of the SDK told of it. The tool asks after each step, so a state
/// that came and went within one step is not among those seen.
#[derive(Debug, Clone, Serialize)]
pub struct Schedule {
    pub id: String,
    pub name: Option<String>,
    pub group: Option<String>,
    pub state: ScheduleState,
    pub states_seen: Vec<ScheduleState>,
    pub execution_count: u64,
    pub priority: i64,
    pub is_listed: bool,
    /// False when the engine had let go of it by the end of the run.
    pub is_in_engine: bool,
}

#[derive(Serialize)]
pub struct Shutdown {
    pub ms: u64,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct Install {
    /// Whether the state of the SDK stays for the next run.
    pub kept: bool,
    pub dir: Option<String>,
    /// A fresh install that could not be removed.
    pub left_on_disk: Option<String>,
}

#[derive(Serialize)]
pub struct Counts {
    pub started: usize,
    pub without_answer: usize,
    /// Requests that the SDK tried to make after the recording was closed. They were not
    /// sent.
    pub refused_after_end: u64,
}

/// What the project serves, in numbers.
#[derive(Serialize)]
pub struct Served {
    pub remote_data_answers: usize,
    /// How many of those answers hold what the project serves to everyone. The others are for
    /// the contact of the install.
    pub app_answers: usize,
    pub automations: usize,
    pub messages: usize,
    pub can_display: usize,
    pub cannot_display: Vec<Unshown>,
}

#[derive(Serialize)]
pub struct Unshown {
    pub id: String,
    pub name: Option<String>,
    pub why: String,
}

impl Report {
    /// Whether nothing went wrong, which is what the exit code tells.
    pub fn is_ok(&self) -> bool {
        self.failed == 0 && self.problems.is_empty() && self.interrupted.is_none()
    }
}

impl Problem {
    fn of_requests(step: Option<usize>, op: &str, requests: &[Exchange]) -> Vec<Self> {
        let is_bad = |it: &&Exchange| it.status.is_none_or(|status| status >= 400);
        let bad = requests.iter().filter(is_bad).map(|it| Self {
            step,
            op: op.to_owned(),
            seq: Some(it.seq),
            method: Some(it.method),
            path: Some(it.path.clone()),
            status: it.status,
            error: it.error.clone(),
        });
        bad.collect()
    }

    fn of_shutdown(error: String) -> Self {
        Self {
            step: None,
            op: END.to_owned(),
            seq: None,
            method: None,
            path: None,
            status: None,
            error: Some(error),
        }
    }
}

/// Runs the flow. An error means that the tool could not run it or could not write what it
/// found. A step that fails is not an error: the report tells of it. When `stop` is over
/// before the last step is, the steps that are left do not run, and the end is the same.
pub async fn run(
    flow: &Flow,
    storage: Option<&Path>,
    output: &Output,
    stop: impl Future<Output = ()>,
) -> Result<Report, String> {
    let home = Home::open(storage)?;
    let files = FileStorage::open(home.dir());
    let files = Arc::new(files.map_err(|error| format!("cannot open the storage: {error}"))?);
    let config = config(&flow.settings)?;
    let cannot_start = |error: airship::Error| format!("cannot start the SDK: {error}");
    let runtime = Runtime::new().map_err(cannot_start)?;
    let sender = ReqwestTransport::new().map_err(cannot_start)?;

    let watch = Stopwatch::start();
    let recorder = Recorder::new(Arc::new(sender), output, watch)?;
    let stage = Stage::new(watch);
    let storage: Arc<dyn Storage> = files.clone();
    let core = CoreContext::with_services(
        config,
        runtime,
        Arc::new(SystemClock),
        storage,
        Arc::new(recorder.clone()),
        Locale::system(),
    );
    let renderer = stage.renderer();
    let airship = Airship::builder_with(core.map_err(cannot_start)?)
        .renderer(move |_| renderer)
        .build()
        .map_err(cannot_start)?;
    // What an app does when it starts: a custom message without a delegate would be given up,
    // and an app with a window is in the foreground.
    let delegate = stage.custom_message_delegate();
    airship.in_app().set_custom_message_delegate(Some(delegate));
    airship.start();
    airship.foreground();

    let mut run = Run {
        airship,
        recorder: &recorder,
        stage: &stage,
        watch,
        saved: Map::new(),
        schedules: Vec::new(),
        listed: BTreeSet::new(),
        embedded: Vec::new(),
        places: (0, BTreeSet::new()),
    };
    let mut stop = pin!(stop);
    let mut cut = None;
    // What the SDK sends on its own when it starts is not the doing of the first step.
    if unless(stop.as_mut(), run.follow()).await.is_none() {
        cut = Some(Cut::Interrupted("before the first step".to_owned()));
    }
    let mut steps = Vec::new();
    // How many requests had started when each step began.
    let mut starts = Vec::new();
    for (index, step) in flow.steps.iter().enumerate() {
        starts.push(recorder.started());
        let t_ms = watch.ms();
        let begun = Instant::now();
        let interrupted = || Cut::Interrupted(format!("during step {index}, {}", step.op));
        let done = if let Some(cut) = &cut {
            Done::not_run(cut)
        } else if let Some(done) = unless(stop.as_mut(), run.step(step)).await {
            done
        } else {
            cut = Some(interrupted());
            Done::of(Err("interrupted".to_owned()))
        };
        let ms = millis(begun.elapsed());
        if cut.is_none() {
            let is_wait = matches!(
                step.action,
                Action::Wait(_) | Action::WaitFor { .. } | Action::Window
            );
            let after = async {
                if !is_wait {
                    run.follow().await;
                }
                run.look().await;
            };
            if unless(stop.as_mut(), after).await.is_none() {
                cut = Some(interrupted());
            }
        }
        if !done.ok && step.is_required {
            cut.get_or_insert(Cut::Failed(index));
        }
        steps.push(StepReport {
            index,
            op: step.op.clone(),
            ok: done.ok,
            ms,
            skipped: done.skipped,
            error: done.error,
            note: done.note,
            t_ms,
            requests: Vec::new(),
        });
    }
    let ended = recorder.started();
    run.look().await;

    // The messages that are up leave, and no other one takes their place: the SDK is to end
    // as it stood when the last step was over.
    let Run {
        airship,
        saved,
        schedules,
        listed,
        embedded,
        ..
    } = run;
    airship.in_app().pause();
    stage.close();
    let is_executing = |schedules: Vec<ScheduleStatus>| {
        let mut states = schedules.iter().map(|it| it.state);
        states.any(|state| state == ScheduleState::Executing)
    };
    let settling = Instant::now();
    while settling.elapsed() < SETTLE_LIMIT {
        let asked = tokio::time::timeout(LOOK_LIMIT, airship.in_app().schedules()).await;
        if !asked.is_ok_and(|schedules| schedules.is_ok_and(is_executing)) {
            break;
        }
        tokio::time::sleep(POLL).await;
    }
    let begun = Instant::now();
    let shut = airship.shutdown(SHUTDOWN_LIMIT).await;
    let shutdown = Shutdown {
        ms: millis(begun.elapsed()),
        error: shut.err().map(|error| error.to_string()),
    };
    let mut unclean = Vec::new();
    if let Some(error) = &shutdown.error {
        unclean.push(Problem::of_shutdown(format!(
            "the SDK did not shut down in order after {} ms: {error}",
            shutdown.ms
        )));
    }
    // The answers that are on their way belong into the recording, and the storage has to be
    // free for the next run on it. Both take until the tasks of the SDK have ended.
    let has_landed = until(LANDING_LIMIT, || recorder.in_flight() == 0).await;
    let is_released = || Arc::strong_count(&files) == 1 && recorder.holders() == 1;
    if !(has_landed && until(RELEASE_LIMIT, is_released).await) {
        unclean.push(Problem::of_shutdown(format!(
            "parts of the SDK were still at work {} s after it shut down",
            (LANDING_LIMIT + RELEASE_LIMIT).as_secs()
        )));
    }
    recorder.finish()?;
    drop(files);

    let exchanges = recorder.exchanges();
    let between = |from: u64, to: u64| {
        let within = exchanges
            .iter()
            .filter(move |it| from < it.seq && it.seq <= to);
        within.cloned().collect::<Vec<_>>()
    };
    for (index, step) in steps.iter_mut().enumerate() {
        let to = starts.get(index + 1).copied().unwrap_or(ended);
        step.requests = between(starts[index], to);
    }
    let before_first_step = between(0, starts.first().copied().unwrap_or(ended));
    let after_last_step = between(ended, u64::MAX);
    let mut problems = Problem::of_requests(None, START, &before_first_step);
    for step in &steps {
        let index = Some(step.index);
        problems.extend(Problem::of_requests(index, &step.op, &step.requests));
    }
    problems.extend(Problem::of_requests(None, END, &after_last_step));
    problems.extend(unclean);
    let mut project = project::read(&recorder.listings());
    project.mark_accepted(&listed);
    let mut written = vec![super::record::FILE.to_owned()];
    written.extend(project.write(output)?);
    written.push(RESULT.to_owned());
    let mut notes = flow.notes.clone();
    let refused = recorder.refused();
    if refused > 0 {
        notes.push(format!(
            "the SDK tried {refused} more requests after the recording was closed, and they \
             were not sent"
        ));
    }
    Ok(Report {
        flow: flow.name.clone(),
        runner: RUNNER,
        site: flow.settings.site_label.clone(),
        failed: steps.iter().filter(|it| !it.ok && !it.skipped).count(),
        stopped: matches!(cut, Some(Cut::Failed(_))),
        interrupted: match cut {
            Some(Cut::Interrupted(place)) => Some(place),
            _ => None,
        },
        problems,
        steps,
        saved,
        delegate_calls: stage.delegate_calls(),
        ready_to_display: stage.arrivals(),
        embedded,
        schedules,
        before_first_step,
        after_last_step,
        shutdown,
        storage: home.close().await,
        requests: Counts {
            started: exchanges.len(),
            without_answer: exchanges.iter().filter(|it| it.status.is_none()).count(),
            refused_after_end: refused,
        },
        project: Served::of(&project),
        files: written,
        notes,
    })
}

fn config(settings: &Settings) -> Result<Config, String> {
    let credential = Credential::Token(settings.token.clone());
    let mut config = Config::builder(settings.app_key.clone(), credential);
    config = config.site(settings.site.clone());
    if let Some(version) = &settings.app_version {
        config = config.app_version(version.clone());
    }
    if let Some(features) = &settings.enabled_features {
        config = config.enabled_features(features.clone());
    }
    if let Some(is_enabled) = settings.is_in_app_enabled {
        config = config.in_app_automation_enabled(is_enabled);
    }
    if let Some(starts_paused) = settings.starts_paused {
        config = config.start_in_paused_state(starts_paused);
    }
    let refused = |error| format!("the SDK refuses the configuration: {error}");
    config.build().map_err(refused)
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

/// Waits until `is_there` holds, for `limit` at most, and says whether it came to hold.
async fn until(limit: Duration, is_there: impl Fn() -> bool) -> bool {
    let begun = Instant::now();
    while !is_there() {
        if begun.elapsed() >= limit {
            return false;
        }
        tokio::time::sleep(POLL).await;
    }
    true
}

/// Why a wait for the SDK to be idle ran out.
fn not_idle(limit: Duration, in_flight: usize) -> String {
    let ms = limit.as_millis();
    let in_the_way = match in_flight {
        0 => "it went on sending requests".to_owned(),
        1 => "1 request is without an answer".to_owned(),
        _ => format!("{in_flight} requests are without an answer"),
    };
    format!("the SDK was not idle within {ms} ms: {in_the_way}")
}

fn tag_edit(mut editor: TagEditor, edits: &[TagEdit]) -> airship::Result<()> {
    for edit in edits {
        if let Some(tags) = &edit.set {
            editor = editor.set(&edit.group, tags.iter().cloned());
        }
        if !edit.add.is_empty() {
            editor = editor.add(&edit.group, edit.add.iter().cloned());
        }
        if !edit.remove.is_empty() {
            editor = editor.remove(&edit.group, edit.remove.iter().cloned());
        }
    }
    editor.apply()
}

fn attribute_edit(mut editor: AttributeEditor, edit: &AttributeEdit) -> airship::Result<()> {
    for (name, value) in &edit.set {
        editor = editor.set(name, value.clone());
    }
    for name in &edit.remove {
        editor = editor.remove(name);
    }
    editor.apply()
}

/// One call into the SDK, with the error in words.
async fn within<T>(call: impl Future<Output = airship::Result<T>>) -> Result<T, String> {
    match tokio::time::timeout(CALL_LIMIT, call).await {
        Ok(answer) => answer.map_err(|error| error.to_string()),
        Err(_) => Err(format!(
            "the SDK gave no answer within {} s",
            CALL_LIMIT.as_secs()
        )),
    }
}

/// What comes of `work`, or nothing when `stop` is over first.
async fn unless<T>(
    stop: Pin<&mut impl Future<Output = ()>>,
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        // Asked first, so that no step begins after the stop.
        biased;
        () = stop => None,
        done = work => Some(done),
    }
}

/// Why the steps that are left do not run.
enum Cut {
    /// This step had to work and did not.
    Failed(usize),
    /// The run was interrupted at this place.
    Interrupted(String),
}

/// How a step ended.
struct Done {
    ok: bool,
    skipped: bool,
    error: Option<String>,
    note: Option<String>,
}

impl Done {
    fn of(acted: Result<Option<String>, String>) -> Self {
        Self {
            ok: acted.is_ok(),
            skipped: false,
            note: acted.as_ref().ok().cloned().flatten(),
            error: acted.err(),
        }
    }

    fn skipped(why: &str) -> Self {
        Self {
            ok: true,
            skipped: true,
            error: None,
            note: Some(why.to_owned()),
        }
    }

    fn not_run(cut: &Cut) -> Self {
        let why = match cut {
            Cut::Failed(step) => format!("step {step} had to work"),
            Cut::Interrupted(_) => "the run was interrupted".to_owned(),
        };
        Self {
            ok: false,
            skipped: true,
            error: None,
            note: Some(format!("not run: {why}")),
        }
    }
}

struct Run<'a> {
    airship: Airship,
    recorder: &'a Recorder,
    stage: &'a Stage,
    watch: Stopwatch,
    saved: Map<String, Value>,
    schedules: Vec<Schedule>,
    /// Every schedule that the engine listed at some time.
    listed: BTreeSet<String>,
    embedded: Vec<Embedded>,
    /// The embedded views that remote data names, and how many answers that was read from.
    places: (usize, BTreeSet<String>),
}

impl Run<'_> {
    async fn step(&mut self, step: &Step) -> Done {
        match &step.action {
            Action::Window => Done::skipped("needs a window"),
            action => Done::of(self.act(action).await),
        }
    }

    /// Does what the step says and returns a note for the table.
    async fn act(&mut self, action: &Action) -> Result<Option<String>, String> {
        let sdk = &self.airship;
        let text = |error: airship::Error| error.to_string();
        match action {
            Action::PrivacyEnable(features) => {
                sdk.privacy()
                    .enable(features.iter().copied())
                    .map_err(text)?;
                return Ok(Some(self.enabled()));
            }
            Action::PrivacyDisable(features) => {
                sdk.privacy()
                    .disable(features.iter().copied())
                    .map_err(text)?;
                return Ok(Some(self.enabled()));
            }
            Action::DataCollection(is_enabled) => {
                sdk.set_data_collection_enabled(*is_enabled).map_err(text)?;
                return Ok(Some(self.enabled()));
            }
            Action::Create => {
                let id = within(sdk.create()).await?;
                return Ok(Some(format!("channel {id}")));
            }
            Action::ContactReset => within(sdk.contact().reset()).await?,
            Action::ContactIdentify(id) => within(sdk.contact().identify(id)).await?,
            Action::ContactTags(edits) => {
                tag_edit(sdk.contact().edit_tags(), edits).map_err(text)?;
            }
            Action::ContactAttributes(edit) => {
                attribute_edit(sdk.contact().edit_attributes(), edit).map_err(text)?;
            }
            Action::ContactSubscriptions { scope, edit } => {
                let mut editor = sdk.contact().subscriptions().edit();
                for list in &edit.subscribe {
                    editor = editor.subscribe(list, *scope);
                }
                for list in &edit.unsubscribe {
                    editor = editor.unsubscribe(list, *scope);
                }
                editor.apply().map_err(text)?;
            }
            Action::LocaleSet(locale) => sdk.locale().set(locale.clone()).map_err(text)?,
            Action::ChannelTags(edits) => {
                tag_edit(sdk.channel().edit_tags(), edits).map_err(text)?;
            }
            Action::ChannelAttributes(edit) => {
                attribute_edit(sdk.channel().edit_attributes(), edit).map_err(text)?;
            }
            Action::ChannelSubscriptions(edit) => {
                let mut editor = sdk.channel().subscriptions().edit();
                for list in &edit.subscribe {
                    editor = editor.subscribe(list);
                }
                for list in &edit.unsubscribe {
                    editor = editor.unsubscribe(list);
                }
                editor.apply().map_err(text)?;
            }
            Action::ChannelId { save_as } => {
                let id = sdk.channel().id().ok_or("there is no channel")?;
                self.saved.insert(save_as.clone(), json!(id.as_str()));
                return Ok(Some(id.to_string()));
            }
            Action::Paused(true) => sdk.in_app().pause(),
            Action::Paused(false) => sdk.in_app().resume(),
            Action::DisplayDelegate { is_ready } => {
                let delegate = self.stage.display_delegate(*is_ready);
                sdk.in_app().set_display_delegate(Some(delegate));
            }
            Action::Screen(name) => within(sdk.track_screen(name)).await?,
            Action::Event {
                name,
                value,
                properties,
                transaction_id,
                interaction_type,
                interaction_id,
            } => {
                let mut event = CustomEvent::new(name.clone());
                if let Some(value) = value {
                    event = event.value(*value);
                }
                if !properties.is_empty() {
                    event = event.properties(properties.clone());
                }
                if let Some(id) = transaction_id {
                    event = event.transaction_id(id);
                }
                if let Some(kind) = interaction_type {
                    event = event.interaction_type(kind);
                }
                if let Some(id) = interaction_id {
                    event = event.interaction_id(id);
                }
                within(sdk.analytics().track(event)).await?;
            }
            Action::Identifiers { add, remove } => {
                let mut editor = sdk.analytics().associated_identifiers().edit();
                for (key, value) in add {
                    editor = editor.add(key, value);
                }
                for key in remove {
                    editor = editor.remove(key);
                }
                within(editor.apply()).await?;
            }
            Action::FlagGet(name) => {
                let flag = within(sdk.feature_flags().get(name)).await?;
                return Ok(Some(format!(
                    "exists {}, eligible {}",
                    flag.exists, flag.eligible
                )));
            }
            Action::FlagInteraction(name) => {
                let flag = within(sdk.feature_flags().get(name)).await?;
                within(sdk.feature_flags().track_interaction(&flag)).await?;
            }
            Action::PreferenceCenterList => {
                let centers = within(sdk.preference_centers().list()).await?;
                return Ok(Some(format!("{} preference centers", centers.len())));
            }
            Action::PreferenceCenterGet(id) => {
                let center = within(sdk.preference_centers().get(id)).await?;
                let found = if center.is_some() {
                    "found"
                } else {
                    "not there"
                };
                return Ok(Some(found.to_owned()));
            }
            Action::Wait(time) => tokio::time::sleep(*time).await,
            Action::WaitFor { what, timeout } => return self.wait_for(*what, *timeout).await,
            Action::Window => {}
        }
        Ok(None)
    }

    fn enabled(&self) -> String {
        let enabled = self.airship.privacy().enabled();
        if enabled.is_empty() {
            return "nothing is enabled".to_owned();
        }
        let names: Vec<&str> = enabled.iter().map(|feature| feature.as_str()).collect();
        format!("enabled: {}", names.join(", "))
    }

    async fn wait_for(&mut self, what: Awaited, limit: Duration) -> Result<Option<String>, String> {
        let begun = Instant::now();
        let is_there = || match what {
            Awaited::Idle => self.is_quiet(QUIET, begun),
            Awaited::Scene => self.stage.is_occupied(),
            Awaited::NoScene => !self.stage.is_occupied(),
        };
        if until(limit, is_there).await {
            let on_stage = self.stage.up().join(", ");
            return Ok((what == Awaited::Scene).then(|| format!("on stage: {on_stage}")));
        }
        let ms = limit.as_millis();
        Err(match what {
            Awaited::Idle => not_idle(limit, self.recorder.in_flight()),
            Awaited::NoScene => format!(
                "an in-app message was still up after {ms} ms: {}",
                self.stage.up().join(", ")
            ),
            Awaited::Scene => {
                self.look().await;
                format!(
                    "no in-app message came up within {ms} ms ({})",
                    self.states()
                )
            }
        })
    }

    /// Whether no request is in flight and none started or ended for `time`. The time counts
    /// from `since` at the earliest, so that what was set off just before is seen leaving.
    fn is_quiet(&self, time: Duration, since: Instant) -> bool {
        let quiet = self.recorder.quiet();
        quiet.is_some_and(|quiet| quiet.min(since.elapsed()) >= time)
    }

    /// Waits until what a step set off has left the SDK and has its answer.
    async fn follow(&self) {
        let begun = Instant::now();
        until(FOLLOW_LIMIT, || self.is_quiet(FOLLOW, begun)).await;
    }

    /// Where the schedules stand, for the reader who wonders why nothing came up.
    fn states(&self) -> String {
        let known: Vec<&Schedule> = self.schedules.iter().filter(|it| it.is_in_engine).collect();
        if known.is_empty() {
            return "the engine of the SDK has no schedule".to_owned();
        }
        let states: BTreeSet<&str> = known.iter().map(|it| state_name(it.state)).collect();
        let counted = states.into_iter().map(|state| {
            let count = known.iter().filter(|it| state_name(it.state) == state);
            format!("{} {state}", count.count())
        });
        format!("schedules: {}", counted.collect::<Vec<_>>().join(", "))
    }

    /// Notes how far each schedule got and what the embedded views hold.
    async fn look(&mut self) {
        let asked = tokio::time::timeout(LOOK_LIMIT, self.airship.in_app().schedules()).await;
        if let Ok(Ok(statuses)) = asked {
            for schedule in &mut self.schedules {
                schedule.is_in_engine = false;
            }
            for status in statuses {
                self.listed.insert(status.id.clone());
                let known = self.schedules.iter().position(|it| it.id == status.id);
                let at = known.unwrap_or(self.schedules.len());
                if known.is_none() {
                    self.schedules.push(Schedule::first_seen(&status));
                }
                self.schedules[at].update(status);
            }
        }
        let answers = self.recorder.listings();
        if answers.len() != self.places.0 {
            self.places = (answers.len(), project::read(&answers).embedded_ids());
        }
        for place in &self.places.1 {
            let shelf = self.airship.embedded().messages(place);
            for held in shelf.borrow().iter() {
                let message = &held.message;
                let is_same =
                    |it: &Embedded| it.embedded_id == *place && it.id == message.details.id;
                if self.embedded.iter().any(is_same) {
                    continue;
                }
                self.embedded.push(Embedded {
                    t_ms: self.watch.ms(),
                    embedded_id: place.clone(),
                    id: message.details.id.clone(),
                    name: message.details.name.clone(),
                    display_type: message.message.display_type,
                    priority: message.priority,
                });
            }
        }
    }
}

impl Schedule {
    fn first_seen(status: &ScheduleStatus) -> Self {
        Self {
            id: status.id.clone(),
            name: None,
            group: None,
            state: status.state,
            states_seen: Vec::new(),
            execution_count: 0,
            priority: 0,
            is_listed: false,
            is_in_engine: false,
        }
    }

    fn update(&mut self, status: ScheduleStatus) {
        if !self.states_seen.contains(&status.state) {
            self.states_seen.push(status.state);
        }
        self.name = status.name;
        self.group = status.group;
        self.state = status.state;
        self.execution_count = status.execution_count;
        self.priority = status.priority;
        self.is_listed = status.is_listed;
        self.is_in_engine = true;
    }
}

/// The name of a state as `result.json` has it.
pub fn state_name(state: ScheduleState) -> &'static str {
    match state {
        ScheduleState::Idle => "idle",
        ScheduleState::Triggered => "triggered",
        ScheduleState::Prepared => "prepared",
        ScheduleState::Executing => "executing",
        ScheduleState::Paused => "paused",
        ScheduleState::Finished => "finished",
    }
}

impl Served {
    fn of(project: &Project) -> Self {
        let messages = project
            .automations
            .iter()
            .filter(|it| it.can_display.is_some());
        let (shown, unshown): (Vec<_>, Vec<_>) =
            messages.partition(|it| it.can_display == Some(true));
        Self {
            remote_data_answers: project.listings.len(),
            app_answers: project.app_answers(),
            automations: project.automations.len(),
            messages: shown.len() + unshown.len(),
            can_display: shown.len(),
            cannot_display: unshown
                .into_iter()
                .map(|it| Unshown {
                    id: it.id.clone(),
                    name: it.name.clone(),
                    why: it.why_not.clone().unwrap_or_default(),
                })
                .collect(),
        }
    }
}

/// Where the SDK keeps its state during a run.
enum Home {
    /// The directory that the caller named. It stays.
    Kept(PathBuf),
    /// A directory of this run only: a fresh install.
    Fresh(tempfile::TempDir),
}

impl Home {
    fn open(storage: Option<&Path>) -> Result<Self, String> {
        match storage {
            Some(dir) => {
                let created = create_dir(dir);
                created.map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
                Ok(Self::Kept(dir.to_owned()))
            }
            None => {
                let dir = tempfile::Builder::new().prefix("live-check-").tempdir();
                let dir = dir.map_err(|error| format!("cannot make a directory: {error}"))?;
                Ok(Self::Fresh(dir))
            }
        }
    }

    fn dir(&self) -> &Path {
        match self {
            Self::Kept(dir) => dir,
            Self::Fresh(dir) => dir.path(),
        }
    }

    /// Removes a fresh install. The SDK may take a moment to let go of its files.
    async fn close(self) -> Install {
        let dir = match self {
            Self::Kept(dir) => {
                return Install {
                    kept: true,
                    dir: Some(dir.display().to_string()),
                    left_on_disk: None,
                };
            }
            Self::Fresh(dir) => dir,
        };
        let is_gone = || match fs::remove_dir_all(dir.path()) {
            Ok(()) => true,
            Err(_) => !dir.path().exists(),
        };
        let is_removed = until(RELEASE_LIMIT, is_gone).await;
        Install {
            kept: false,
            dir: None,
            left_on_disk: (!is_removed).then(|| dir.path().display().to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn nothing_begins_after_the_stop() {
        for _ in 0..20 {
            let mut has_begun = false;
            let work = async { has_begun = true };
            let done = unless(pin!(std::future::ready(())), work).await;
            assert_eq!((done, has_begun), (None, false));
        }
    }

    #[test]
    fn a_wait_for_idle_that_runs_out_says_what_was_in_the_way() {
        let limit = Duration::from_millis(1500);

        assert_eq!(
            not_idle(limit, 0),
            "the SDK was not idle within 1500 ms: it went on sending requests"
        );
        assert_eq!(
            not_idle(limit, 1),
            "the SDK was not idle within 1500 ms: 1 request is without an answer"
        );
        assert_eq!(
            not_idle(limit, 2),
            "the SDK was not idle within 1500 ms: 2 requests are without an answer"
        );
    }
}
