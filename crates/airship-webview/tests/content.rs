//! What a scene gets from the app that adds `WebContent`.

use std::process::Command;

use airship_gpui::{
    SceneExtensions,
    layout::model::{AiInference, MediaType},
    scene_view::HostNeed,
};
use airship_webview::{UrlAllowList, WebContent};
use futures::{FutureExt, future::BoxFuture};
use gpui::{App, Global, TestAppContext};
use serde_json::{Value, json};

const VIDEOS: [MediaType; 3] = [MediaType::Video, MediaType::Youtube, MediaType::Vimeo];

const PAGE: HostNeed<'_> = HostNeed::WebView {
    url: "https://example.com/message",
};

/// Is there once the app's own extension was asked to prepare something.
struct Prepared;

impl Global for Prepared {}

/// An app with a web view, a video player and a text model of its own.
struct Own;

impl SceneExtensions for Own {
    fn provides(&self, _: HostNeed<'_>) -> bool {
        true
    }

    fn prepare(&self, _: HostNeed<'_>, cx: &mut App) {
        cx.set_global(Prepared);
    }

    fn text_model(&self) -> Option<bool> {
        Some(true)
    }

    fn infer_from_text(&self, text: String, _: AiInference) -> BoxFuture<'static, Option<Value>> {
        async move { Some(json!(text)) }.boxed()
    }
}

#[gpui::test]
fn videos_play_wherever_pages_show(cx: &mut TestAppContext) {
    let content = cx.update(WebContent::new);
    let shows_pages = content.provides(PAGE);
    assert_eq!(shows_pages, content.is_available());
    for media_type in VIDEOS {
        let plays = content.provides(HostNeed::Video(media_type));
        assert_eq!(plays, shows_pages, "{media_type:?}");
    }
}

/// It would be an empty message otherwise, and count as a display.
#[gpui::test]
fn a_page_that_the_app_does_not_allow_is_refused_before_it_shows(cx: &mut TestAppContext) {
    let shop = UrlAllowList::empty()
        .allow_open_url("https://shop.example/*")
        .expect("a pattern");
    let content = cx.update(WebContent::new);
    let is_available = content.is_available();
    let content = content.allow_list(shop).extensions(Own);

    let shop = HostNeed::WebView {
        url: "https://shop.example/offer",
    };
    assert!(content.provides(shop));
    assert_eq!(content.provides(PAGE), !is_available);
}

#[gpui::test]
fn the_text_model_of_the_app_stays_in_use(cx: &mut TestAppContext) {
    let content = cx.update(WebContent::new).extensions(Own);
    let inference = serde_json::from_value(json!({
        "prompt": "Sort it.",
        "output_schema": { "type": "string" },
    }));

    assert_eq!(content.text_model(), Some(true));
    let answer = content.infer_from_text("late".into(), inference.expect("an inference"));
    assert_eq!(answer.now_or_never().flatten(), Some(json!("late")));
}

/// Its name is the argument with which the next test starts this program again.
const WITHOUT_RUNTIME: &str = "without_a_runtime";

#[gpui::test]
#[ignore = "runs inside `the_views_of_the_app_show_without_a_runtime`"]
fn without_a_runtime(cx: &mut TestAppContext) {
    let content = cx.update(WebContent::new);
    assert!(!content.is_available());
    assert!(!content.provides(PAGE));

    let content = content.extensions(Own);
    assert!(content.provides(PAGE));
    for media_type in VIDEOS {
        assert!(
            content.provides(HostNeed::Video(media_type)),
            "{media_type:?}"
        );
    }
    cx.update(|cx| content.prepare(PAGE, cx));
    assert!(cx.has_global::<Prepared>());
}

/// Making a web view takes the messages of the thread, and the one that ends the app is one.
#[cfg(target_os = "windows")]
#[gpui::test]
fn the_app_still_quits_when_it_does_so_while_web_views_are_made(cx: &mut TestAppContext) {
    use std::{
        collections::HashSet,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::Duration,
    };

    use winsafe::{MSG, PeekMessage, PostQuitMessage, co};

    let data = concat!(env!("CARGO_TARGET_TMPDIR"), "/webview-quit");
    let contents = [(); 3].map(|()| cx.update(WebContent::new).data_directory(data));
    if !contents[0].is_available() {
        return;
    }
    // Each of them makes a web view of its own.
    for content in &contents {
        cx.update(|cx| content.prepare(PAGE, cx));
    }
    let is_over = Arc::new(AtomicBool::new(false));
    let watch = thread::spawn({
        let is_over = is_over.clone();
        move || {
            let mut ran = HashSet::new();
            while !is_over.load(Ordering::Relaxed) {
                ran.extend(running_browsers());
                thread::sleep(Duration::from_millis(20));
            }
            ran
        }
    });
    PostQuitMessage(0);
    cx.run_until_parked();
    is_over.store(true, Ordering::Relaxed);

    let mut message = MSG::default();
    let mut quits = false;
    while PeekMessage(&mut message, None, 0, 0, co::PM::REMOVE) {
        quits |= message.message == co::WM::QUIT;
    }
    assert!(quits);
    // A browser that the app leaves behind before it runs can stay for ever, so the app waits for
    // one, but not again for each page.
    let ran = watch.join().expect("the watch");
    assert_eq!(ran.len(), 1, "browsers that ran");
}

/// The browsers of this program that have started programs of their own. They do so as soon as
/// they run.
#[cfg(target_os = "windows")]
fn running_browsers() -> Vec<u32> {
    use winsafe::{GetCurrentProcessId, HPROCESSLIST, co};

    let mut list = HPROCESSLIST::CreateToolhelp32Snapshot(co::TH32CS::SNAPPROCESS, None)
        .expect("the programs");
    let programs: Vec<_> = list
        .iter_processes()
        .flatten()
        .filter(|it| it.szExeFile().eq_ignore_ascii_case("msedgewebview2.exe"))
        .map(|it| (it.th32ProcessID, it.th32ParentProcessID))
        .collect();
    let own = GetCurrentProcessId();
    let browsers = programs.iter().filter(|(_, parent)| *parent == own);
    browsers
        .map(|(browser, _)| *browser)
        .filter(|browser| programs.iter().any(|(_, parent)| parent == browser))
        .collect()
}

#[test]
fn the_views_of_the_app_show_without_a_runtime() {
    let program = std::env::current_exe().expect("the test program");
    let output = Command::new(program)
        .args(["--exact", WITHOUT_RUNTIME, "--ignored"])
        // The loader of WebView2 looks here instead of for the installed runtime.
        .env("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", "C:/no/such/folder")
        .output()
        .expect("the test program runs");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}
