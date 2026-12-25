use std::{collections::VecDeque, sync::Arc, time::Duration};

use airship_channel::EmailOptions;
use airship_core::{
    Error, MemoryStorage, Result,
    testing::{TEST_EPOCH_MS, TestClock},
};
use airship_forms::{Environment, OptInServices, OptInStatus, SubscriptionServices};
use airship_ui::{Button, FocusScope};
use async_trait::async_trait;
use futures::{FutureExt, channel::oneshot};
use gpui::{
    App, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyUpEvent, Keystroke,
    Modifiers, ParentElement, Render, StatefulInteractiveElement, Styled, TestAppContext,
    VisualTestContext, Window, div,
};
use parking_lot::Mutex;

/// What survives when the app quits, and the time.
#[derive(Clone)]
pub struct Computer {
    pub clock: TestClock,
    pub storage: MemoryStorage,
}

impl Computer {
    pub fn new() -> Self {
        Self {
            clock: TestClock::new(TEST_EPOCH_MS),
            storage: MemoryStorage::default(),
        }
    }

    pub fn environment(&self, locale: &str) -> Environment {
        Environment {
            clock: Arc::new(self.clock.clone()),
            storage: Arc::new(self.storage.clone()),
            locale: locale.parse().expect("a valid locale"),
            images: Arc::new(|_| async { Err(std::io::Error::other("offline").into()) }.boxed()),
            open_url: Arc::new(|url, cx| cx.open_url(url)),
        }
    }

    pub fn wait(&self, seconds: u64, cx: &mut VisualTestContext) {
        self.wait_millis(seconds * 1000, cx);
    }

    pub fn wait_millis(&self, millis: u64, cx: &mut VisualTestContext) {
        let time = Duration::from_millis(millis);
        self.clock.advance(time);
        cx.executor().advance_clock(time);
        settle(cx);
    }
}

pub fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// A host window with a control of its own above the view under test.
pub struct Host<V> {
    pub view: Entity<V>,
    focus: FocusHandle,
}

impl<V: Render> Render for Host<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .focus_scope()
            .size_full()
            .child(
                Button::new("host")
                    .debug_selector(|| "host".into())
                    .aria_label("Host button")
                    .size_8(),
            )
            .child(self.view.clone())
    }
}

/// Opens a window. Dropping the returned entity does not close it.
pub fn show<V: Render>(
    cx: &mut TestAppContext,
    view: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(airship_ui::init);
    let (host, cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let focus = cx.focus_handle();
        // Without any focus, GPUI hands keys to nobody.
        window.focus(&focus, cx);
        Host {
            view: view(window, cx),
            focus,
        }
    });
    cx.simulate_accessibility_activation();
    settle(cx);
    (host.read_with(cx, |host, _| host.view.clone()), cx)
}

pub fn quit(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
}

pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    settle(cx);
}

/// Presses and releases keys.
pub fn press(cx: &mut VisualTestContext, keys: &'static str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).expect("a valid key"),
        });
    }
    settle(cx);
}

/// Replaces what is in a field.
pub fn fill(cx: &mut VisualTestContext, field: &'static str, text: &str) {
    click(cx, field);
    let clear = if cfg!(target_os = "macos") {
        "cmd-a backspace"
    } else {
        "ctrl-a backspace"
    };
    press(cx, clear);
    cx.simulate_input(text);
    settle(cx);
}

/// Whether assistive technology finds this text on screen.
pub fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    settle(cx);
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    format!("{tree:?}").contains(text)
}

/// What assistive technology calls the parts with this role, such as `Form` or `Status`.
pub fn names(cx: &mut VisualTestContext, role: &str) -> Vec<String> {
    settle(cx);
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree: serde_json::Value =
        serde_json::from_str(&tree.unwrap_or_default()).unwrap_or_default();
    let nodes = tree["nodes"].as_object().into_iter().flatten();
    nodes
        .filter(|(_, node)| node["aria"]["role"] == role)
        .filter_map(|(_, node)| node["aria"]["label"].as_str().map(String::from))
        .collect()
}

/// An email or SMS registration that reached the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Sent {
    Email(String, EmailOptions),
    Sms(String, String),
}

/// A server that takes every address, except when told otherwise.
#[derive(Default)]
pub struct Server {
    pub sent: Mutex<Vec<Sent>>,
    failures: Mutex<VecDeque<Error>>,
    held: Mutex<Option<oneshot::Receiver<()>>>,
}

impl Server {
    pub fn fail_next(&self, error: Error) {
        self.failures.lock().push_back(error);
    }

    /// The next answer comes only once the returned sender is used.
    pub fn hold_next(&self) -> oneshot::Sender<()> {
        let (release, held) = oneshot::channel();
        *self.held.lock() = Some(held);
        release
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent.lock().clone()
    }

    async fn answer(&self, sent: Sent) -> Result<String> {
        self.sent.lock().push(sent);
        let held = self.held.lock().take();
        if let Some(held) = held {
            held.await.ok();
        }
        match self.failures.lock().pop_front() {
            Some(error) => Err(error),
            None => Ok(format!("channel-{}", self.sent.lock().len())),
        }
    }
}

#[async_trait]
impl SubscriptionServices for Server {
    async fn register_email(&self, address: &str, options: EmailOptions) -> Result<String> {
        self.answer(Sent::Email(address.into(), options)).await
    }

    async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String> {
        self.answer(Sent::Sms(msisdn.into(), sender.into())).await
    }
}

/// The notification settings of a user.
pub struct Notifications {
    pub status: Mutex<OptInStatus>,
    pub refusal: Option<Error>,
}

impl Notifications {
    pub fn new(status: OptInStatus) -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new(status),
            refusal: None,
        })
    }
}

#[async_trait]
impl OptInServices for Notifications {
    async fn status(&self) -> OptInStatus {
        *self.status.lock()
    }

    async fn opt_in(&self) -> Result<()> {
        if let Some(error) = &self.refusal {
            return Err(error.clone());
        }
        *self.status.lock() = OptInStatus::OptedIn;
        Ok(())
    }
}
