//! The contact's email addresses and phone numbers: adding, confirming and removing them.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use airship_core::{Error, Result};
use airship_remote::preference_center::{ActionMessage, ManagementAction, Resend};
use futures::future::BoxFuture;
use gpui::{AppContext, Context, EntityId, SharedString, Task, Window};

use super::{
    Notice, PreferenceCenterEvent, PreferenceCenterView,
    address_form::{AddressForm, Mistake},
};
use crate::{
    rows::{AddControl, Content, KnownChannels, Row},
    services::{AddedChannel, ContactChannel, ContactChannelServices},
    text::PreferenceCenterText,
};

/// The definition may ask for any wait. Nobody keeps a window open for longer than this.
const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

/// Belongs to one contact, and is replaced as a whole when the contact changes.
#[derive(Default)]
pub(super) struct Addresses {
    /// `None` if the host does not manage them, or if they never loaded.
    channels: Option<Vec<ContactChannel>>,
    load_failed: bool,
    /// The ids of the channels that are being removed, which are off the screen already.
    removing: HashSet<String>,
    /// The buttons that send another confirmation and are not available yet.
    waiting: HashMap<SharedString, Task<()>>,
    pub(super) dialog: Option<Dialog>,
}

pub(super) enum Dialog {
    Add(Box<AddressForm>),
    Remove {
        channel: ContactChannel,
        action: Box<ManagementAction>,
    },
    Message(ActionMessage),
}

impl Addresses {
    pub(super) fn shown(&self) -> Option<KnownChannels> {
        if self.channels.is_none() && !self.load_failed {
            return None;
        }
        let channels = self.channels.iter().flatten();
        let stays = |channel: &&ContactChannel| !self.removing.contains(&channel.channel_id);
        Some(KnownChannels {
            channels: channels.filter(stays).cloned().collect(),
            load_failed: self.load_failed,
        })
    }

    pub(super) fn hold_back_resends(&self, rows: &mut [Row]) {
        for row in rows {
            if let Row::Item(item, _) = row
                && let Content::Addresses(addresses) = &mut item.content
            {
                for address in &mut addresses.channels {
                    let resend = &mut address.resend;
                    resend.take_if(|resend| self.waiting.contains_key(&resend.key));
                }
            }
        }
    }
}

impl PreferenceCenterView {
    /// Takes the loaded channels, or `None` if there are none to show here.
    ///
    /// One that joins those on screen has probably just got its confirmation message, so the
    /// button for another one has to wait. Those of the first list may have been waiting for days.
    pub(super) fn channels_loaded(
        &mut self,
        channels: Option<Result<Vec<ContactChannel>>>,
        cx: &mut Context<Self>,
    ) {
        let channels = match channels.transpose() {
            Ok(channels) => channels,
            Err(error) => {
                self.addresses.load_failed = true;
                cx.emit(PreferenceCenterEvent::ContactChannelFailed(error));
                return;
            }
        };
        self.addresses.load_failed = false;
        let Some(known) = std::mem::replace(&mut self.addresses.channels, channels) else {
            return;
        };
        let known: HashSet<String> = known.into_iter().map(|it| it.channel_id).collect();
        let Some(ledger) = &self.ledger else {
            return;
        };
        let rows = self.rows(ledger, cx);
        let added = rows
            .iter()
            .flat_map(Row::addresses)
            .filter(|address| !known.contains(&address.channel.channel_id));
        for control in added.filter_map(|address| address.resend.as_ref()) {
            self.hold_back(control.key.clone(), &control.resend, cx);
        }
    }

