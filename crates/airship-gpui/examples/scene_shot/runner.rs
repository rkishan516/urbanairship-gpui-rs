//! Runs the steps of a flow in the window and writes down what happened.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use airship_core::{ReqwestTransport, Runtime};
use airship_gpui::{
    AirshipLayer, Config, EmbeddedView,
    layout::model::AirshipLayout,
    scene_view::{
        self, FocusRing, HostStyle, SceneOptions, SceneServices, SceneView, SceneViewEvent,
    },
    ui::{self, ImageLoader},
};
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, QuitMode,
    ScrollDelta, ScrollEvent, Window, point, px,
};
use serde_json::{Value, json};

use crate::{
    args::{Args, Scheme, Source},
    flow::{Awaited, ConfigUse, Drag, Flow, Key, Op, Spot, Step, Target, WindowOp},
    images::{self, Activity, Fetches, Watched},
    outputs,
    pictures::{Pictures, address},
    result::{
        Given, Opened, RUNNER, RunResult, Scale, SceneEventRecord, SentAtEnd, Shot, StepResult,
        without,
    },
    scene_file::{SceneFile, Shape},
    sdk::{self, Session},
    shot,
    stage::{self, Content, Place, Stage},
    tree::{self, Located, Node, TextStyle, Tree, UiaDump},
    uia,
};

/// Every step did what it says, or was left out because the run has no SDK. An SDK has also sent
/// what it had queued.
pub const DONE: u8 = 0;
/// Something of that failed. `result.json` says what.
pub const STEP_FAILED: u8 = 1;
/// The run did not start. There is no `result.json`, and the reason is on standard error.
pub const REFUSED: u8 = 2;

/// How often a `wait_for` looks again.
const POLL: Duration = Duration::from_millis(50);
const NO_SDK: &str = "a scene file is drawn without the SDK, so this step has nothing to do";

/// Everything a run needs, read before a window opens.
pub struct Plan {
    args: Args,
    flow: Flow,
    subject: Subject,
    /// What the scene file says about its labels, for the trees.
    styles: Vec<TextStyle>,
    /// What the dropdowns of the scene show while nothing is chosen.
    placeholders: Vec<String>,
    pictures: Arc<Pictures>,
    helper: PathBuf,
}

enum Subject {
    /// A scene file, drawn without the SDK.
    Scene {
        layout: Arc<AirshipLayout>,
        shape: Shape,
    },
    /// Whatever the SDK shows with this configuration.
    Mock(Box<Config>),
}

impl Plan {
    /// `environment` answers for the `${NAME}` values of the flow.
    pub fn read(args: Args, environment: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let read = |file: &Path| {
            std::fs::read_to_string(file)
                .map_err(|error| format!("{} cannot be read: {error}", file.display()))
        };
        outputs::remove_earlier(&args.out)?;
        let dark = args.color_scheme == Scheme::Dark;
        let read_scene = |file: &Path| {
            SceneFile::parse(&read(file)?).map_err(|reason| format!("{}: {reason}", file.display()))
        };
        let read_flow = |config| match &args.flow {
            Some(file) => Flow::parse(&read(file)?, config, environment)
                .map_err(|error| format!("{}: {error}", file.display())),
            None => Ok(Flow::for_scene()),
        };
        let (subject, styles, placeholders, flow) = match &args.source {
            Source::Scene(file) => {
                let scene = read_scene(file)?;
                let styles = scene.text_styles(dark);
                let placeholders = scene.dropdown_placeholders();
                let subject = Subject::Scene {
                    layout: Arc::new(scene.layout),
                    shape: scene.shape,
                };
                (
                    subject,
                    styles,
                    placeholders,
                    read_flow(ConfigUse::Ignored)?,
                )
            }
            Source::Mock(mock) => {
                let flow = read_flow(ConfigUse::Required)?;
                let settings = flow
                    .config
                    .as_ref()
                    .ok_or("--mock needs a flow with a config")?;
                let subject = Subject::Mock(Box::new(sdk::config(settings, mock)?));
                let (styles, placeholders) = match &args.styles_from {
                    Some(file) => {
                        let scene = read_scene(file)?;
                        (scene.text_styles(dark), scene.dropdown_placeholders())
                    }
                    None => Default::default(),
                };
                (subject, styles, placeholders, flow)
            }
        };
        let pictures = Arc::new(Pictures::read(&args.pictures)?);
        let helper = args.uia_helper.clone().unwrap_or_else(uia::default_script);
        if let Some(reason) = uia::unusable(&helper) {
            return Err(reason);
        }
        std::fs::create_dir_all(&args.out)
            .map_err(|error| format!("{} cannot be made: {error}", args.out.display()))?;
        Ok(Self {
            args,
            flow,
            subject,
            styles,
            placeholders,
            pictures,
            helper,
        })
    }
}

