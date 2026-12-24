//! Shows pushes, and tells the SDK what became of them.

mod card;
mod cards;

use std::{mem, sync::Arc};

use airship::{Airship, Feature, OpenTarget, PushEvent, PushMessage};
use airship_ui::{ToastAlign, ToastEdge};
use futures::channel::oneshot;
use gpui::{
    App, AppContext, Entity, SharedString, Subscription, SystemNotification,
    SystemNotificationAction, SystemNotificationResponse, Task,
};

use crate::{
    options::Notifications,
    sdk::{self, AirshipExt, Sdk},
    stage,
};

use cards::Cards;
pub use cards::FocusNotifications;

/// Keeps the tags apart from those of the app.
const TAG_PREFIX: &str = "airship:";
/// Notifications that the system still shows but that this many others came after open the app
/// and nothing else. There is no word from the system when it removes one.
const MAX_REMEMBERED: usize = 100;

pub(crate) struct Notifier {
    mode: Notifications,
    /// The oldest comes first.
    shown: Vec<Shown>,
    pub cards: Entity<Cards>,
    /// Whether the app was asked for a window that is not there yet.
    is_opening: bool,
    _follow: Option<[Task<()>; 2]>,
    _keys: Option<Subscription>,
}

#[derive(Clone)]
struct Shown {
    tag: SharedString,
    push: Arc<PushMessage>,
}

impl Notifier {
    pub fn start(
        mode: Notifications,
        position: (ToastEdge, ToastAlign),
        airship: &Airship,
        cx: &mut App,
    ) -> Self {
        if let Notifications::System { app_id, app_name } = &mode {
            cx.set_app_identity(app_id, app_name);
            cx.on_system_notification_response(|response, cx| {
                handle_notification_response(&response, cx);
            });
        }
        let keys = (mode == Notifications::InApp).then(|| {
            cx.on_action(|_: &FocusNotifications, cx| focus_cards(cx));
            cards::bind_keys(cx)
        });
        let follow = (mode != Notifications::App).then(|| {
            let mut events = airship.push().events();
            let mut features = airship.privacy().changes();
            [
                cx.spawn(async move |cx| {
                    while let Some(event) = events.recv().await {
                        cx.update(|cx| match event {
                            PushEvent::Show(push) => show(push, cx),
                            PushEvent::Close { push_id } => close(&push_id, cx),
                        });
                    }
                }),
                cx.spawn(async move |cx| {
                    while let Some(enabled) = features.recv().await {
                        if !enabled.contains(&Feature::Push) {
                            cx.update(close_all);
                        }
                    }
                }),
            ]
        });
        Self {
            mode,
            shown: Vec::new(),
            cards: cx.new(|cx| Cards::new(position, cx)),
            is_opening: false,
            _follow: follow,
            _keys: keys,
        }
    }

    fn forget(&mut self, is_gone: impl Fn(&Shown) -> bool) -> Vec<Shown> {
        self.shown.extract_if(.., |shown| is_gone(shown)).collect()
    }
}

fn show(push: Arc<PushMessage>, cx: &mut App) {
    if !cx.airship().privacy().is_enabled(Feature::Push) {
        return;
    }
    let tag = push.tag.as_deref().unwrap_or(&push.push_id);
    let tag = SharedString::from(format!("{TAG_PREFIX}{tag}"));
    let Some((mode, cards)) = sdk::update(cx, |sdk| {
        let notifier = &mut sdk.notifier;
        notifier.forget(|shown| shown.tag == tag);
        if notifier.shown.len() == MAX_REMEMBERED {
            notifier.shown.remove(0);
        }
        notifier.shown.push(Shown {
            tag: tag.clone(),
            push: push.clone(),
        });
        (notifier.mode.clone(), notifier.cards.clone())
    }) else {
        return;
    };
    if mode == Notifications::InApp {
        cards.update(cx, |cards, cx| cards.show(tag, push, cx));
        return;
    }
    let actions = push.buttons.iter().map(|button| SystemNotificationAction {
        id: button.id.clone().into(),
        label: button.label.clone().into(),
    });
    let alert = push.alert.clone().unwrap_or_default();
    // The system shows the name of the app above the text already.
    let (title, body) = match &push.title {
        Some(title) => (title.clone(), alert),
        None => (alert, String::new()),
    };
    cx.show_system_notification(SystemNotification {
        tag,
        title: title.into(),
        body: body.into(),
        actions: actions.collect(),
    });
}

/// The SDK takes a notification back.
fn close(push_id: &str, cx: &mut App) {
    let gone = sdk::update(cx, |sdk| {
        sdk.notifier.forget(|shown| shown.push.push_id == push_id)
    });
    for Shown { tag, .. } in gone.into_iter().flatten() {
        remove(&tag, cx);
    }
}

