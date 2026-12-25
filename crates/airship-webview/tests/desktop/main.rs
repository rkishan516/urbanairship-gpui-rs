//! Shows messages with pages and videos in a window, with the browser of this machine:
//! `cargo test -p airship-webview --test desktop -- --ignored`.
//!
//! It runs on a Windows desktop of its own, so nothing of it shows, and neither the keyboard nor
//! the mouse of the user is touched. Pages and videos come from a server inside the test.
#![cfg(target_os = "windows")]

mod apart;
mod hosted;
mod server;

use std::{
    cell::RefCell,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use airship_gpui::{
    SceneExtensions,
    layout::{legacy::DisplayContent, model::ViewKind},
    over_pages,
    scene_view::{HostNeed, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent},
    ui::ImageLoader,
};
use airship_webview::{UrlAllowList, WebContent};
use apart::Hands;
use gpui::{
    AnyView, App, AppContext, AsyncApp, Bounds, Context, DispatchPhase, Entity, IntoElement,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, ScrollEvent, SharedString,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, canvas, deferred, div,
    point, prelude::*, px, size,
};
use serde_json::{Value, json};
use server::Server;
use tracing_subscriber::filter::LevelFilter;
use winsafe::{self as w, co};

const TITLE: &str = "Airship web content test";

type Outcome = Result<(), String>;

#[test]
#[ignore = "needs the WebView2 runtime and takes minutes"]
fn pages_and_videos_behave_in_a_window() {
    if apart::is_another_browser() {
        apart::ask_the_user();
    } else if apart::is_apart() {
        in_a_window(play);
    } else {
        apart::run("pages_and_videos_behave_in_a_window", &[]);
    }
}

/// WebView2 takes the directory of this variable, whatever the app says.
#[test]
#[ignore = "needs the WebView2 runtime"]
fn pages_show_with_the_browser_data_of_the_machine() {
    if apart::is_apart() {
        in_a_window(play_elsewhere);
    } else {
        let elsewhere = concat!(env!("CARGO_TARGET_TMPDIR"), "/webview-elsewhere");
        apart::run(
            "pages_show_with_the_browser_data_of_the_machine",
            &[("WEBVIEW2_USER_DATA_FOLDER", elsewhere)],
        );
    }
}

/// An empty one is not a missing one: WebView2 then takes the directory beside the program.
#[test]
#[ignore = "needs the WebView2 runtime"]
fn pages_show_with_an_empty_name_for_the_browser_data() {
    let name = "pages_show_with_an_empty_name_for_the_browser_data";
    let variable = "WEBVIEW2_USER_DATA_FOLDER";
    if !apart::is_apart() {
        apart::run(name, &[]);
    } else if std::env::var_os(variable).is_some_and(|it| it.is_empty()) {
        in_a_window(play_beside);
    } else {
        apart::run_again_with_empty(name, variable);
    }
}

fn in_a_window(
    play: impl AsyncFnOnce(Rc<Services>, &Server, &Server, &mut AsyncApp) -> Outcome + 'static,
) {
    // What goes wrong with a page is said in warnings.
    tracing_subscriber::fmt()
        .with_max_level(LevelFilter::WARN)
        .with_ansi(false)
        .with_test_writer()
        .init();
    let ours = Server::start();
    let other = Server::start();
    let outcome = Rc::new(RefCell::new(Err("the test did not end".to_owned())));
    let told = outcome.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        airship_gpui::scene_view::init(cx);
        let allow_list = UrlAllowList::empty()
            .allow(&format!("{}/*", ours.address))
            .expect("a pattern");
        let content = WebContent::new(cx)
            .allow_list(allow_list)
            .data_directory(concat!(env!("CARGO_TARGET_TMPDIR"), "/webview-desktop"));
        let services = Rc::new(Services(content));
        cx.spawn(async move |cx| {
            *told.borrow_mut() = play(services, &ours, &other, cx).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
    assert_eq!(*outcome.borrow(), Ok(()));
}

/// Runs one case, and says which one it was if that fails or hangs.
macro_rules! case {
    ($($name:ident)::+ ($($given:expr),*)) => {
        let name = [$(stringify!($name)),+].join("::");
        eprintln!("{name}");
        $($name)::+($($given),*)
            .await
            .map_err(|error| format!("{name}: {error}"))?;
    };
}

async fn open_window(
    services: Rc<Services>,
    cx: &mut AsyncApp,
) -> Result<WindowHandle<Stage>, String> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(60.), px(60.)),
            size(px(420.), px(420.)),
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            ..TitlebarOptions::default()
        }),
        focus: false,
        ..WindowOptions::default()
    };
    let opening = cx.update(|cx| {
        cx.open_window(options, |_, cx| {
            cx.new(|_| Stage {
                services,
                scene: None,
                is_painted: true,
                has_layer: false,
                heard: Vec::new(),
                mouse: Vec::new(),
            })
        })
    });
    opening.await.map_err(|error| error.to_string())
}

