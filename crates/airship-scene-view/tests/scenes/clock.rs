//! Time passes for a scene without waking the app for nothing.

use std::time::Duration;

use airship_layout::report::Resolution;
use airship_layout::scene::{AsyncViewError, InputVerdict};
use gpui::{TestAppContext, VisualTestContext, WindowOptions};
use serde_json::{Value, json};

use crate::sample::*;
use crate::support::{Scene, full, layout};

fn story(pages: Vec<Value>) -> Value {
    let indicator = json!({
        "type": "story_indicator",
        "source": { "type": "pager" },
        "style": {
            "type": "linear_progress", "direction": "horizontal", "sizing": "equal",
            "progress_color": hex("#000000"), "track_color": hex("#CCCCCC"),
        },
    });
    tour(json!({}), pages, vec![indicator])
}

#[gpui::test]
fn a_scene_that_waits_for_the_user_draws_nothing(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(label("Hello")));
    scene.wait(1.);
    scene.redraws();
    scene.wait(60.);
    assert_eq!(scene.redraws(), 0);
}

/// Nobody sees the time of these pages, so only their ends count.
#[gpui::test]
fn a_page_without_an_indicator_wakes_the_scene_at_its_end(cx: &mut TestAppContext) {
    let pages = vec![page("one", lasts(20.)), page("two", json!({}))];
    let mut scene = Scene::open(cx, full(tour(json!({}), pages, vec![])));
    scene.wait(1.);
    scene.redraws();
    scene.wait(18.9);
    assert_eq!(scene.redraws(), 0);
    assert!(scene.has("one text"));
    scene.wait(0.6);
    assert!(scene.has("two text") && !scene.has("one text"));
    scene.redraws();
    scene.wait(60.);
    assert_eq!(scene.redraws(), 0);
}

#[gpui::test]
fn an_indicator_moves_while_its_page_runs(cx: &mut TestAppContext) {
    let pages = vec![page("one", lasts(3.)), page("two", json!({}))];
    let mut scene = Scene::open(cx, full(story(pages)));
    scene.wait(1.);
    scene.redraws();
    scene.wait(1.);
    let redraws = scene.redraws();
    assert!((9..=11).contains(&redraws), "{redraws}");
    scene.wait(2.);
    assert!(scene.has("two text"));
    scene.redraws();
    scene.wait(60.);
    assert_eq!(scene.redraws(), 0, "the last page has no end");
}

#[gpui::test]
fn state_goes_away_on_time_after_a_long_rest(cx: &mut TestAppContext) {
    let action = json!({ "type": "set", "key": "toast", "value": 1, "ttl_seconds": 2 });
    let show = json!({ "event_handlers": [{ "type": "tap", "state_actions": [action] }] });
    let toast = visible_when(label("Saved"), "toast", json!(1));
    let view = with_state(column(vec![button("save", show), toast]));
    let mut scene = Scene::open(cx, full(view));
    scene.wait(30.);
    scene.click("save");
    scene.wait(1.9);
    assert!(scene.has("Saved"));
    scene.wait(0.1);
    assert!(!scene.has("Saved"));
}

#[gpui::test]
fn a_typing_pause_ends_after_a_long_rest(cx: &mut TestAppContext) {
    let view = form(vec![
        text_input("mail", "email", json!({ "required": true })),
        submit(),
    ]);
    let mut scene = Scene::open(cx, full(view));
    scene.wait(30.);
    scene.fill("mail", "a@b.co");
    scene.wait(1.4);
    assert_eq!(scene.host.inputs.borrow().len(), 0);
    scene.wait(0.1);
    let (_, answer) = scene.host.inputs.borrow_mut().pop().unwrap();
    answer.send(InputVerdict::Unavailable).ok();
    scene.wait(3.1);
    assert_eq!(scene.host.inputs.borrow().len(), 1, "it asks again");
}

#[gpui::test]
fn a_check_that_never_ends_is_given_up(cx: &mut TestAppContext) {
    let view = form(vec![
        text_input("mail", "email", json!({ "required": true })),
        submit(),
    ]);
    let mut scene = Scene::open(cx, full(view));
    scene.fill("mail", "a@b.co");
    scene.wait(60.);
    assert_eq!(scene.host.inputs.borrow().len(), 1);
    scene.wait(5.);
    assert_eq!(scene.host.inputs.borrow().len(), 2, "it asks again");
}

#[gpui::test]
fn a_request_is_repeated_after_its_pause(cx: &mut TestAppContext) {
    let view = json!({
        "type": "async_view_controller",
        "identifier": "later",
        "placeholder": label("Loading"),
        "request": { "type": "content", "url": "https://example.com" },
        "retry": { "max_retries": 1, "initial_backoff_seconds": 5 },
    });
    let mut scene = Scene::open(cx, full(view));
    let (_, answer) = scene.host.loads.borrow_mut().pop().unwrap();
    answer
        .send(Err(AsyncViewError::Server { status: 503 }))
        .ok();
    scene.wait(4.9);
    assert_eq!(scene.host.loads.borrow().len(), 0);
    scene.wait(0.1);
    assert_eq!(scene.host.loads.borrow().len(), 1);
}

#[gpui::test]
fn the_display_time_counts_the_rest_too(cx: &mut TestAppContext) {
    let mut scene = Scene::open(cx, full(label("Hello")));
    scene.wait(12.3);
    let view = scene.view.clone();
    view.update_in(scene.cx, |view, window, cx| {
        view.dismiss(Resolution::UserDismissed, window, cx);
    });
    let reports = scene.reports();
    let resolved = reports.iter().find(|it| it[0] == "in_app_resolution");
    assert_eq!(resolved.unwrap()[1]["resolution"]["display_time"], "12.300");
}

#[gpui::test]
fn time_off_the_page_does_not_count(cx: &mut TestAppContext) {
    let pages = vec![page("one", lasts(5.)), page("two", json!({}))];
    let size = json!({ "width": "100%", "height": "100%" });
    let scene_layout = layout(&embedded(size, tour(json!({}), pages, vec![])));
    let mut scene = Scene::open(cx, scene_layout);
    let turn = |scene: &mut Scene<'_>, is_on_page| {
        let view = scene.view.clone();
        view.update_in(scene.cx, |view, window, cx| {
            view.set_on_page(is_on_page, window, cx);
        });
    };
    scene.wait(3.05);
    turn(&mut scene, false);
    scene.wait(60.);
    turn(&mut scene, true);
    scene.wait(1.9);
    assert!(scene.has("one text"));
    scene.wait(0.5);
    assert!(scene.has("two text") && !scene.has("one text"));
}

/// The page ends when its window is closed and no other has drawn the scene yet.
#[gpui::test]
async fn a_page_ends_on_time_between_two_windows(cx: &mut TestAppContext) {
    let pages = vec![page("one", lasts(3.)), page("two", json!({}))];
    let scene = Scene::open(cx, full(tour(json!({}), pages, vec![])));
    let view = scene.view.clone();
    let same_size = scene.cx.update(|window, _| {
        window.remove_window();
        window.window_bounds()
    });
    scene.cx.executor().advance_clock(Duration::from_secs(3));
    scene.cx.run_until_parked();
    let options = WindowOptions {
        window_bounds: Some(same_size),
        ..WindowOptions::default()
    };
    let other = scene
        .cx
        .cx
        .update(|cx| cx.open_window(options, |_, _| view))
        .await;
    let mut other = VisualTestContext::from_window(other.unwrap().into(), scene.cx);
    other.run_until_parked();
    assert!(other.debug_bounds("two text").is_some());
}
