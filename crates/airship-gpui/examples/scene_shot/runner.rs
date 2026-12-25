//! Runs the steps of a flow in the window and writes down what happened.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use airship_core::{ReqwestTransport, Runtime};
use airship_gpui::{
    layout::model::AirshipLayout,
    scene_view::{self, SceneOptions, SceneServices, SceneView, SceneViewEvent},
    ui::ImageLoader,
};
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PlatformInput, Window, point, px,
};
use serde_json::{Map, json};

use crate::{
    args::{Args, Scheme, Source},
    flow::{Awaited, ConfigUse, Flow, Key, Op},
    images::{self, Activity, Fetches, Watched},
    result::{RUNNER, RunResult, Scale, SceneEventRecord, Shot, StepResult},
    scene_file::{SceneFile, Shape},
    shot,
    stage::{self, Content, Place, Stage},
    tree::{self, Located, TextStyle, Tree, UiaDump},
    uia,
};

/// Every step did what it says, or was left out because the run has no SDK.
pub const DONE: u8 = 0;
/// At least one step failed. `result.json` says which.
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
    helper: PathBuf,
}

enum Subject {
    Scene {
        layout: Arc<AirshipLayout>,
        shape: Shape,
    },
}

impl Plan {
    /// `environment` answers for the `${NAME}` values of the flow.
    pub fn read(args: Args, environment: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let read = |file: &Path| {
            std::fs::read_to_string(file)
                .map_err(|error| format!("{} cannot be read: {error}", file.display()))
        };
        // The result of an earlier run would pass for the result of this one.
        let earlier = args.out.join("result.json");
        match std::fs::remove_file(&earlier) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{} cannot be removed: {error}", earlier.display()));
            }
            _ => {}
        }
        let dark = args.scheme == Scheme::Dark;
        let (subject, styles, flow) = match &args.source {
            Source::Scene(file) => {
                let scene = SceneFile::parse(&read(file)?)
                    .map_err(|reason| format!("{}: {reason}", file.display()))?;
                let flow = match &args.flow {
                    Some(flow) => Flow::parse(&read(flow)?, ConfigUse::Ignored, environment)
                        .map_err(|error| format!("{}: {error}", flow.display()))?,
                    None => Flow::for_scene(),
                };
                let styles = scene.text_styles(dark);
                let subject = Subject::Scene {
                    layout: Arc::new(scene.layout),
                    shape: scene.shape,
                };
                (subject, styles, flow)
            }
            Source::Mock(_) => return Err("--mock is not built yet".into()),
        };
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
            helper,
        })
    }
}