async fn play_elsewhere(
    services: Rc<Services>,
    ours: &Server,
    _: &Server,
    cx: &mut AsyncApp,
) -> Outcome {
    let window = open_window(services, cx).await?;
    let mut run = Run { window, cx };
    case!(hosted::a_page_needs_no_directory_that_the_browser_does_not_use(&mut run, ours));
    Ok(())
}

async fn play_beside(
    services: Rc<Services>,
    ours: &Server,
    _: &Server,
    cx: &mut AsyncApp,
) -> Outcome {
    let window = open_window(services, cx).await?;
    let mut run = Run { window, cx };
    case!(hosted::a_message_closes_without_the_directory_beside_the_program(&mut run, ours));
    case!(hosted::a_page_shows_with_the_directory_beside_the_program(
        &mut run, ours
    ));
    Ok(())
}

async fn play(services: Rc<Services>, ours: &Server, other: &Server, cx: &mut AsyncApp) -> Outcome {
    let window = open_window(services, cx).await?;
    let hands = Hands::start()?;
    let mut run = Run { window, cx };
    case!(a_page_that_is_not_on_the_list_does_not_load(
        &mut run, ours, other
    ));
    case!(a_page_loses_its_rights_when_it_goes_elsewhere(
        &mut run, ours, other
    ));
    case!(a_page_commands_the_scene(&mut run, ours));
    case!(a_page_shows_where_and_while_the_scene_paints_it(
        &mut run, ours
    ));
    case!(a_video_plays_to_its_end(&mut run, ours));
    case!(a_page_in_the_place_of_a_video_does_not_speak_for_it(
        &mut run, ours
    ));
    case!(hosted::a_page_never_measures_another_size(&mut run, ours));
    case!(hosted::the_keyboard_comes_to_a_page_and_back(
        &mut run, ours
    ));
    case!(hosted::a_video_stands_still_with_its_story(
        &mut run, &hands, ours
    ));
    case!(hosted::a_page_has_the_corners_of_its_place(&mut run, ours));
    case!(hosted::a_layer_of_the_app_is_over_a_page(
        &mut run, &hands, ours
    ));
    case!(hosted::a_page_shows_through_faint_colours_that_take_the_mouse(&mut run, &hands, ours));
    case!(hosted::a_faint_layer_takes_the_mouse_where_it_lies(
        &mut run, &hands, ours
    ));
    case!(hosted::a_faint_layer_takes_the_mouse_where_it_moved(
        &mut run, &hands, ours
    ));
    case!(hosted::a_faint_layer_loses_no_turn_of_the_wheel(
        &mut run, &hands, ours
    ));
    case!(
        hosted::a_mouse_at_rest_on_a_faint_layer_leaves_the_keyboard_in_use(&mut run, &hands, ours)
    );
    case!(hosted::a_faint_layer_hears_all_buttons(
        &mut run, &hands, ours
    ));
    case!(hosted::the_disc_of_a_close_button_shows_once_over_its_page(
        &mut run, &hands, ours
    ));
    case!(hosted::a_page_opens_the_browser_for_the_user_only(
        &mut run, &hands, ours
    ));
    case!(hosted::a_page_shows_where_nothing_may_be_deleted(
        &mut run, ours
    ));
    case!(hosted::an_html_message_ends_with_its_browser(
        &mut run, ours
    ));
    case!(hosted::an_html_message_without_a_browser_closes(
        &mut run, ours
    ));
    case!(hosted::the_browser_of_somebody_else_may_ask_the_user(
        &mut run, ours
    ));
    Ok(())
}

