mod address_form;
mod address_list;
mod addresses;
mod dialog;
mod draw;
mod focus;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use airship_core::{Error, Result};
use airship_remote::preference_center::{
    AlertButton, ConditionState, Item, PreferenceCenter, PreferenceCenterState, Section,
    SubscriptionEdit, Toggle,
};
use airship_ui::{ImageLoader, ImageState, RemoteImage};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, ScrollHandle,
    SharedString, Subscription, Task, Window,
};

use crate::{
    ledger::Ledger,
    rows::{Row, rows},
    services::{ContactChannel, PreferenceCenterServices},
    text::PreferenceCenterText,
    theme::PreferenceCenterTheme,
};
use addresses::Addresses;
use dialog::DialogFocus;

/// Why there is no preference center on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadFailure {
    /// No preference center has the wanted id, or it was taken away.
    NotFound,
    Error(Error),
}

/// What happened in a [`PreferenceCenterView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreferenceCenterEvent {
    /// The definition and the subscriptions arrived, also after a refresh.
    Loaded,
    /// The view keeps showing what it had if a refresh ends with [`LoadFailure::Error`].
    LoadFailed(LoadFailure),
    Saved(Vec<SubscriptionEdit>),
    /// The user has been told, and the toggles went back.
    SaveFailed {
        edits: Vec<SubscriptionEdit>,
        error: Error,
    },
    /// The actions of an alert's button failed. The user has been told.
    ActionsFailed(Error),
    /// The addresses of the contact could not be loaded, or one could not be added, confirmed or
    /// removed. The user has been told.
    ContactChannelFailed(Error),
}

/// One preference center: what the user can hear about, and a control for each choice.
///
/// A choice shows at once and is saved in the background. If saving fails it goes back and a
/// message says so. Saving goes on after the view is dropped until the last choice is through.
///
/// The view fills its parent and scrolls. Focus it, for example with
/// `window.focus(&view.focus_handle(cx), cx)`, to let the keyboard work right away.
pub struct PreferenceCenterView {
    id: String,
    services: Arc<dyn PreferenceCenterServices>,
    images: ImageLoader,
    theme: PreferenceCenterTheme,
    text: PreferenceCenterText,
    conditions: ConditionState,
    screen: Screen,
    /// Outlives a definition that is taken away, so that pending choices are never lost.
    ledger: Option<Entity<Ledger>>,
    addresses: Addresses,
    /// Counts the contacts, so that an answer for a former one is not taken for the current one.
    contact: u64,
    dialog_focus: DialogFocus,
    /// The control that gets focus back from the dialog.
    dialog_opener: Option<SharedString>,
    notice: Option<Notice>,
    /// The alert buttons whose actions have not finished.
    running: HashSet<SharedString>,
    icons: HashMap<SharedString, Entity<RemoteImage>>,
    focus: FocusHandle,
    controls: HashMap<SharedString, FocusHandle>,
    /// The control that had focus in the last frame.
    focused: Option<SharedString>,
    scroll: ScrollHandle,
    /// Nothing is loaded for a page that nobody has opened.
    was_drawn: bool,
    is_loading: bool,
    /// The definition that the view has been told of and has not compared with its own yet.
    announced: Option<Option<PreferenceCenter>>,
    /// Replacing it cancels the load before.
    _load: Task<()>,
    _appearance: Subscription,
}

enum Screen {
    Loading,
    Failed(LoadFailure),
    Ready,
}

enum Notice {
    /// Holds the names of what went back.
    SaveFailed(Vec<SharedString>),
    ActionFailed,
}

impl EventEmitter<PreferenceCenterEvent> for PreferenceCenterView {}

impl Focusable for PreferenceCenterView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PreferenceCenterView {
    /// Shows the preference center `id`, which loads when the view is drawn for the first time.
    /// `images` loads the icons of alerts.
    pub fn new(
        id: impl Into<String>,
        services: Arc<dyn PreferenceCenterServices>,
        images: ImageLoader,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        airship_ui::init(cx);
        Self {
            id: id.into(),
            services,
            images,
            theme: PreferenceCenterTheme::default(),
            text: PreferenceCenterText::default(),
            conditions: ConditionState::default(),
            screen: Screen::Loading,
            ledger: None,
            addresses: Addresses::default(),
            contact: 0,
            dialog_focus: DialogFocus {
                submit: cx.focus_handle(),
                cancel: cx.focus_handle(),
            },
            dialog_opener: None,
            notice: None,
            running: HashSet::new(),
            icons: HashMap::new(),
            focus: cx.focus_handle(),
            controls: HashMap::new(),
            focused: None,
            scroll: ScrollHandle::new(),
            was_drawn: false,
            is_loading: false,
            announced: None,
            _load: Task::ready(()),
            _appearance: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
        }
    }