/// Opens the window, runs the flow, writes `result.json` and closes the window again.
pub fn run(plan: Plan) -> u8 {
    let code = Rc::new(Cell::new(STEP_FAILED));
    let exit = code.clone();
    gpui_platform::application().run(move |cx: &mut App| {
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
    let mut run = match Run::open(plan, cx).await {
        Ok(run) => run,
        Err(reason) => {
            eprintln!("scene_shot: {reason}");
            return REFUSED;
        }
    };
    let (steps, stopped) = run.steps(cx).await;
    let has_failed = steps.iter().any(|step| !step.ok);
    let file = run.plan.args.out.join("result.json");
    let result = run.into_result(steps, stopped);
    if let Err(error) = std::fs::write(&file, result.to_json(&[])) {
        eprintln!(
            "scene_shot: {} could not be written: {error}",
            file.display()
        );
        return STEP_FAILED;
    }
    if has_failed { STEP_FAILED } else { DONE }
}

/// What the scene told its host so far.
struct Watch {
    started: Instant,
    events: Vec<SceneEventRecord>,
    is_on_screen: bool,
    /// Why the scene was never drawn, if so.
    not_displayable: Option<String>,
}

impl Watch {
    fn new(started: Instant) -> Self {
        Self {
            started,
            events: Vec::new(),
            is_on_screen: false,
            not_displayable: None,
        }
    }

    /// Writes the event down. Answers whether the scene has left the window with it.
    fn hear(&mut self, event: &SceneViewEvent) -> bool {
        let (name, detail) = match event {
            SceneViewEvent::Displayed => {
                self.is_on_screen = true;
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
                self.is_on_screen = false;
                ("dismissed", json!({"cancel": cancel}))
            }
        };
        self.events.push(SceneEventRecord {
            t_ms: self.started.elapsed().as_millis() as u64,
            event: name,
            detail,
        });
        matches!(
            event,
            SceneViewEvent::Dismissed { .. } | SceneViewEvent::NotDisplayable(_)
        )
    }
}

/// What a scene gets from an app that sets nothing: images, and no more.
struct Services {
    images: ImageLoader,
}

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        self.images.clone()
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

struct Run {
    plan: Plan,
    window: AnyWindowHandle,
    watch: Rc<RefCell<Watch>>,
    activity: Arc<Activity>,
    fetches: Fetches,
    shots: Vec<Shot>,
    display_scale: f32,
}

impl Run {
    async fn open(plan: Plan, cx: &mut AsyncApp) -> Result<Self, String> {
        let Args {
            viewport,
            background,
            scheme,
            ..
        } = plan.args;
        let options = cx.update(|cx| stage::window_options(viewport, cx));
        let display_scale = Rc::new(Cell::new(1.0));
        let seen_scale = display_scale.clone();
        let handle = cx
            .open_window(options, move |window, cx| {
                seen_scale.set(window.scale_factor());
                cx.new(|_| Stage::new(background))
            })
            .await
            .map_err(|error| format!("the window did not open: {error}"))?;
        let stage = handle
            .entity(cx)
            .map_err(|error| format!("the window did not open: {error}"))?;
        // Not the typed handle: an update through it holds the stage, which a draw needs.
        let window: AnyWindowHandle = handle.into();

        let watch = Rc::new(RefCell::new(Watch::new(Instant::now())));
        let activity = Arc::new(Activity::default());
        let fetches = Fetches::default();
        match &plan.subject {
            Subject::Scene { layout, .. } => {
                let transport = ReqwestTransport::new()
                    .map_err(|error| format!("images cannot be loaded: {error}"))?;
                let transport = Arc::new(Watched {
                    inner: Arc::new(transport),
                    activity: activity.clone(),
                    log: fetches.clone(),
                    mock: None,
                });
                let runtime =
                    Runtime::new().map_err(|error| format!("images cannot be loaded: {error}"))?;
                let cache = plan.args.image_cache.clone();
                let services: Rc<dyn SceneServices> = Rc::new(Services {
                    images: images::loader(runtime, transport, cache, fetches.clone()),
                });
                let (layout, watch) = (layout.clone(), watch.clone());
                window
                    .update(cx, |_, window, cx| {
                        let mut options = SceneOptions::new("scene_shot", window);
                        options.follows_appearance = false;
                        options.environment.dark_mode = scheme == Scheme::Dark;
                        let place = Place::of(&layout.presentation);
                        let view =
                            cx.new(|cx| SceneView::new(layout, options, services, window, cx));
                        let on_stage = stage.clone();
                        cx.subscribe(&view, move |_, event: &SceneViewEvent, cx| {
                            if watch.borrow_mut().hear(event) {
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
            Op::Wait { ms } => {
                cx.background_executor()
                    .timer(Duration::from_millis(*ms))
                    .await;
                Outcome::Done(None)
            }
            Op::WaitFor { what, timeout_ms } => self.wait_for(*what, *timeout_ms, cx).await.into(),
            Op::Shot { name } => self.shot(name, cx).await.into(),
            Op::Click { text, index } => self.click(text, *index, cx).await.into(),
            Op::Type { label, text } => self.type_into(label, text, cx).await.into(),
            Op::Key { key } => self.key(*key, cx).into(),
            Op::PrivacyEnable { .. }
            | Op::PrivacyDisable { .. }
            | Op::DataCollection { .. }
            | Op::Create {}
            | Op::ContactReset {}
            | Op::ContactIdentify { .. }
            | Op::ContactAttributes { .. }
            | Op::LocaleSet { .. }
            | Op::ChannelTags { .. }
            | Op::ChannelId { .. }
            | Op::IaaPaused { .. }
            | Op::IaaDisplayDelegate { .. }
            | Op::Screen { .. }
            | Op::Event { .. } => Outcome::Skipped(NO_SDK),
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
                        None => watch.is_on_screen,
                    },
                    Awaited::NoScene => !watch.is_on_screen,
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
                return Err(format!("{awaited} after {timeout_ms} ms"));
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
        let picture = self.in_window(cx, move |window, cx| {
            shot::take(window, cx, viewport, background)
        })??;
        let png = format!("{}.png", shot.name);
        shot::save(&picture.image, &out.join(&png))?;
        shot.png = Some(png);

        let dump = self.read_tree(cx).await?;
        let after = self.in_window(cx, shot::quads)?;
        let tree = Tree::build(
            viewport,
            &dump,
            &picture.quads,
            &self.plan.styles,
            background,
        )?;
        let file = format!("tree-{}.json", shot.name);
        let text = serde_json::to_string_pretty(&tree)
            .map_err(|error| format!("the tree could not be written: {error}"))?;
        std::fs::write(out.join(&file), text + "\n")
            .map_err(|error| format!("{file} could not be written: {error}"))?;
        shot.tree = Some(file);
        shot.tree_nodes = tree.nodes.len();
        Ok((after != picture.quads).then(|| {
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

    async fn type_into(
        &self,
        label: &str,
        text: &str,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        let located = self.locate(cx).await?;
        let at = middle(tree::input_target(&located, label)?)?;
        let keys: Vec<Keystroke> = text.chars().map(keystroke_of).collect();
        let lost = self.in_window(cx, move |window, cx| {
            press(window, cx, at);
            // The input takes text from the frame that is drawn after it got the focus.
            shot::draw_at_scale_one(window, cx);
            keys.into_iter()
                .filter(|key| !window.dispatch_keystroke(key.clone(), cx))
                .count()
        })?;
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
        let is_taken = self.in_window(cx, move |window, cx| {
            shot::draw_at_scale_one(window, cx);
            window.dispatch_keystroke(keystroke, cx)
        })?;
        Ok((!is_taken).then(|| "nothing in the window took the key".into()))
    }

    async fn locate(&self, cx: &mut AsyncApp) -> Result<Vec<Located>, String> {
        self.in_window(cx, shot::draw_at_scale_one)?;
        let dump = self.read_tree(cx).await?;
        tree::locate(&dump, self.plan.args.viewport)
    }

    async fn read_tree(&self, cx: &mut AsyncApp) -> Result<UiaDump, String> {
        let script = self.plan.helper.clone();
        cx.background_executor()
            .spawn(async move { uia::read(&script) })
            .await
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

    fn into_result(self, steps: Vec<StepResult>, stopped: Option<String>) -> RunResult {
        let Args {
            source,
            viewport,
            background: [red, green, blue],
            scheme,
            ..
        } = self.plan.args;
        let source = match (&source, &self.plan.subject) {
            (Source::Scene(file), Subject::Scene { shape, .. }) => {
                json!({"scene": file.to_string_lossy(), "shape": shape.name()})
            }
            (Source::Mock(url), _) => json!({"mock": url.as_str()}),
        };
        let watch = self.watch.borrow();
        let fetched = self.fetches.lock().unwrap_or_else(PoisonError::into_inner);
        RunResult {
            flow: self.plan.flow.name,
            runner: RUNNER,
            steps,
            saved: Map::new(),
            delegate_calls: Vec::new(),
            source,
            viewport: json!(viewport),
            background: format!("#{red:02x}{green:02x}{blue:02x}"),
            scheme: scheme.name(),
            scale: Scale {
                display: self.display_scale,
                picture: 1.0,
                method: shot::METHOD,
            },
            shots: self.shots,
            scene_events: watch.events.clone(),
            fetched: fetched.clone(),
            stopped,
        }
    }
}

fn middle(target: &Located) -> Result<(f64, f64), String> {
    target
        .rect
        .map(tree::Rect::center)
        .ok_or_else(|| format!("\"{}\" has no rectangle to click on", target.text))
}

/// A click of the left button at this place of the viewport. It goes to the window from the
/// inside: the pointer of the system stays where it is.
fn press(window: &mut Window, cx: &mut App, (x, y): (f64, f64)) {
    shot::draw_at_scale_one(window, cx);
    let position = point(px(x as f32), px(y as f32));
    let modifiers = Modifiers::default();
    let button = MouseButton::Left;
    let events = [
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers,
        }),
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count: 1,
        }),
    ];
    for event in events {
        window.dispatch_event(event, cx);
    }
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
    use super::*;

    fn names(watch: &Watch) -> Vec<&'static str> {
        watch.events.iter().map(|event| event.event).collect()
    }

    #[test]
    fn a_scene_is_on_screen_from_displayed_to_dismissed() {
        let mut watch = Watch::new(Instant::now());
        assert!(!watch.is_on_screen);

        assert!(!watch.hear(&SceneViewEvent::Displayed));
        assert!(watch.is_on_screen);
        assert!(!watch.hear(&SceneViewEvent::OpenUrl("https://example.com/".into())));
        assert!(
            watch.is_on_screen,
            "a link that opens leaves the scene where it is"
        );

        assert!(watch.hear(&SceneViewEvent::Dismissed { cancel: true }));
        assert!(!watch.is_on_screen);
        assert_eq!(names(&watch), ["displayed", "open_url", "dismissed"]);
        assert_eq!(
            watch.events[1].detail,
            json!({"url": "https://example.com/"})
        );
        assert_eq!(watch.events[2].detail, json!({"cancel": true}));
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