/// Opens the window, runs the flow, writes `result.json` and closes the window again.
pub fn run(plan: Plan) -> u8 {
    let code = Rc::new(Cell::new(STEP_FAILED));
    let exit = code.clone();
    gpui_platform::application()
        // The SDK sends its last reports after the window has closed.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            scene_view::init(cx);
            cx.spawn(async move |cx| {
                exit.set(perform(plan, cx).await);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    code.get()
}

async fn perform(plan: Plan, cx: &mut AsyncApp) -> u8 {
    let config = plan.flow.config.as_ref();
    let token = config
        .map(|config| config.token.clone())
        .unwrap_or_default();
    let secrets = [token.as_str()];
    let complain = |reason: String| eprintln!("scene_shot: {}", without(&reason, &secrets));

    let reader = start_reader(&plan, cx).await;
    let mut run = match Run::open(plan, reader, cx).await {
        Ok(run) => run,
        Err(reason) => {
            complain(reason);
            return REFUSED;
        }
    };
    let (steps, stopped) = run.steps(cx).await;
    let end = run.end(cx).await;
    let code = exit_code(&steps, end.as_ref());
    let file = run.plan.args.out.join(outputs::RESULT);
    let hide_urls = run.plan.args.hide_urls;
    let result = run.into_result(steps, stopped, end);
    for failure in result.failures(&secrets, hide_urls) {
        complain(failure);
    }
    if let Err(error) = std::fs::write(&file, result.to_json(&secrets, hide_urls)) {
        complain(format!("{} could not be written: {error}", file.display()));
        return STEP_FAILED;
    }
    code
}

/// The script that reads the tree, or why it did not start. The steps that need it say so then.
async fn start_reader(plan: &Plan, cx: &mut AsyncApp) -> SharedReader {
    let is_needed = |step: &Step| matches!(&step.op, Op::Window(op) if op.reads_the_tree());
    let reader = if plan.flow.steps.iter().any(is_needed) {
        let script = plan.helper.clone();
        cx.background_executor()
            .spawn(async move { uia::Reader::start(&script) })
            .await
    } else {
        Err("no step needs the tree".into())
    };
    Arc::new(Mutex::new(reader))
}

/// What the scenes in the window told their host so far, and what the SDK asked of the app.
struct Watch {
    started: Instant,
    events: Vec<SceneEventRecord>,
    on_screen: BTreeSet<u64>,
    /// Why a scene was never drawn, if so.
    not_displayable: Option<String>,
}

impl Watch {
    fn new(started: Instant) -> Self {
        Self {
            started,
            events: Vec::new(),
            on_screen: BTreeSet::new(),
            not_displayable: None,
        }
    }

    fn is_on_screen(&self) -> bool {
        !self.on_screen.is_empty()
    }

    fn note(&mut self, event: &'static str, detail: Value) {
        self.events.push(SceneEventRecord {
            t_ms: self.started.elapsed().as_millis() as u64,
            event,
            detail,
        });
    }

    /// The scene is gone. One that did not say so itself was taken off by the SDK, or its window
    /// closed.
    fn release(&mut self, scene: u64) {
        if self.on_screen.remove(&scene) {
            self.note("removed", json!({}));
        }
    }

    /// Writes the event down. Answers whether the scene has left the window with it.
    fn hear(&mut self, scene: u64, event: &SceneViewEvent) -> bool {
        let (name, detail) = match event {
            SceneViewEvent::Displayed => {
                self.on_screen.insert(scene);
                ("displayed", json!({}))
            }
            SceneViewEvent::NotDisplayable(reason) => {
                self.not_displayable = Some(reason.to_string());
                ("not_displayable", json!({"reason": reason.to_string()}))
            }
            SceneViewEvent::Report { report, .. } => (
                "report",
                json!({"type": report.event_type(), "body": report.body()}),
            ),
            SceneViewEvent::RunActions { actions, .. } => {
                ("run_actions", json!({"actions": actions}))
            }
            SceneViewEvent::SetAttributes(changes) => {
                ("set_attributes", json!({"count": changes.len()}))
            }
            SceneViewEvent::RegisterChannels(channels) => {
                ("register_channels", json!({"count": channels.len()}))
            }
            SceneViewEvent::OpenUrl(url) => ("open_url", json!({"url": url})),
            SceneViewEvent::Dismissed { cancel } => {
                self.on_screen.remove(&scene);
                ("dismissed", json!({"cancel": cancel}))
            }
        };
        self.note(name, detail);
        matches!(
            event,
            SceneViewEvent::Dismissed { .. } | SceneViewEvent::NotDisplayable(_)
        )
    }
}

/// Follows every scene that the SDK draws, from the moment it makes the view.
fn follow_scenes(watch: &Rc<RefCell<Watch>>, services: Rc<dyn SceneServices>, cx: &App) {
    let watch = watch.clone();
    cx.observe_new::<SceneView>(move |view, _, cx| {
        let scene = cx.entity_id().as_u64();
        // The view says this to its host before a subscription that starts here takes effect.
        if let Err(reason) = scene_view::can_display_in(
            view.state().layout(),
            view.state().environment(),
            "",
            &*services,
        ) {
            let event = SceneViewEvent::NotDisplayable(reason);
            watch.borrow_mut().hear(scene, &event);
        }
        let (heard, released) = (watch.clone(), watch.clone());
        cx.subscribe_self(move |_, event, _| {
            heard.borrow_mut().hear(scene, event);
        })
        .detach();
        cx.on_release(move |_, _| released.borrow_mut().release(scene))
            .detach();
    })
    .detach();
}

/// What a scene gets from an app that sets nothing but the style of its page.
struct Services {
    images: ImageLoader,
    style: HostStyle,
}

fn style_of(args: &Args) -> HostStyle {
    let ring = args.button_ring.map(|ring| FocusRing::Solid {
        width: px(ring.width),
        color: stage::opaque(ring.color).into(),
        offset: px(ring.offset),
    });
    HostStyle {
        button_focus_ring: ring.unwrap_or_default(),
        scheme: Some(match args.color_scheme {
            Scheme::Light => ui::Scheme::Light,
            Scheme::Dark => ui::Scheme::Dark,
        }),
        ..HostStyle::default()
    }
}

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        self.images.clone()
    }

    fn host_style(&self, _: &Window, _: &App) -> HostStyle {
        self.style
    }
}

