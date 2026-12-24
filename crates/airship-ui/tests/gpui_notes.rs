//! Checks the statements in `docs/gpui-notes.md` against the GPUI in use.

// GPUI knows no element by name in a release build. See "Headless tests" in docs/gpui-notes.md.
#![cfg(debug_assertions)]

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use futures::{FutureExt, future::BoxFuture};
use gpui::{
    Animation, AnimationExt, Context, Entity, Global, Image, ImageFormat, IntoElement, Render,
    Role, SystemNotification, SystemNotificationAction, SystemNotificationResponse, Task,
    TestAppContext, VisualTestContext, Window, WindowHandle, WindowKind, WindowOptions,
    WindowVisibility, anchored, canvas, deferred, div,
    http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue},
    img, point,
    prelude::*,
    px, size,
};

type Log = Rc<RefCell<Vec<String>>>;

fn log() -> (Log, impl Fn(String) + Clone + 'static) {
    let log = Log::default();
    let write = log.clone();
    (log, move |line| write.borrow_mut().push(line))
}

struct Plain;

impl Render for Plain {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

/// Renders whatever the test's closure draws.
struct Scene<F>(F);

impl<F, E> Render for Scene<F>
where
    F: Fn(&mut Window) -> E + 'static,
    E: IntoElement,
{
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        (self.0)(window)
    }
}

struct Inbox {
    unread: usize,
    _loop: Task<()>,
}

struct SharedInbox(Entity<Inbox>);
impl Global for SharedInbox {}

#[gpui::test]
fn a_task_runs_on_the_test_clock_and_stops_with_its_owner(cx: &mut TestAppContext) {
    let inbox = cx.new(|cx| Inbox {
        unread: 0,
        _loop: cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let polled = cx.background_spawn(async { 1 }).await;
                let alive = this.update(cx, |inbox: &mut Inbox, cx| {
                    inbox.unread += polled;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        }),
    });
    for _ in 0..2 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(60));
    }
    cx.run_until_parked();
    assert_eq!(inbox.read_with(cx, |inbox, _| inbox.unread), 2);

    let weak = inbox.downgrade();
    drop(inbox);
    cx.run_until_parked();
    assert!(weak.upgrade().is_none());
}

#[gpui::test]
#[should_panic(expected = "already being updated")]
fn an_entity_cannot_be_updated_during_its_own_update(cx: &mut TestAppContext) {
    let view = cx.new(|_| Plain);
    let same = view.clone();
    view.update(cx, |_, cx| same.update(cx, |_, _| ()));
}

#[gpui::test]
fn a_global_can_be_observed_and_shares_an_entity(cx: &mut TestAppContext) {
    let (log, write) = log();
    cx.update(|cx| {
        cx.observe_global::<SharedInbox>(move |_| write("set".into()))
            .detach();
        let inbox = cx.new(|_| Inbox {
            unread: 3,
            _loop: Task::ready(()),
        });
        cx.set_global(SharedInbox(inbox));
    });
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["set"]);
    cx.update(|cx| {
        let shared = cx.try_global::<SharedInbox>().expect("the global is set");
        assert_eq!(shared.0.read(cx).unread, 3);
    });
}

#[gpui::test]
async fn an_extra_window_opens_from_app_code_and_reports_its_close(cx: &mut TestAppContext) {
    let (log, write) = log();
    let opening = cx.update(|cx| {
        cx.on_window_closed(move |cx, _| write(format!("{} left", cx.windows().len())))
            .detach();
        cx.open_window(
            WindowOptions {
                kind: WindowKind::PopUp,
                focus: false,
                titlebar: None,
                ..Default::default()
            },
            |_, cx| cx.new(|_| Plain),
        )
    });
    let window: WindowHandle<Plain> = opening.await.expect("the window opens");
    window
        .update(cx, |_: &mut Plain, window, _| window.remove_window())
        .expect("the window is open");
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["0 left"]);
    assert!(window.update(cx, |_, _, _| ()).is_err());
}

#[gpui::test]
fn a_view_sees_its_window_resize_deactivate_and_hide(cx: &mut TestAppContext) {
    let (log, write) = log();
    let (_view, cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let (resized, activated, shown) = (write.clone(), write.clone(), write);
        cx.observe_window_bounds(window, move |_: &mut Plain, window, _| {
            resized(format!("width {}", window.viewport_size().width));
        })
        .detach();
        cx.observe_window_activation(window, move |_, window, cx| {
            activated(format!(
                "active {} {}",
                window.is_window_active(),
                cx.active_window().is_some()
            ));
        })
        .detach();
        cx.observe_window_visibility(window, move |_, visibility, _, _| {
            shown(format!("{visibility:?}"));
        })
        .detach();
        // Only the registration is checked: a test cannot change the appearance.
        cx.observe_window_appearance(window, |_, window, _| {
            window.appearance();
        })
        .detach();
        Plain
    });
    cx.run_until_parked();
    log.borrow_mut().clear();

    cx.simulate_resize(size(px(640.), px(480.)));
    cx.deactivate_window();
    cx.simulate_visibility_change(WindowVisibility::Hidden);
    cx.run_until_parked();
    // The bounds observer also runs when activation changes.
    assert_eq!(
        *log.borrow(),
        ["width 640px", "active false false", "width 640px", "Hidden"]
    );
}

