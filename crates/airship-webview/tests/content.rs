//! What a scene gets from the app that adds `WebContent`.

use std::process::Command;

use airship_gpui::{
    SceneExtensions,
    layout::model::{AiInference, MediaType},
    scene_view::HostNeed,
};
use airship_webview::{UrlAllowList, WebContent};
use futures::{FutureExt, future::BoxFuture};
use gpui::TestAppContext;
use serde_json::{Value, json};

const VIDEOS: [MediaType; 3] = [MediaType::Video, MediaType::Youtube, MediaType::Vimeo];

const PAGE: HostNeed<'_> = HostNeed::WebView {
    url: "https://example.com/message",
};

/// An app with a web view, a video player and a text model of its own.
struct Own;

impl SceneExtensions for Own {
    fn provides(&self, _: HostNeed<'_>) -> bool {
        true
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