    pub(super) fn address_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(Dialog::Add(form)) = &mut self.addresses.dialog
            && form.error.is_some()
        {
            form.error = None;
            cx.notify();
        }
    }

    fn hold_back(&mut self, key: SharedString, resend: &Resend, cx: &mut Context<Self>) {
        let wait = Duration::from_secs(resend.interval).min(LONGEST_WAIT);
        if wait.is_zero() {
            return;
        }
        let timer = cx.background_executor().timer(wait);
        let waited = key.clone();
        let wait = cx.spawn(async move |view, cx| {
            timer.await;
            let _ = view.update(cx, |view, cx| {
                view.addresses.waiting.remove(&waited);
                cx.notify();
            });
        });
        self.addresses.waiting.insert(key, wait);
    }

    pub(super) fn resend(
        &mut self,
        key: SharedString,
        resend: Resend,
        channel: ContactChannel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.hold_back(key.clone(), &resend, cx);
        self.manage(
            |services| services.resend_opt_in(channel),
            move |view, result, window, cx| match result {
                Ok(()) => view.tell(resend.on_success, window, cx),
                Err(error) => {
                    view.addresses.waiting.remove(&key);
                    view.tell_channel_failed(error, cx);
                }
            },
            window,
            cx,
        );
        cx.notify();
    }

    pub(super) fn remove(
        &mut self,
        channel: ContactChannel,
        action: ManagementAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = channel.channel_id.clone();
        self.addresses.removing.insert(id.clone());
        self.notice = None;
        self.close_dialog(cx);
        self.manage(
            |services| services.remove(channel),
            move |view, result, window, cx| {
                view.addresses.removing.remove(&id);
                if let Err(error) = result {
                    view.tell_channel_failed(error, cx);
                    return;
                }
                if let Some(channels) = &mut view.addresses.channels {
                    channels.retain(|channel| channel.channel_id != id);
                }
                view.refresh(cx);
                view.tell(action.view.on_submit, window, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn open_add(
        &mut self,
        control: AddControl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = AddressForm::new(control, window, cx);
        self.open(Dialog::Add(Box::new(form)), window, cx);
    }

    pub(super) fn open(&mut self, dialog: Dialog, window: &Window, cx: &mut Context<Self>) {
        // Nothing here has focus if this dialog takes the place of another.
        if let Some(control) = self.focused_control(window) {
            self.dialog_opener = Some(control);
        }
        self.addresses.dialog = Some(dialog);
        cx.notify();
    }

    pub(super) fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.addresses.dialog = None;
        cx.notify();
    }

    /// Checks the address in the open dialog and adds it.
    pub(super) fn submit_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Add(form)) = &mut self.addresses.dialog else {
            return;
        };
        if form.sending {
            return;
        }
        cx.notify();
        let Some(address) = form.address(cx) else {
            form.error = Some(Mistake::Invalid);
            window.focus(&form.focus_handle(cx), cx);
            return;
        };
        form.error = None;
        form.sending = true;
        let form = form.id();
        self.manage(
            |services| services.add(address),
            move |view, result, window, cx| view.address_answered(form, result, window, cx),
            window,
            cx,
        );
    }

    /// The dialog may be closed by now, or be another one.
    fn address_answered(
        &mut self,
        form: EntityId,
        result: Result<AddedChannel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut open = match &mut self.addresses.dialog {
            Some(Dialog::Add(open)) if open.id() == form => Some(open),
            _ => None,
        };
        if let Some(open) = &mut open {
            open.sending = false;
        }
        match result {
            Ok(AddedChannel::Added) => {
                if let Some(message) = open.map(|open| open.action.view.on_submit.clone()) {
                    self.close_dialog(cx);
                    if message.is_some() {
                        // The dialog stays open with other content, so it moves no focus itself.
                        window.focus(&self.dialog_focus.submit, cx);
                    }
                    self.tell(message, window, cx);
                }
                self.refresh(cx);
            }
            Ok(AddedChannel::Invalid) => {
                if let Some(open) = open {
                    open.error = Some(Mistake::Invalid);
                    window.focus(&open.focus_handle(cx), cx);
                }
            }
            Err(error) => {
                match open {
                    Some(open) => {
                        open.error = Some(Mistake::Failed);
                        window.focus(&open.focus_handle(cx), cx);
                    }
                    None => self.notify_user(Notice::ActionFailed, cx),
                }
                cx.emit(PreferenceCenterEvent::ContactChannelFailed(error));
            }
        }
        cx.notify();
    }

    /// Shows what the preference center has to say, unless the user is busy in another dialog.
    fn tell(&mut self, message: Option<ActionMessage>, window: &Window, cx: &mut Context<Self>) {
        let Some(message) = message.filter(|_| self.addresses.dialog.is_none()) else {
            return;
        };
        self.open(Dialog::Message(message), window, cx);
    }

    fn tell_channel_failed(&mut self, error: Error, cx: &mut Context<Self>) {
        self.notify_user(Notice::ActionFailed, cx);
        cx.emit(PreferenceCenterEvent::ContactChannelFailed(error));
    }

    /// Runs a request to its end and hands the answer to `then`, unless the contact has changed.
    fn manage<T: Send + 'static>(
        &self,
        request: impl for<'a> FnOnce(&'a dyn ContactChannelServices) -> BoxFuture<'a, Result<T>>
        + Send
        + 'static,
        then: impl FnOnce(&mut Self, Result<T>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let services = self.services.clone();
        let answer = cx.background_spawn(async move {
            match services.contact_channels() {
                Some(services) => request(services).await,
                None => Err(Error::UnsupportedContext("contact channels".into())),
            }
        });
        let contact = self.contact;
        cx.spawn_in(window, async move |view, cx| {
            let result = answer.await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.contact == contact {
                    then(view, result, window, cx);
                }
            });
        })
        .detach();
    }
}

/// Airship hides most of an address behind asterisks, which nobody wants to have read out.
pub(super) fn spoken_address(address: &str, text: &PreferenceCenterText) -> SharedString {
    let parts: Vec<&str> = address.split('*').collect();
    let mut spoken = String::new();
    for (ix, part) in parts.iter().enumerate() {
        if ix > 0 && (!part.is_empty() || ix + 1 == parts.len()) {
            spoken.push_str(&format!(" {} ", text.hidden));
        }
        spoken.push_str(part);
    }
    spoken.trim().to_owned().into()
}