async fn a_page_that_is_not_on_the_list_does_not_load(
    run: &mut Run<'_>,
    ours: &Server,
    other: &Server,
) -> Outcome {
    let pages = [
        web(&other.page("denied", "")),
        web(&ours.page("allowed", "say('allowed')")),
    ];
    let items =
        pages.map(|page| json!({ "size": { "width": "100%", "height": 150 }, "view": page }));
    run.open(scene(json!({
        "type": "linear_layout", "direction": "vertical", "items": items,
    })))?;
    run.until_loaded("the allowed page loaded", |_| ours.heard("say?allowed"))
        .await?;
    check("the other one is not asked for", !other.heard("denied"))
}

async fn a_page_loses_its_rights_when_it_goes_elsewhere(
    run: &mut Run<'_>,
    ours: &Server,
    other: &Server,
) -> Outcome {
    let command = "location.href = 'uairship://run-basic-actions?add_tags_action=vip'; \
                   setTimeout(() => say('commanded'), 1000);";
    let script = format!("location.href = '{}'", other.page("elsewhere", command));
    run.open(scene(web(&ours.page("leaves", &script))))?;
    run.until_loaded("the other page sent its command", |_| {
        other.heard("commanded")
    })
    .await?;
    check("no action runs", !run.told("RunActions"))
}

async fn a_page_commands_the_scene(run: &mut Run<'_>, ours: &Server) -> Outcome {
    let script = "document.addEventListener('ualibraryready', () => { \
                  location.href = 'uairship://run-basic-actions?add_tags_action=vip'; \
                  setTimeout(async () => { await say('still here'); UAirship.close(); }, 500); \
                  });";
    let page = ours.page("commands", script);
    run.open(json!({ "html": {
        "url": page, "width": 300, "height": 300, "border_radius": 0,
        "background_color": "#ffffffff", "dismiss_button_color": "#ff000000",
    } }))?;
    run.until_loaded("the message closed", |run| run.told("Dismissed"))
        .await?;
    check("the page stayed until then", ours.heard("still%20here"))?;
    check("the action runs", run.told("RunActions") && run.told("vip"))?;
    run.until("its windows are gone", |_| web_views().is_empty())
        .await
}

async fn a_page_shows_where_and_while_the_scene_paints_it(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    let page = ours.page("covered", "say(`size ${innerWidth} ${innerHeight}`)");
    let whole = json!({ "width": "100%", "height": "100%" });
    let middle = json!({ "horizontal": "center", "vertical": "center" });
    run.open(scene(json!({ "type": "container", "items": [
        { "position": middle, "size": whole, "view": web(&page) },
        { "position": middle, "size": { "width": 100, "height": 40 }, "view": {
            "type": "empty_view", "background_color": color("#0000FF"),
        } },
    ] })))?;
    run.until_loaded("the page has its size", |_| ours.heard("size%20300%20300"))
        .await?;
    let is_cut = || {
        let views = web_views();
        views.len() == 1
            && views.iter().all(|view| {
                let region = view.GetWindowRgnBox();
                view.IsWindowVisible() && matches!(region, Ok((_, co::REGION::COMPLEX)))
            })
    };
    run.until("the page leaves out what is over it", |_| is_cut())
        .await?;
    run.paint(false)?;
    run.until("the page hides", |_| {
        web_views().iter().all(|view| !view.IsWindowVisible())
    })
    .await?;
    check("the hidden page is still there", web_views().len() == 1)?;
    run.paint(true)?;
    run.until("the page shows again", |_| is_cut()).await
}

async fn a_video_plays_to_its_end(run: &mut Run<'_>, ours: &Server) -> Outcome {
    run.open(video("video", &format!("{}/clip.wav", ours.address)))?;
    check("the scene wants it to play", run.is_playing())?;
    run.until_loaded("the video ended", |run| !run.is_playing())
        .await?;
    check("the file was loaded", ours.heard("clip.wav"))
}