enum Outcome {
    /// With something worth knowing about how it went, if there is.
    Done(Option<String>),
    Skipped(&'static str),
    Failed(String),
}

impl From<Result<Option<String>, String>> for Outcome {
    fn from(result: Result<Option<String>, String>) -> Self {
        match result {
            Ok(note) => Self::Done(note),
            Err(error) => Self::Failed(error),
        }
    }
}

type SharedReader = Arc<Mutex<Result<uia::Reader, String>>>;

struct Run {
    plan: Plan,
    reader: SharedReader,
    /// `None` when the run draws a scene file.
    session: Option<Session>,
    window: AnyWindowHandle,
    watch: Rc<RefCell<Watch>>,
    activity: Arc<Activity>,
    fetches: Fetches,
    shots: Vec<Shot>,
    display_scale: f32,
}

impl Run {
    async fn open(plan: Plan, reader: SharedReader, cx: &mut AsyncApp) -> Result<Self, String> {
        let Args {
            viewport,
            background,
            ..
        } = plan.args;
        let style = style_of(&plan.args);
        let font = plan.args.font.clone();
        let watch = Rc::new(RefCell::new(Watch::new(Instant::now())));
        let activity = Arc::new(Activity::default());
        let fetches = Fetches::default();
        let transport =
            ReqwestTransport::new().map_err(|error| format!("requests cannot be sent: {error}"))?;
        let transport = Arc::new(Watched {
            inner: Arc::new(transport),
            activity: activity.clone(),
            log: fetches.clone(),
            mock: match &plan.args.source {
                Source::Scene(_) => None,
                Source::Mock(url) => Some(url.clone()),
            },
            pictures: plan.pictures.clone(),
        });
        let runtime =
            Runtime::new().map_err(|error| format!("images cannot be loaded: {error}"))?;
        let cache = plan.args.image_cache.clone();
        let services: Rc<dyn SceneServices> = Rc::new(Services {
            images: images::loader(
                runtime,
                transport.clone(),
                cache,
                plan.pictures.clone(),
                fetches.clone(),
            ),
            style,
        });
        let session = match &plan.subject {
            Subject::Scene { .. } => None,
            Subject::Mock(config) => {
                let config = Config::clone(config);
                let started = watch.borrow().started;
                let asked = {
                    let watch = watch.clone();
                    move |what, detail| watch.borrow_mut().note(what, detail)
                };
                let session = cx.update(|cx| {
                    follow_scenes(&watch, services.clone(), cx);
                    Session::start(config, transport, style, started, asked, cx)
                })?;
                Some(session)
            }
        };

        let options = cx.update(|cx| stage::window_options(viewport, cx));
        let display_scale = Rc::new(Cell::new(1.0));
        let seen_scale = display_scale.clone();
        let handle = cx
            .open_window(options, move |window, cx| {
                seen_scale.set(window.scale_factor());
                cx.new(|_| Stage::new(background, font))
            })
            .await
            .map_err(|error| format!("the window did not open: {error}"))?;
        let stage = handle
            .entity(cx)
            .map_err(|error| format!("the window did not open: {error}"))?;
        // Not the typed handle: an update through it holds the stage, which a draw needs.
        let window: AnyWindowHandle = handle.into();

        match &plan.subject {
            Subject::Mock(_) => window
                .update(cx, |_, window, cx| {
                    let layer = cx.new(|cx| AirshipLayer::new(window, cx));
                    let embedded = plan.args.embedded.clone().map(|place| {
                        let view = cx.new(|cx| EmbeddedView::new(&place.id, window, cx));
                        (place, view)
                    });
                    let content = Content::Layer { layer, embedded };
                    stage.update(cx, |stage, cx| stage.show(content, cx));
                })
                .map_err(|error| format!("the window closed: {error}"))?,
            Subject::Scene { layout, .. } => {
                let (layout, watch) = (layout.clone(), watch.clone());
                window
                    .update(cx, |_, window, cx| {
                        let options = SceneOptions::new("scene_shot", window);
                        let place = Place::of(&layout.presentation);
                        let view =
                            cx.new(|cx| SceneView::new(layout, options, services, window, cx));
                        let on_stage = stage.clone();
                        cx.subscribe(&view, move |_, event: &SceneViewEvent, cx| {
                            if watch.borrow_mut().hear(0, event) {
                                on_stage.update(cx, |stage, cx| stage.show(Content::Empty, cx));
                            }
                        })
                        .detach();
                        let content = Content::Scene { view, place };
                        stage.update(cx, |stage, cx| stage.show(content, cx));
                    })
                    .map_err(|error| format!("the window closed: {error}"))?;
            }
        }
        Ok(Self {
            plan,
            reader,
            session,
            window,
            watch,
            activity,
            fetches,
            shots: Vec::new(),
            display_scale: display_scale.get(),
        })
    }