/// The user or the app has switched pushes off.
fn close_all(cx: &mut App) {
    let shown = cx.global::<Sdk>().notifier.shown.clone();
    for Shown { tag, .. } in shown {
        remove(&tag, cx);
        dismissed(&tag, cx);
    }
}

/// The key goes on to the app if there is nothing to focus.
fn focus_cards(cx: &mut App) {
    // The key stays bound when `init` failed.
    let sdk = cx.try_global::<Sdk>();
    let cards = sdk.map(|sdk| sdk.notifier.cards.clone());
    let cards = cards.filter(|cards| !cards.read(cx).is_empty());
    let window = stage::drawn_front(cx)
        .map(|place| place.window)
        .filter(|window| cx.active_window().is_none_or(|active| active == *window));
    let (Some(cards), Some(window)) = (cards, window) else {
        return cx.propagate();
    };
    // The window is in the middle of handling the key.
    cx.defer(move |cx| {
        window
            .update(cx, |_, window, cx| {
                cards.update(cx, |cards, cx| cards.switch_focus(window, cx));
            })
            .ok();
    });
}

fn remove(tag: &SharedString, cx: &mut App) {
    let notifier = &cx.global::<Sdk>().notifier;
    if notifier.mode == Notifications::InApp {
        let cards = notifier.cards.clone();
        cards.update(cx, |cards, cx| cards.remove(tag, cx));
    } else {
        cx.dismiss_system_notification(tag).detach();
    }
}

/// Runs what the user chose on a system notification, and returns false if it is not Airship's.
///
/// Only for apps with [`Notifications::SystemSharedWithApp`]: call it in the app's handler for
/// `App::on_system_notification_response`.
pub fn handle_notification_response(response: &SystemNotificationResponse, cx: &mut App) -> bool {
    if !response.tag.starts_with(TAG_PREFIX) {
        return false;
    }
    let button = response.action_id.as_deref().filter(|id| !id.is_empty());
    respond(&response.tag, button, cx);
    true
}

/// The user clicked a notification or one of its buttons.
fn respond(tag: &SharedString, button: Option<&str>, cx: &mut App) {
    let clicked = sdk::update(cx, |sdk| {
        sdk.notifier.forget(|shown| shown.tag == *tag).pop()
    });
    let Some(push) = clicked.flatten().map(|shown| shown.push) else {
        // From an earlier run of the app, or long ago.
        return with_window(bring_forward, cx);
    };
    let actions = match button {
        Some(id) => push.button(id).map(|button| &button.actions),
        None => Some(&push.actions),
    };
    let opens = actions.and_then(|actions| actions.open.clone());
    let opens = opens.or(button.is_none().then_some(OpenTarget::App));
    let shows_message = actions.is_some_and(|actions| actions.scene.is_some());
    let brings_forward = opens == Some(OpenTarget::App);

    let button = button.map(str::to_owned);
    let click = move |cx: &mut App| {
        let airship = cx.airship().push();
        match button {
            Some(id) => drop(airship.notification_button_clicked(&push, &id)),
            None => drop(airship.notification_clicked(&push)),
        }
        if brings_forward {
            bring_forward(cx);
        }
    };
    if brings_forward || shows_message {
        with_window(click, cx);
    } else {
        click(cx);
    }
}

/// Runs `then` once the app has a window, if it says how to open one.
fn with_window(then: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    let open = cx.try_global::<Sdk>();
    let open = open.and_then(|sdk| sdk.hooks.open_window.clone());
    let Some(open) = open.filter(|_| cx.windows().is_empty()) else {
        return then(cx);
    };
    let is_opening = |is_opening, cx: &mut App| {
        sdk::update(cx, |sdk| {
            mem::replace(&mut sdk.notifier.is_opening, is_opening)
        })
    };
    if is_opening(true, cx) == Some(false) {
        open(cx);
    }
    let (ready, has_layer) = oneshot::channel();
    stage::when_ready(ready, cx);
    cx.spawn(async move |cx| {
        // Even if no window came, the click counts.
        let _ = has_layer.await;
        cx.update(|cx| {
            is_opening(false, cx);
            then(cx);
        });
    })
    .detach();
}

/// The user closed a notification, or did not look at it.
fn dismissed(tag: &SharedString, cx: &mut App) {
    let gone = sdk::update(cx, |sdk| sdk.notifier.forget(|shown| shown.tag == *tag));
    for Shown { push, .. } in gone.into_iter().flatten() {
        cx.airship().push().notification_dismissed(&push);
    }
}

fn bring_forward(cx: &mut App) {
    // A window may be in the middle of an update, as when the click was on a card in it.
    cx.defer(|cx| {
        cx.activate(true);
        let window = stage::front_window(cx).or_else(|| cx.windows().first().copied());
        if let Some(window) = window {
            window
                .update(cx, |_, window, _| window.activate_window())
                .ok();
        }
    });
}