#[gpui::test]
fn a_system_notification_replaces_its_tag_and_answers_one_handler(cx: &mut TestAppContext) {
    let (log, write) = log();
    let show = |title: &str, cx: &TestAppContext| {
        let title = title.to_string().into();
        cx.update(|cx| {
            cx.show_system_notification(SystemNotification {
                tag: "message-1".into(),
                title,
                body: "Body".into(),
                actions: vec![SystemNotificationAction {
                    id: "open".into(),
                    label: "Open".into(),
                }],
            })
        });
    };
    show("No identity yet", cx);
    assert!(cx.delivered_system_notifications().is_empty());

    cx.update(|cx| {
        cx.set_app_identity("com.example.app", "Example");
        let host = write.clone();
        cx.on_system_notification_response(move |_, _| host("host".into()));
        cx.on_system_notification_response(move |response, _| {
            write(format!("{} {:?}", response.tag, response.action_id));
        });
    });
    show("First", cx);
    show("Second", cx);
    let delivered = cx.delivered_system_notifications();
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].title, "Second");

    cx.simulate_system_notification_response(SystemNotificationResponse {
        tag: "message-1".into(),
        action_id: Some("open".into()),
    });
    cx.run_until_parked();
    assert_eq!(*log.borrow(), [r#"message-1 Some("open")"#]);

    cx.update(|cx| cx.dismiss_system_notification("message-1").detach());
    cx.run_until_parked();
    assert!(cx.delivered_system_notifications().is_empty());
}

const RED_PNG: &[u8] = include_bytes!("fixtures/red.png");

struct OneImage;

impl HttpClient for OneImage {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        request: Request<AsyncBody>,
    ) -> BoxFuture<'static, gpui::Result<Response<AsyncBody>>> {
        assert_eq!(request.uri(), "https://example.com/red.png");
        async { Ok(Response::new(AsyncBody::from(RED_PNG.to_vec()))) }.boxed()
    }
}

fn width_of(cx: &mut VisualTestContext, selector: &'static str) -> f32 {
    let bounds = cx.debug_bounds(selector).expect("the element is drawn");
    bounds.size.width.into()
}

#[gpui::test]
fn img_draws_bytes_directly_and_urls_through_the_app_http_client(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_http_client(Arc::new(OneImage)));
    let bytes = Arc::new(Image::from_bytes(ImageFormat::Png, RED_PNG.to_vec()));
    let (_view, cx) = cx.add_window_view(move |_, _| {
        Scene(move |_: &mut Window| {
            div()
                .flex()
                .items_start()
                .child(
                    img(bytes.clone())
                        .id("bytes")
                        .flex_none()
                        .debug_selector(|| "bytes".into()),
                )
                .child(
                    img("https://example.com/red.png")
                        .id("url")
                        .flex_none()
                        .debug_selector(|| "url".into()),
                )
        })
    });
    cx.run_until_parked();
    let natural = width_of(cx, "bytes");
    assert!(natural > 0.);
    assert_eq!(width_of(cx, "url"), natural);
}

#[gpui::test]
fn a_deferred_child_escapes_its_clipping_parent_and_paints_last(cx: &mut TestAppContext) {
    let (log, write) = log();
    let mark = move |name: &'static str| {
        let write = write.clone();
        canvas(|_, _, _| (), move |_, _, _, _| write(name.into())).size_full()
    };
    let (_view, cx) = cx.add_window_view(move |_, _| {
        Scene(move |window: &mut Window| {
            let viewport = window.viewport_size();
            div()
                .size_full()
                .child(
                    div().size(px(20.)).overflow_hidden().child(
                        deferred(
                            anchored().position(point(px(0.), px(0.))).child(
                                div()
                                    .debug_selector(|| "overlay".into())
                                    .w(viewport.width)
                                    .h(viewport.height)
                                    .occlude()
                                    .child(mark("overlay")),
                            ),
                        )
                        .with_priority(1),
                    ),
                )
                .child(div().size(px(20.)).child(mark("later sibling")))
        })
    });
    cx.run_until_parked();
    cx.simulate_resize(size(px(500.), px(400.)));
    let overlay = cx.debug_bounds("overlay").expect("the overlay is drawn");
    assert_eq!(overlay.origin, point(px(0.), px(0.)));
    assert_eq!(overlay.size, size(px(500.), px(400.)));
    assert!(
        log.borrow()
            .ends_with(&["later sibling".into(), "overlay".into()])
    );
}

#[gpui::test]
fn an_animation_follows_the_test_clock_and_reduced_motion_skips_it(cx: &mut TestAppContext) {
    let draw = |_: &mut Window| {
        div().child(
            div()
                .h(px(10.))
                .debug_selector(|| "bar".into())
                .with_animation(
                    "grow",
                    Animation::new(Duration::from_secs(1)),
                    |bar, delta| bar.w(px(100. * delta)),
                ),
        )
    };
    let (view, cx) = cx.add_window_view(|_, _| Scene(draw));
    let frame = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        width_of(cx, "bar")
    };
    assert_eq!(frame(cx), 0.);
    cx.executor().advance_clock(Duration::from_millis(500));
    assert_eq!(frame(cx), 50.);

    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(frame(cx), 100.);
}

#[gpui::test]
fn an_accessible_tree_is_available_after_activation(cx: &mut TestAppContext) {
    let (_view, cx) = cx.add_window_view(|_, _| {
        Scene(|_: &mut Window| {
            div()
                .id("save")
                .role(Role::Button)
                .on_click(|_, _, _| ())
                .child(gpui::text!("Save changes"))
                .child("not exposed")
        })
    });
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("a tree");
    assert!(tree.contains("Save changes"));
    assert!(!tree.contains("not exposed"));
}