    /// The results of the steps that ran, and why the run ended early if it did.
    async fn steps(&mut self, cx: &mut AsyncApp) -> (Vec<StepResult>, Option<String>) {
        let steps = self.plan.flow.steps.clone();
        let mut results = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let begun = Instant::now();
            let outcome = self.step(&step.op, cx).await;
            let mut result = StepResult {
                index,
                op: step.name.clone(),
                ms: begun.elapsed().as_millis() as u64,
                ..StepResult::default()
            };
            match outcome {
                Outcome::Done(note) => (result.ok, result.note) = (true, note),
                Outcome::Skipped(why) => {
                    (result.ok, result.skipped, result.note) = (true, true, Some(why.into()));
                }
                Outcome::Failed(error) => result.error = Some(error),
            }
            let has_stopped = !result.ok && step.required;
            results.push(result);
            if has_stopped {
                let name = &step.name;
                return (
                    results,
                    Some(format!(
                        "step {index} ({name}) failed, and the run needs it"
                    )),
                );
            }
        }
        (results, None)
    }

    async fn step(&mut self, op: &Op, cx: &mut AsyncApp) -> Outcome {
        match op {
            Op::Window(op) => self.in_the_window(op, cx).await.into(),
            Op::Sdk(op) => match &mut self.session {
                Some(session) => session.call(op).await.into(),
                None => Outcome::Skipped(NO_SDK),
            },
        }
    }

    /// Ends a run with the SDK as the end of an app does: the window closes, then the SDK sends
    /// what it still has.
    async fn end(&self, cx: &mut AsyncApp) -> Option<SentAtEnd> {
        let session = self.session.as_ref()?;
        session.hold_messages();
        self.in_window(cx, |window, _| window.remove_window()).ok();
        Some(session.end().await)
    }

    async fn in_the_window(
        &mut self,
        op: &WindowOp,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        match op {
            WindowOp::Wait { ms } => {
                let time = Duration::from_millis(*ms);
                cx.background_executor().timer(time).await;
                Ok(None)
            }
            WindowOp::WaitFor { what, timeout_ms } => self.wait_for(*what, *timeout_ms, cx).await,
            WindowOp::Shot { name } => self.shot(name, cx).await,
            WindowOp::Click(Target::Text { text, index }) => self.click(text, *index, cx).await,
            WindowOp::Click(Target::At(at)) => {
                let at = place(*at);
                self.in_window(cx, move |window, cx| press(window, cx, at))?;
                Ok(None)
            }
            WindowOp::Drag(drag) => self.drag(drag, cx).await,
            WindowOp::Wheel { at, dx, dy } => {
                let turn = [pointer_at(place(*at), None), wheel(place(*at), (*dx, *dy))];
                self.in_window(cx, move |window, cx| hand_in(window, cx, turn))?;
                Ok(None)
            }
            WindowOp::Type { label, text } => self.type_into(label, text, cx).await,
            WindowOp::Key { key } => self.key(*key, cx),
        }
    }

