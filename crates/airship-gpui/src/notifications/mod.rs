//! Shows pushes, and tells the SDK what became of them.

mod cards;

use std::sync::Arc;

use airship::{Airship, OpenTarget, PushEvent, PushMessage};
use gpui::{
    App, AppContext, Entity, SharedString, SystemNotification, SystemNotificationAction,
    SystemNotificationResponse, Task,
};

use crate::{
    options::Notifications,
    sdk::{self, AirshipExt, Sdk},
    stage,
};

pub(crate) use cards::Cards;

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
    _follow: Option<Task<()>>,
}

#[derive(Clone)]
struct Shown {
    tag: SharedString,
    push: Arc<PushMessage>,
}

impl Notifier {
    pub fn start(mode: Notifications, airship: &Airship, cx: &mut App) -> Self {
        if let Notifications::System { app_id, app_name } = &mode {
            cx.set_app_identity(app_id, app_name);
            cx.on_system_notification_response(|response, cx| {
                handle_notification_response(&response, cx);
            });
        }
        let follow = (mode != Notifications::App).then(|| {
            let mut events = airship.push().events();
            cx.spawn(async move |cx| {
                while let Some(event) = events.recv().await {
                    cx.update(|cx| match event {
                        PushEvent::Show(push) => show(push, cx),
                        PushEvent::Close { push_id } => close(&push_id, cx),
                    });
                }
            })
        });
        Self {
            mode,
            shown: Vec::new(),
            cards: cx.new(|_| Cards::default()),
            _follow: follow,
        }
    }

    fn forget(&mut self, is_gone: impl Fn(&Shown) -> bool) -> Vec<Shown> {
        self.shown.extract_if(.., |shown| is_gone(shown)).collect()
    }
}

fn show(push: Arc<PushMessage>, cx: &mut App) {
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
        return bring_forward(cx);
    };
    let airship = cx.airship().push();
    let opens = match button {
        Some(id) => {
            drop(airship.notification_button_clicked(&push, id));
            push.button(id)
                .and_then(|button| button.actions.open.clone())
        }
        None => {
            drop(airship.notification_clicked(&push));
            push.actions.open.clone().or(Some(OpenTarget::App))
        }
    };
    if opens == Some(OpenTarget::App) {
        bring_forward(cx);
    }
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