async fn a_page_in_the_place_of_a_video_does_not_speak_for_it(
    run: &mut Run<'_>,
    ours: &Server,
) -> Outcome {
    let script = "for (const said of [{ player: 'ready', playing: true, muted: true }, \
                  { player: 'ended' }]) ipc.postMessage(JSON.stringify(said)); \
                  setTimeout(() => say('spoke'), 1000);";
    run.open(video("youtube", &ours.page("speaks", script)))?;
    run.until_loaded("the page spoke", |_| ours.heard("spoke"))
        .await?;
    check("the video plays for the scene", run.is_playing())
}

fn check(what: &str, holds: bool) -> Outcome {
    if holds {
        Ok(())
    } else {
        Err(format!("not true: {what}"))
    }
}

struct Run<'a> {
    window: WindowHandle<Stage>,
    cx: &'a mut AsyncApp,
}

impl Run<'_> {
    fn stage<T>(
        &mut self,
        act: impl FnOnce(&mut Stage, &mut Window, &mut Context<Stage>) -> T,
    ) -> Result<T, String> {
        self.window
            .update(self.cx, act)
            .map_err(|error| error.to_string())
    }

    /// Shows a message in the place of the one before it.
    fn open(&mut self, message: Value) -> Outcome {
        self.stage(|stage, window, cx| stage.open(message, window, cx))
    }

    /// Takes the message away, as an app does that closes it.
    fn close(&mut self) -> Outcome {
        self.stage(|stage, _, cx| {
            stage.scene = None;
            cx.notify();
        })
    }

    fn paint(&mut self, is_painted: bool) -> Outcome {
        self.stage(|stage, _, cx| {
            stage.is_painted = is_painted;
            cx.notify();
        })
    }

    /// Whether the scene told something with these words.
    fn told(&mut self, words: &str) -> bool {
        self.stage(|stage, _, _| stage.heard.iter().any(|it| it.contains(words)))
            .unwrap_or(false)
    }

    /// Whether the scene wants its video to play.
    fn is_playing(&mut self) -> bool {
        self.stage(|stage, _, cx| {
            let scene = stage.scene.as_ref().expect("a scene").read(cx).state();
            let mut is_playing = false;
            scene.layout().view.walk(&mut |view| {
                if matches!(view.kind, ViewKind::Media(_)) {
                    is_playing = scene.video(view.id).is_playing == Some(true);
                }
            });
            is_playing
        })
        .unwrap_or(false)
    }

    async fn until(&mut self, what: &str, holds: impl FnMut(&mut Self) -> bool) -> Outcome {
        self.within(20, what, holds).await
    }

    /// The same for a page that has to load first: on a busy machine a browser starts slowly.
    async fn until_loaded(&mut self, what: &str, holds: impl FnMut(&mut Self) -> bool) -> Outcome {
        self.within(90, what, holds).await
    }

    async fn within(
        &mut self,
        seconds: u64,
        what: &str,
        mut holds: impl FnMut(&mut Self) -> bool,
    ) -> Outcome {
        let began = Instant::now();
        while !holds(self) {
            if began.elapsed() > Duration::from_secs(seconds) {
                return Err(format!("not within {seconds} seconds: {what}"));
            }
            let pause = Duration::from_millis(50);
            self.cx.background_executor().timer(pause).await;
        }
        Ok(())
    }
}

/// The windows of the web views inside the window of the test.
fn web_views() -> Vec<w::HWND> {
    let mut found = Vec::new();
    let _ = w::EnumThreadWindows(w::GetCurrentThreadId(), |top: w::HWND| {
        if top.GetWindowText().is_ok_and(|title| title == TITLE) {
            top.EnumChildWindows(|child: w::HWND| {
                let is_curtain = child
                    .GetClassName()
                    .is_ok_and(|class| class == "AirshipCurtain");
                if !is_curtain && child.GetParent().is_ok_and(|parent| parent == top) {
                    found.push(child);
                }
                true
            });
        }
        true
    });
    found
}

/// Above the messages that the SDK draws on top of a window.
const OVER_MODALS: usize = 1001;

struct Stage {
    services: Rc<Services>,
    scene: Option<Entity<SceneView>>,
    is_painted: bool,
    /// Whether the app draws something of its own over the message.
    has_layer: bool,
    heard: Vec<String>,
    /// What GPUI hears of the wheels and the buttons of the mouse, wherever it is.
    mouse: Vec<String>,
}