    async fn wait_for(
        &self,
        what: Awaited,
        timeout_ms: u64,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            let is_there = {
                let watch = self.watch.borrow();
                match what {
                    Awaited::Scene => match &watch.not_displayable {
                        Some(reason) => return Err(format!("the scene cannot be drawn: {reason}")),
                        None => watch.is_on_screen(),
                    },
                    Awaited::NoScene => !watch.is_on_screen(),
                    Awaited::Idle => self.activity.is_idle(),
                }
            };
            if is_there {
                return Ok(None);
            }
            if Instant::now() >= deadline {
                let awaited = match what {
                    Awaited::Scene => "no scene came on screen",
                    Awaited::NoScene => "the scene was still on screen",
                    Awaited::Idle => "requests were still under way",
                };
                let standing = match &self.session {
                    Some(session) if what == Awaited::Scene => {
                        format!("; {}", session.standing().await)
                    }
                    _ => String::new(),
                };
                return Err(format!("{awaited} after {timeout_ms} ms{standing}"));
            }
            cx.background_executor().timer(POLL).await;
        }
    }

    async fn shot(&mut self, name: &str, cx: &mut AsyncApp) -> Result<Option<String>, String> {
        let mut shot = Shot {
            name: name.to_owned(),
            png: None,
            tree: None,
            tree_nodes: 0,
            error: None,
        };
        let outcome = self.take(&mut shot, cx).await;
        shot.error = outcome.as_ref().err().cloned();
        self.shots.push(shot);
        outcome
    }

    /// The picture first, so that a tree that cannot be read still leaves the picture.
    async fn take(&self, shot: &mut Shot, cx: &mut AsyncApp) -> Result<Option<String>, String> {
        let Args {
            viewport,
            background,
            ref out,
            ..
        } = self.plan.args;
        let take =
            move |window: &mut Window, cx: &mut App| shot::take(window, cx, viewport, background);
        let picture = self.in_window(cx, take)??;
        let png = outputs::picture(&shot.name);
        shot::save(&picture.image, &out.join(&png))?;
        shot.png = Some(png);

        let dump = self.read_tree(cx).await?;
        let same_moment = dump.unreadable == 0 && self.in_window(cx, take)?? == picture;
        let page_font = self.plan.args.font.as_ref().map(|font| font.family.clone());
        let mut styles = self.plan.styles.clone();
        self.in_window(cx, |window, _| {
            for style in &mut styles {
                style.rows = shot::rows_of(style, page_font.as_deref(), window);
            }
        })?;
        let tree = Tree::build(
            viewport,
            &dump,
            &picture.quads,
            &picture.glyphs,
            &styles,
            background,
            same_moment,
        )?;
        let file = outputs::tree(&shot.name);
        let text = serde_json::to_string_pretty(&tree)
            .map_err(|error| format!("the tree could not be written: {error}"))?;
        std::fs::write(out.join(&file), text + "\n")
            .map_err(|error| format!("{file} could not be written: {error}"))?;
        shot.tree = Some(file);
        shot.tree_nodes = tree.nodes.len();
        if self.watch.borrow().is_on_screen() && !tree.nodes.iter().any(Node::shows_the_scene) {
            return Err("a scene is on screen, and nothing of it is on show".into());
        }
        Ok((!same_moment).then(|| {
            "the window changed while the geometry was read, so the tree may be of a later \
             moment than the picture"
                .into()
        }))
    }

    async fn click(
        &self,
        text: &str,
        index: usize,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        let located = self.locate(cx).await?;
        let target = tree::click_target(&located, text, index)?;
        let at = middle(target)?;
        self.in_window(cx, move |window, cx| press(window, cx, at))?;
        Ok((!target.enabled).then(|| "the control says that it is disabled".into()))
    }

    /// Every event is due at its own time after the press, so one that comes late does not hold
    /// up the others.
    async fn drag(&self, drag: &Drag, cx: &mut AsyncApp) -> Result<Option<String>, String> {
        let mut at = place(drag.from);
        let start = [pointer_at(at, None), button_down(at)];
        self.in_window(cx, move |window, cx| hand_in(window, cx, start))?;
        let pressed = Instant::now();
        let mut latest = Duration::ZERO;
        for &(to, due) in &drag.moves {
            at = place(to);
            latest = latest.max(reach(pressed + due, cx).await);
            let step = [pointer_at(at, Some(MouseButton::Left))];
            self.in_window(cx, move |window, cx| hand_in(window, cx, step))?;
        }
        latest = latest.max(reach(pressed + drag.release, cx).await);
        self.in_window(cx, move |window, cx| hand_in(window, cx, [button_up(at)]))?;
        let late = latest.as_millis();
        Ok(Some(format!("its events came at most {late} ms late")))
    }

    async fn type_into(
        &self,
        label: &str,
        text: &str,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        let located = self.locate(cx).await?;
        let at = middle(tree::input_target(&located, label)?)?;
        let keys: Vec<Keystroke> = text.chars().map(keystroke_of).collect();
        self.in_window(cx, move |window, cx| {
            press(window, cx, at);
            // The input takes text from the frame that is drawn after it got the focus.
            shot::draw_at_scale_one(window, cx);
        })?;
        let mut lost = 0;
        for key in keys {
            // The scene learns of an edit when the update ends. A second key in the same update
            // would redraw the input with the text from before the first.
            let is_taken =
                self.in_window(cx, move |window, cx| window.dispatch_keystroke(key, cx))?;
            lost += usize::from(!is_taken);
        }
        match lost {
            0 => Ok(None),
            lost => Err(format!(
                "{lost} of {} characters were not taken by anything in the window",
                text.chars().count()
            )),
        }
    }

    fn key(&self, key: Key, cx: &mut AsyncApp) -> Result<Option<String>, String> {
        let (name, typed) = match key {
            Key::Escape => ("escape", None),
            Key::Enter => ("enter", None),
            Key::Tab => ("tab", None),
            Key::ArrowLeft => ("left", None),
            Key::ArrowRight => ("right", None),
            Key::Space => ("space", Some(" ")),
        };
        let keystroke = Keystroke {
            modifiers: Modifiers::default(),
            key: name.into(),
            key_char: typed.map(str::to_owned),
        };
        let is_taken = self.in_window(cx, move |window, cx| strike(window, cx, keystroke))?;
        Ok((!is_taken).then(|| "nothing in the window took the key".into()))
    }

    async fn locate(&self, cx: &mut AsyncApp) -> Result<Vec<Located>, String> {
        self.in_window(cx, shot::draw_at_scale_one)?;
        let dump = self.read_tree(cx).await?;
        tree::locate(&dump, self.plan.args.viewport)
    }

    async fn read_tree(&self, cx: &mut AsyncApp) -> Result<UiaDump, String> {
        let reader = self.reader.clone();
        let mut dump = cx
            .background_executor()
            .spawn(async move {
                let mut reader = reader.lock().unwrap_or_else(PoisonError::into_inner);
                reader.as_mut().map_err(|error| error.clone())?.read()
            })
            .await?;
        dump.tell_placeholders(&self.plan.placeholders);
        Ok(dump)
    }

    fn in_window<R>(
        &self,
        cx: &mut AsyncApp,
        act: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> Result<R, String> {
        self.window
            .update(cx, |_, window, cx| act(window, cx))
            .map_err(|error| format!("the window is gone: {error}"))
    }

    fn into_result(
        self,
        steps: Vec<StepResult>,
        stopped: Option<String>,
        sent_at_end: Option<SentAtEnd>,
    ) -> RunResult {
        let Args {
            source,
            viewport,
            background: [red, green, blue],
            color_scheme,
            ..
        } = self.plan.args;
        let shape = match &self.plan.subject {
            Subject::Scene { shape, .. } => Some(shape.name()),
            Subject::Mock(_) => None,
        };
        let source = match source {
            Source::Scene(file) => json!({"scene": file.to_string_lossy(), "shape": shape}),
            Source::Mock(url) => json!({"mock": url.as_str()}),
        };
        let (saved, delegate_calls) = self
            .session
            .as_ref()
            .map(Session::record)
            .unwrap_or_default();
        let watch = self.watch.borrow();
        let opened = opened(&watch.events, self.session.is_some());
        let fetched = self.fetches.lock().unwrap_or_else(PoisonError::into_inner);
        let given = self.plan.args.pictures.iter().map(|picture| Given {
            url: picture.url.to_string(),
            file: picture.file.to_string_lossy().into_owned(),
            asked: fetched
                .iter()
                .filter(|it| it.from_file && address(&it.url).as_ref() == Some(&picture.url))
                .count(),
        });
        RunResult {
            pictures: given.collect(),
            flow: self.plan.flow.name,
            runner: RUNNER,
            steps,
            saved,
            delegate_calls,
            source,
            viewport: json!(viewport),
            embedded: self.plan.args.embedded,
            background: format!("#{red:02x}{green:02x}{blue:02x}"),
            color_scheme: color_scheme.name(),
            scale: Scale {
                display: self.display_scale,
                picture: 1.0,
                method: shot::METHOD,
            },
            shots: self.shots,
            opened,
            scene_events: watch.events.clone(),
            fetched: fetched.clone(),
            stopped,
            sent_at_end,
        }
    }
}

