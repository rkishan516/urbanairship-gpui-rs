//! The pages of the demo, one for each part of the SDK.

mod audience;
mod events;
mod flags;
mod forms;
mod messages;
mod notifications;
mod preferences;
mod settings;

use gpui::{AnyView, App, AppContext, Entity, Window};

use crate::inspector::Inspector;

pub struct Page {
    pub name: &'static str,
    pub view: AnyView,
}

/// The pages, and the dialogs and prompts that they open over the window.
pub fn all(
    inspector: &Entity<Inspector>,
    window: &mut Window,
    cx: &mut App,
) -> (Vec<Page>, Vec<AnyView>) {
    let channel = cx.new(|cx| audience::Audience::channel(inspector, window, cx));
    let contact = cx.new(|cx| audience::Audience::contact(inspector, window, cx));
    let notifications = cx.new(|cx| notifications::Notifications::new(window, cx));
    let forms = cx.new(|cx| forms::Forms::new(window, cx));
    let mut overlays = notifications.read(cx).prompts();
    overlays.push(forms.read(cx).modal());

    let page = |name, view: AnyView| Page { name, view };
    let pages = vec![
        page(
            "Messages",
            cx.new(|cx| messages::Messages::new(window, cx)).into(),
        ),
        page("Channel", channel.into()),
        page("Contact", contact.into()),
        page(
            "Events and screens",
            cx.new(|cx| events::Events::new(window, cx)).into(),
        ),
        page("Notifications", notifications.into()),
        page(
            "Preference center",
            cx.new(|cx| preferences::Preferences::new(window, cx))
                .into(),
        ),
        page("Forms", forms.into()),
        page(
            "Feature flags",
            cx.new(|cx| flags::Flags::new(window, cx)).into(),
        ),
        page(
            "Privacy and locale",
            cx.new(|cx| settings::Settings::new(window, cx)).into(),
        ),
    ];
    (pages, overlays)
}