impl Stage {
    fn open(&mut self, mut message: Value, window: &mut Window, cx: &mut Context<Self>) {
        let (kind, display) = match message.get_mut("html") {
            Some(display) => ("html", display.take()),
            None => ("layout", message),
        };
        let layout = DisplayContent::parse(kind, display)
            .expect("a message")
            .into_layout()
            .expect("a layout");
        let options = SceneOptions::new("test", window);
        let services = self.services.clone();
        let scene = cx.new(|cx| SceneView::new(layout.into(), options, services, window, cx));
        self.heard.clear();
        cx.subscribe(&scene, |this, _, event: &SceneViewEvent, cx| {
            this.heard.push(format!("{event:?}"));
            if matches!(event, SceneViewEvent::Dismissed { .. }) {
                this.scene = None;
                cx.notify();
            }
        })
        .detach();
        self.scene = Some(scene);
        cx.notify();
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scene = self.scene.clone().filter(|_| self.is_painted);
        // Over the middle of the message and over its corner at the top right.
        let layer = div()
            .id("layer")
            .absolute()
            .left(px(150.))
            .top(px(60.))
            .w(px(210.))
            .h(px(200.))
            .bg(gpui::green())
            .occlude()
            .on_click(cx.listener(|this, _, _, _| this.heard.push("layer pressed".into())));
        let stage = cx.entity();
        let ear = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let hears = Rc::new(move |phase: DispatchPhase, said: String, cx: &mut App| {
                    if phase.capture() {
                        stage.update(cx, |stage, _| stage.mouse.push(said));
                    }
                });
                window.on_mouse_event({
                    let hears = hears.clone();
                    move |it: &ScrollEvent, phase, _, cx| {
                        let said = format!("{:?} {:?} {:?}", it.delta, it.position, it.modifiers);
                        hears(phase, said, cx);
                    }
                });
                window.on_mouse_event({
                    let hears = hears.clone();
                    move |it: &MouseDownEvent, phase, _, cx| {
                        let said = format!("down {:?} {:?}", it.button, it.position);
                        hears(phase, format!("{said} {}", it.click_count), cx);
                    }
                });
                window.on_mouse_event({
                    let hears = hears.clone();
                    move |it: &MouseMoveEvent, phase, _, cx| {
                        if let Some(button) = it.pressed_button {
                            hears(phase, format!("held {button:?} {:?}", it.position), cx);
                        }
                    }
                });
                window.on_mouse_event(move |it: &MouseUpEvent, phase, _, cx| {
                    let said = format!("up {:?} {:?}", it.button, it.position);
                    hears(phase, format!("{said} {}", it.click_count), cx);
                });
            },
        );
        div()
            .size_full()
            .child(ear.absolute())
            .children(scene)
            .children(
                self.has_layer
                    .then(|| deferred(over_pages("layer", layer)).with_priority(OVER_MODALS)),
            )
    }
}

struct Services(WebContent);

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        Arc::new(no_image)
    }

    fn translate(&self, key: &str) -> Option<SharedString> {
        self.0.translate(key)
    }

    fn provides(&self, need: HostNeed<'_>) -> bool {
        self.0.provides(need)
    }

    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        self.0.view(view, window, cx)
    }
}

fn no_image(_: String) -> Pin<Box<dyn Future<Output = gpui::Result<Vec<u8>>> + Send>> {
    Box::pin(async { Err(std::io::Error::other("the test loads no images").into()) })
}

fn color(hex: &str) -> Value {
    json!({ "default": { "type": "hex", "hex": hex, "alpha": 1 } })
}

fn web(url: &str) -> Value {
    json!({ "type": "web_view", "url": url })
}

fn scene(view: Value) -> Value {
    json!({ "layout": { "version": 1, "view": view, "presentation": {
        "type": "modal",
        "default_placement": { "size": { "width": 300, "height": 300 } },
    } } })
}

fn video(kind: &str, url: &str) -> Value {
    scene(
        json!({ "type": "video_controller", "identifier": "videos", "view": {
        "type": "media", "identifier": "clip", "media_type": kind, "url": url,
        "media_fit": "center_inside",
        "video": { "show_controls": false, "autoplay": true, "muted": true, "loop": false },
    } }),
    )
}