/// What the program ends with.
fn exit_code(steps: &[StepResult], end: Option<&SentAtEnd>) -> u8 {
    if steps.iter().all(|step| step.ok) && end.is_none_or(|end| end.ok) {
        DONE
    } else {
        STEP_FAILED
    }
}

/// The addresses among what happened. With the SDK, a link is an event of the scene first and a
/// call of the app's hook after it, and the hook also gets the addresses of buttons.
fn opened(events: &[SceneEventRecord], has_sdk: bool) -> Vec<Opened> {
    let heard = if has_sdk { "app_open_url" } else { "open_url" };
    events
        .iter()
        .filter(|event| event.event == heard)
        .map(|event| Opened {
            t_ms: event.t_ms,
            url: event.detail["url"].as_str().unwrap_or_default().to_owned(),
            target: None,
        })
        .collect()
}

fn middle(target: &Located) -> Result<Point<Pixels>, String> {
    target
        .rect
        .map(|rect| place(rect.center()))
        .ok_or_else(|| format!("\"{}\" has no rectangle to click on", target.text))
}

fn place((x, y): Spot) -> Point<Pixels> {
    point(px(x as f32), px(y as f32))
}

/// Waits until `moment`. Answers how long it was over by then.
async fn reach(moment: Instant, cx: &AsyncApp) -> Duration {
    let left = moment.saturating_duration_since(Instant::now());
    cx.background_executor().timer(left).await;
    moment.elapsed()
}