    pub fn set_theme(&mut self, theme: PreferenceCenterTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    pub fn set_text(&mut self, text: PreferenceCenterText, cx: &mut Context<Self>) {
        self.text = text;
        cx.notify();
    }

    /// Shows and hides what depends on `conditions`. Nothing is known to be true until told.
    pub fn set_conditions(&mut self, conditions: ConditionState, cx: &mut Context<Self>) {
        self.conditions = conditions;
        if let Some(ledger) = &self.ledger {
            ledger.update(cx, |ledger, _| ledger.set_conditions(conditions));
        }
        cx.notify();
    }

    /// Loads the definition and the subscriptions again, without losing a choice that is not
    /// saved yet.
    ///
    /// Call it when either may have changed. What is on screen stays there until the answer comes.
    /// It does nothing before the view was drawn for the first time.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.was_drawn {
            return;
        }
        if let Some(ledger) = &self.ledger {
            ledger.update(cx, |ledger, _| ledger.load_began());
        }
        if matches!(self.screen, Screen::Failed(_)) {
            self.screen = Screen::Loading;
        }
        self.is_loading = true;
        let load = cx.background_spawn(load(self.services.clone(), self.id.clone()));
        self._load = cx.spawn(async move |view, cx| {
            let loaded = load.await;
            // Fails only once the view is gone, and then nobody waits for the answer.
            let _ = view.update(cx, |view, cx| {
                view.is_loading = false;
                view.load_finished(loaded, cx);
                view.catch_up(cx);
            });
        });
        cx.notify();
    }

    /// Loads again unless `center` is what the view has already. Call it with the current
    /// definition, or `None` if there is none, when it may have changed.
    pub fn definition_changed(&mut self, center: Option<PreferenceCenter>, cx: &mut Context<Self>) {
        self.announced = Some(center);
        if !self.is_loading {
            self.catch_up(cx);
        }
    }

    fn catch_up(&mut self, cx: &mut Context<Self>) {
        let Some(announced) = self.announced.take() else {
            return;
        };
        let is_up_to_date = match (&self.screen, &self.ledger) {
            (Screen::Ready, Some(ledger)) => {
                announced.as_ref() == Some(ledger.read(cx).shown().center())
            }
            (Screen::Failed(LoadFailure::NotFound), _) => announced.is_none(),
            _ => false,
        };
        if !is_up_to_date {
            self.refresh(cx);
        }
    }

    /// Loads the preference center for another contact. Call it when one takes the place of
    /// another, for example because somebody else signed in.
    ///
    /// The former contact's subscriptions leave the screen at once, and what it chose for itself
    /// but was not on its way yet is never saved. What was chosen for this installation still is.
    pub fn contact_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(ledger) = &self.ledger {
            ledger.update(cx, |ledger, _| ledger.contact_changed());
        }
        self.addresses = Addresses::default();
        self.contact += 1;
        self.notice = None;
        self.screen = Screen::Loading;
        self.refresh(cx);
    }

    fn load_finished(&mut self, loaded: Result<Option<Loaded>>, cx: &mut Context<Self>) {
        let failure = match loaded {
            Ok(Some(Loaded {
                mut state,
                channels,
            })) => {
                state.set_conditions(self.conditions);
                let used_icons = icons(state.center());
                match &self.ledger {
                    Some(ledger) => ledger.update(cx, |ledger, _| ledger.load_finished(state)),
                    None => self.ledger = Some(cx.new(|_| Ledger::new(state))),
                }
                self.channels_loaded(channels, cx);
                self.icons.retain(|url, icon| {
                    // A refresh is another chance for an icon that did not load.
                    used_icons.contains(url) && icon.read(cx).state() != ImageState::Failed
                });
                self.screen = Screen::Ready;
                cx.emit(PreferenceCenterEvent::Loaded);
                cx.notify();
                return;
            }
            Ok(None) => LoadFailure::NotFound,
            Err(error) => LoadFailure::Error(error),
        };
        let keeps_content = matches!(
            (&self.screen, &failure),
            (Screen::Ready, LoadFailure::Error(_))
        );
        if !keeps_content {
            self.screen = Screen::Failed(failure.clone());
        }
        cx.emit(PreferenceCenterEvent::LoadFailed(failure));
        cx.notify();
    }

    fn choose(&mut self, toggle: Toggle, on: bool, cx: &mut Context<Self>) {
        let Some(ledger) = self.ledger.clone() else {
            return;
        };
        self.notice = None;
        ledger.update(cx, |ledger, _| ledger.choose(toggle, on));
        self.save_choices(ledger, cx);
        cx.notify();
    }

    /// Saves batch after batch until nothing is left, also if the view goes away meanwhile.
    fn save_choices(&self, ledger: Entity<Ledger>, cx: &mut Context<Self>) {
        let Some(mut edits) = ledger.update(cx, |ledger, _| ledger.begin_save()) else {
            return;
        };
        let services = self.services.clone();
        cx.spawn(async move |view, cx| {
            loop {
                let save = {
                    let (services, edits) = (services.clone(), edits.clone());
                    cx.background_spawn(async move { services.save(edits).await })
                };
                let event = match save.await {
                    Ok(()) => {
                        ledger.update(cx, |ledger, _| ledger.save_succeeded());
                        PreferenceCenterEvent::Saved(edits)
                    }
                    Err(error) => {
                        let went_back = ledger.update(cx, |ledger, _| ledger.save_failed());
                        let _ = view.update(cx, |view, cx| view.tell_went_back(&went_back, cx));
                        PreferenceCenterEvent::SaveFailed { edits, error }
                    }
                };
                let _ = view.update(cx, |_, cx| {
                    cx.emit(event);
                    cx.notify();
                });
                match ledger.update(cx, |ledger, _| ledger.begin_save()) {
                    Some(next) => edits = next,
                    None => break,
                }
            }
        })
        .detach();
    }

    fn rows(&self, ledger: &Entity<Ledger>, cx: &App) -> Vec<Row> {
        let known = self.addresses.shown();
        let mut rows = rows(ledger.read(cx).shown(), known.as_ref());
        self.addresses.hold_back_resends(&mut rows);
        rows
    }

    fn tell_went_back(&mut self, toggles: &[Toggle], cx: &mut Context<Self>) {
        let Some(ledger) = self.ledger.as_ref().filter(|_| !toggles.is_empty()) else {
            return;
        };
        let rows = self.rows(ledger, cx);
        let controls = || rows.iter().flat_map(|row| row.toggles());
        let names = toggles
            .iter()
            .filter_map(|toggle| controls().find(|control| control.toggle == *toggle))
            .map(|control| control.spoken.clone())
            .collect();
        self.notify_user(Notice::SaveFailed(names), cx);
    }

    fn run_actions(&mut self, key: SharedString, button: &AlertButton, cx: &mut Context<Self>) {
        if !self.running.insert(key.clone()) {
            return;
        }
        let (services, actions) = (self.services.clone(), button.actions.clone());
        let run = cx.background_spawn(async move { services.run_actions(actions).await });
        cx.spawn(async move |view, cx| {
            let result = run.await;
            let _ = view.update(cx, |view, cx| {
                view.running.remove(&key);
                if let Err(error) = result {
                    view.notify_user(Notice::ActionFailed, cx);
                    cx.emit(PreferenceCenterEvent::ActionsFailed(error));
                }
            });
        })
        .detach();
    }

    fn notify_user(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.notice = Some(notice);
        // The message takes room from the list, so the focused control may need to move.
        self.focused = None;
        cx.notify();
    }

    fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        cx.notify();
    }
}