/// A click of the left button.
fn press(window: &mut Window, cx: &mut App, at: Point<Pixels>) {
    let click = [pointer_at(at, None), button_down(at), button_up(at)];
    hand_in(window, cx, click);
}

/// Presses a key and lets it go. The answer is whether something in the window took it. GPUI does
/// not tell whether the element with the focus wanted enter or space, so these count as taken.
fn strike(window: &mut Window, cx: &mut App, key: Keystroke) -> bool {
    shot::draw_at_scale_one(window, cx);
    let presses_a_button = matches!(key.key.as_str(), "enter" | "space");
    let may_be_heard = presses_a_button && window.focused(cx).is_some();
    let is_taken = window.dispatch_keystroke(key.clone(), cx);
    let release = PlatformInput::KeyUp(KeyUpEvent { keystroke: key });
    window.dispatch_event(release, cx);
    is_taken || may_be_heard
}

/// Gives the window these events from the inside: the pointer of the system stays where it is.
/// They meet the window as it is now, so it is drawn first.
fn hand_in(window: &mut Window, cx: &mut App, events: impl IntoIterator<Item = PlatformInput>) {
    shot::draw_at_scale_one(window, cx);
    for event in events {
        window.dispatch_event(event, cx);
    }
}

fn pointer_at(position: Point<Pixels>, pressed_button: Option<MouseButton>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button,
        modifiers: Modifiers::default(),
    })
}

fn button_down(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    })
}

fn button_up(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
    })
}

/// A browser counts how far the view moves over the content, GPUI how far the content moves.
fn wheel(position: Point<Pixels>, (dx, dy): (f64, f64)) -> PlatformInput {
    PlatformInput::Scroll(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(place((-dx, -dy))),
        ..ScrollEvent::default()
    })
}

fn keystroke_of(character: char) -> Keystroke {
    let key = match character {
        ' ' => "space".into(),
        other => other.to_lowercase().to_string(),
    };
    Keystroke {
        modifiers: Modifiers {
            shift: character.is_uppercase(),
            ..Modifiers::default()
        },
        key,
        key_char: Some(character.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, FocusHandle, InteractiveElement, IntoElement, Render, StatefulInteractiveElement,
        TestAppContext, div,
    };

    use super::*;

    fn names(watch: &Watch) -> Vec<&'static str> {
        watch.events.iter().map(|event| event.event).collect()
    }

    #[test]
    fn a_scene_is_on_screen_from_displayed_to_dismissed() {
        let mut watch = Watch::new(Instant::now());
        assert!(!watch.is_on_screen());

        assert!(!watch.hear(1, &SceneViewEvent::Displayed));
        assert!(watch.is_on_screen());
        assert!(!watch.hear(1, &SceneViewEvent::OpenUrl("https://example.com/".into())));
        assert!(
            watch.is_on_screen(),
            "a link that opens leaves the scene where it is"
        );

        assert!(watch.hear(1, &SceneViewEvent::Dismissed { cancel: true }));
        assert!(!watch.is_on_screen());
        assert_eq!(names(&watch), ["displayed", "open_url", "dismissed"]);
        assert_eq!(
            watch.events[1].detail,
            json!({"url": "https://example.com/"})
        );
        assert_eq!(watch.events[2].detail, json!({"cancel": true}));
    }

    #[test]
    fn an_address_that_was_opened_counts_once() {
        let mut watch = Watch::new(Instant::now());
        watch.hear(
            1,
            &SceneViewEvent::OpenUrl("https://example.com/link".into()),
        );
        let from_the_hook = |url| json!({"url": url, "clicked": true});
        watch.note("app_open_url", from_the_hook("https://example.com/link"));
        watch.note("app_open_url", from_the_hook("https://example.com/button"));

        let urls = |has_sdk| -> Vec<String> {
            opened(&watch.events, has_sdk)
                .into_iter()
                .map(|opened| opened.url)
                .collect()
        };
        assert_eq!(
            urls(true),
            ["https://example.com/link", "https://example.com/button"]
        );
        assert_eq!(urls(false), ["https://example.com/link"]);
    }

    #[test]
    fn a_window_with_two_scenes_is_occupied_until_both_have_left() {
        let mut watch = Watch::new(Instant::now());
        watch.hear(1, &SceneViewEvent::Displayed);
        watch.hear(2, &SceneViewEvent::Displayed);

        watch.hear(1, &SceneViewEvent::Dismissed { cancel: false });
        assert!(watch.is_on_screen(), "the second scene is still there");
        watch.hear(1, &SceneViewEvent::Dismissed { cancel: false });
        assert!(watch.is_on_screen(), "a scene leaves once");

        watch.hear(2, &SceneViewEvent::Dismissed { cancel: false });
        assert!(!watch.is_on_screen());
    }

    #[test]
    fn a_scene_that_goes_without_a_word_has_left_too() {
        let mut watch = Watch::new(Instant::now());
        watch.hear(1, &SceneViewEvent::Displayed);
        watch.hear(2, &SceneViewEvent::Displayed);
        watch.hear(1, &SceneViewEvent::Dismissed { cancel: false });

        watch.release(1);
        assert_eq!(names(&watch), ["displayed", "displayed", "dismissed"]);
        assert!(watch.is_on_screen());

        watch.release(2);
        assert!(!watch.is_on_screen());
        assert_eq!(
            names(&watch),
            ["displayed", "displayed", "dismissed", "removed"]
        );
    }

    #[test]
    fn a_run_ends_with_0_only_when_every_step_did_its_work_and_the_last_reports_left() {
        let step = |ok| StepResult {
            ok,
            ..StepResult::default()
        };
        let sent = |ok| SentAtEnd {
            ok,
            ms: 12,
            error: (!ok).then(|| "no answer".to_owned()),
        };

        assert_eq!(exit_code(&[step(true), step(true)], None), DONE);
        assert_eq!(exit_code(&[step(true)], Some(&sent(true))), DONE);
        assert_eq!(exit_code(&[step(true), step(false)], None), STEP_FAILED);
        assert_eq!(
            exit_code(&[step(true)], Some(&sent(false))),
            STEP_FAILED,
            "the record of the server lacks what was not sent"
        );
    }

    struct OneButton {
        focus: FocusHandle,
        pressed: Rc<Cell<u32>>,
    }

    impl Render for OneButton {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pressed = self.pressed.clone();
            let press = move |_: &_, _: &mut Window, _: &mut App| pressed.set(pressed.get() + 1);
            div().id("button").track_focus(&self.focus).on_click(press)
        }
    }

    #[gpui::test]
    fn enter_and_space_press_the_button_that_has_the_focus(cx: &mut TestAppContext) {
        let pressed = Rc::new(Cell::new(0));
        let count = pressed.clone();
        let window: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                OneButton { focus, pressed }
            })
            .into();
        let mut strike = |key: &'static str| {
            let key = Keystroke::parse(key).unwrap();
            window
                .update(cx, |_, window, cx| super::strike(window, cx, key))
                .unwrap()
        };

        assert_eq!((strike("left"), count.get()), (false, 0));
        assert_eq!((strike("enter"), count.get()), (true, 1));
        assert_eq!((strike("space"), count.get()), (true, 2));
    }

    #[test]
    fn a_typed_character_is_the_key_and_what_it_writes() {
        let upper = keystroke_of('A');
        assert_eq!(
            (upper.key.as_str(), upper.key_char.as_deref()),
            ("a", Some("A"))
        );
        assert!(upper.modifiers.shift);

        let space = keystroke_of(' ');
        assert_eq!(
            (space.key.as_str(), space.key_char.as_deref()),
            ("space", Some(" "))
        );

        let at = keystroke_of('@');
        assert_eq!((at.key.as_str(), at.key_char.as_deref()), ("@", Some("@")));
        assert!(!at.modifiers.shift);
    }
}