/// The addresses of all icons of `center`, also of alerts that are hidden for now.
fn icons(center: &PreferenceCenter) -> HashSet<SharedString> {
    let items = center.sections.iter().flat_map(|section| match section {
        Section::Items(section) => section.items.as_slice(),
        Section::LabeledSectionBreak(_) => &[],
    });
    items
        .filter_map(|item| match item {
            Item::Alert(alert) => alert.display.icon.clone().map(SharedString::from),
            _ => None,
        })
        .collect()
}

struct Loaded {
    state: PreferenceCenterState,
    /// `None` if the center does not show them or the host does not manage them.
    channels: Option<Result<Vec<ContactChannel>>>,
}

async fn load(services: Arc<dyn PreferenceCenterServices>, id: String) -> Result<Option<Loaded>> {
    let Some(center) = services.center(&id).await? else {
        return Ok(None);
    };
    let mut state = PreferenceCenterState::new(center);
    let channel_lists = async {
        match state.uses_channel_lists() {
            true => services.channel_lists().await,
            false => Ok(Vec::new()),
        }
    };
    let contact_lists = async {
        match state.uses_contact_lists() {
            true => services.contact_lists().await,
            false => Ok(Default::default()),
        }
    };
    let channels = async {
        match services.contact_channels() {
            Some(services) if state.uses_contact_channels() => Some(services.list().await),
            _ => None,
        }
    };
    // The addresses are only one part of the center, so it works without them.
    let lists = async { futures::try_join!(channel_lists, contact_lists) };
    let (lists, channels) = futures::join!(lists, channels);
    let (channel_lists, contact_lists) = lists?;
    state.set_channel_lists(channel_lists);
    state.set_contact_lists(contact_lists);
    Ok(Some(Loaded { state, channels }))
}
