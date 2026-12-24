//! The preference center as the flat list of rows that is on screen.

use std::collections::{HashMap, HashSet};

use airship_remote::preference_center::{
    AlertButton, ContactManagement, ContactSubscriptionGroup, Display, GroupComponent, Item,
    ManagementAction, PreferenceCenterState, Registration, Resend, Scope, Section, Toggle,
};
use gpui::SharedString;

use crate::services::{ContactChannel, ContactChannelKind};

pub(crate) enum Row {
    Title(Heading),
    /// A label between sections.
    Break(SharedString),
    SectionTitle(Heading, Edges),
    Item(ItemRow, Edges),
    /// Stands in when there is no item at all.
    Empty,
}

#[derive(Clone)]
pub(crate) struct Heading {
    pub(crate) name: Option<SharedString>,
    pub(crate) description: Option<SharedString>,
}

/// Which ends of its section a row is at.
#[derive(Clone, Copy)]
pub(crate) struct Edges {
    pub(crate) first: bool,
    pub(crate) last: bool,
}

pub(crate) struct ItemRow {
    pub(crate) heading: Heading,
    pub(crate) content: Content,
}

pub(crate) enum Content {
    Switch(Control),
    Chips(Vec<Control>),
    Alert {
        icon: Option<SharedString>,
        button: Option<AlertControl>,
    },
    Addresses(Addresses),
}

/// What the view knows of the contact's email addresses and phone numbers.
pub(crate) struct KnownChannels {
    pub(crate) channels: Vec<ContactChannel>,
    /// There may be others, because the last attempt to load them failed.
    pub(crate) load_failed: bool,
}

/// The contact's email addresses or phone numbers.
pub(crate) struct Addresses {
    pub(crate) channels: Vec<Address>,
    /// Shown if there are none.
    pub(crate) empty: Option<SharedString>,
    /// The key of the button that loads them again. Only if they could not be loaded.
    pub(crate) retry: Option<SharedString>,
    pub(crate) add: Option<Box<AddControl>>,
}

pub(crate) struct Address {
    pub(crate) channel: ContactChannel,
    /// Says that the address is not confirmed yet.
    pub(crate) pending: Option<SharedString>,
    pub(crate) resend: Option<ResendControl>,
    pub(crate) remove: Option<RemoveControl>,
}

#[derive(Clone)]
pub(crate) struct AddControl {
    pub(crate) key: SharedString,
    pub(crate) action: ManagementAction,
    pub(crate) registration: Registration,
}

pub(crate) struct ResendControl {
    pub(crate) key: SharedString,
    pub(crate) resend: Resend,
}

pub(crate) struct RemoveControl {
    pub(crate) key: SharedString,
    pub(crate) action: ManagementAction,
}

pub(crate) struct Control {
    /// Unique on the screen, and the same after a refresh.
    pub(crate) key: SharedString,
    pub(crate) toggle: Toggle,
    pub(crate) on: bool,
    pub(crate) label: SharedString,
    /// What assistive technology reads, which has to make sense without the rows around it.
    pub(crate) spoken: SharedString,
}

pub(crate) struct AlertControl {
    pub(crate) key: SharedString,
    pub(crate) button: AlertButton,
}

impl Row {
    /// The switch or the chips of this row.
    pub(crate) fn toggles(&self) -> &[Control] {
        match self {
            Row::Item(item, _) => match &item.content {
                Content::Switch(control) => std::slice::from_ref(control),
                Content::Chips(chips) => chips,
                Content::Alert { .. } | Content::Addresses(_) => &[],
            },
            Row::Title(_) | Row::Break(_) | Row::SectionTitle(..) | Row::Empty => &[],
        }
    }

    pub(crate) fn addresses(&self) -> &[Address] {
        match self {
            Row::Item(item, _) => match &item.content {
                Content::Addresses(addresses) => &addresses.channels,
                Content::Switch(_) | Content::Chips(_) | Content::Alert { .. } => &[],
            },
            Row::Title(_) | Row::Break(_) | Row::SectionTitle(..) | Row::Empty => &[],
        }
    }

    /// The keys of everything here that can have focus.
    pub(crate) fn control_keys(&self) -> impl Iterator<Item = &SharedString> {
        let (retry, button) = match self {
            Row::Item(item, _) => match &item.content {
                Content::Alert { button, .. } => (None, button.as_ref().map(|button| &button.key)),
                Content::Addresses(addresses) => (
                    addresses.retry.as_ref(),
                    addresses.add.as_ref().map(|add| &add.key),
                ),
                Content::Switch(_) | Content::Chips(_) => (None, None),
            },
            _ => (None, None),
        };
        let addresses = self.addresses().iter().flat_map(|address| {
            let resend = address.resend.as_ref().map(|resend| &resend.key);
            resend
                .into_iter()
                .chain(address.remove.as_ref().map(|it| &it.key))
        });
        let toggles = self.toggles().iter().map(|control| &control.key);
        toggles.chain(addresses).chain(retry).chain(button)
    }
}

impl Heading {
    fn new(display: &Display) -> Self {
        let text = |text: &Option<String>| {
            text.as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(|text| SharedString::from(text.to_owned()))
        };
        Self {
            name: text(&display.name),
            description: text(&display.description),
        }
    }

    fn is_empty(&self) -> bool {
        self.name.is_none() && self.description.is_none()
    }

    fn spoken(&self) -> Option<SharedString> {
        self.name.clone().or_else(|| self.description.clone())
    }
}

/// `known` are the contact's addresses, or `None` if the host does not manage them.
pub(crate) fn rows(state: &PreferenceCenterState, known: Option<&KnownChannels>) -> Vec<Row> {
    let mut keys = Keys::default();
    let mut rows = Vec::new();
    let title = Heading::new(&state.center().display);
    if !title.is_empty() {
        rows.push(Row::Title(title));
    }
    for section in state.visible_sections() {
        match section {
            Section::LabeledSectionBreak(section) => {
                rows.extend(Heading::new(&section.display).name.map(Row::Break));
            }
            Section::Items(section) => {
                let title = Heading::new(&section.display);
                let has_title = !title.is_empty();
                let items: Vec<ItemRow> = section
                    .items
                    .iter()
                    .filter_map(|item| item_row(&section.id, item, state, known, &mut keys))
                    .collect();
                let count = items.len();
                if count == 0 {
                    continue;
                }
                if has_title {
                    let edges = Edges {
                        first: true,
                        last: false,
                    };
                    rows.push(Row::SectionTitle(title, edges));
                }
                rows.extend(items.into_iter().enumerate().map(|(ix, item)| {
                    let edges = Edges {
                        first: ix == 0 && !has_title,
                        last: ix + 1 == count,
                    };
                    Row::Item(item, edges)
                }));
            }
        }
    }
    if !rows.iter().any(|row| matches!(row, Row::Item(..))) {
        rows.push(Row::Empty);
    }
    rows
}

fn item_row(
    section_id: &str,
    item: &Item,
    state: &PreferenceCenterState,
    known: Option<&KnownChannels>,
    keys: &mut Keys,
) -> Option<ItemRow> {
    let mut key = |suffix: &str| keys.unique(format!("{section_id}/{}{suffix}", item.id()));
    let (display, content) = match item {
        Item::ChannelSubscription(channel) => {
            let toggle = Toggle::of_item(item)?;
            let control = switch(key(""), toggle, &channel.display, &channel.list_id, state);
            (&channel.display, Content::Switch(control))
        }
        Item::ContactSubscription(contact) => {
            let toggle = Toggle::of_item(item)?;
            let control = switch(key(""), toggle, &contact.display, &contact.list_id, state);
            (&contact.display, Content::Switch(control))
        }
        Item::ContactSubscriptionGroup(group) => {
            let chip = |(ix, component)| chip(key(&format!("/{ix}")), group, component, state);
            let chips = group.components.iter().enumerate().map(chip).collect();
            (&group.display, Content::Chips(chips))
        }
        Item::Alert(alert) => {
            let heading = Heading::new(&Display {
                name: alert.display.name.clone(),
                description: alert.display.description.clone(),
            });
            let content = Content::Alert {
                icon: alert.display.icon.clone().map(SharedString::from),
                button: alert.button.clone().map(|button| AlertControl {
                    key: key("/button"),
                    button,
                }),
            };
            return Some(ItemRow { heading, content });
        }
        Item::ContactManagement(item) => (
            &item.display,
            Content::Addresses(addresses(item, known?, key)),
        ),
    };
    Some(ItemRow {
        heading: Heading::new(display),
        content,
    })
}

fn addresses(
    item: &ContactManagement,
    known: &KnownChannels,
    mut key: impl FnMut(&str) -> SharedString,
) -> Addresses {
    let (kind, resend, can_add) = match &item.registration {
        Registration::Email(options) => (ContactChannelKind::Email, &options.resend, true),
        Registration::Sms(options) => {
            let can_add = !options.senders.is_empty();
            (ContactChannelKind::Sms, &options.resend, can_add)
        }
    };
    let address = |channel: &ContactChannel| {
        let id = &channel.channel_id;
        let resend = resend.as_ref().filter(|_| !channel.is_opted_in);
        Address {
            pending: resend.map(|resend| resend.message.clone().into()),
            resend: resend.map(|resend| ResendControl {
                key: key(&format!("/{id}/resend")),
                resend: resend.clone(),
            }),
            remove: item.remove.as_ref().map(|action| RemoveControl {
                key: key(&format!("/{id}/remove")),
                action: action.clone(),
            }),
            channel: channel.clone(),
        }
    };
    Addresses {
        channels: known
            .channels
            .iter()
            .filter(|channel| channel.kind == kind)
            .map(address)
            .collect(),
        empty: item
            .empty_message
            .clone()
            .filter(|_| !known.load_failed)
            .map(SharedString::from),
        retry: known.load_failed.then(|| key("/retry")),
        add: item.add.as_ref().filter(|_| can_add).map(|action| {
            Box::new(AddControl {
                key: key("/add"),
                action: action.clone(),
                registration: item.registration.clone(),
            })
        }),
    }
}

fn switch(
    key: SharedString,
    toggle: Toggle,
    display: &Display,
    list_id: &str,
    state: &PreferenceCenterState,
) -> Control {
    let spoken = Heading::new(display)
        .spoken()
        .unwrap_or_else(|| list_id.to_owned().into());
    Control {
        key,
        on: state.is_on(&toggle),
        toggle,
        label: spoken.clone(),
        spoken,
    }
}

fn chip(
    key: SharedString,
    group: &ContactSubscriptionGroup,
    component: &GroupComponent,
    state: &PreferenceCenterState,
) -> Control {
    let toggle = Toggle::of_component(&group.list_id, component);
    let label = Heading::new(&component.display).name.unwrap_or_else(|| {
        let scopes: Vec<&str> = component
            .scopes
            .iter()
            .copied()
            .map(Scope::as_str)
            .collect();
        scopes.join(", ").into()
    });
    let spoken = match Heading::new(&group.display).spoken() {
        Some(group) => format!("{group}, {label}").into(),
        None => label.clone(),
    };
    Control {
        key,
        on: state.is_on(&toggle),
        toggle,
        label,
        spoken,
    }
}

/// Keeps keys apart even if the definition repeats an id, because GPUI needs unique ones.
#[derive(Default)]
struct Keys {
    taken: HashSet<SharedString>,
    /// How often each key was asked for. Starting to count again for every item would take
    /// quadratic time in a center that repeats one id.
    copies: HashMap<String, usize>,
}

impl Keys {
    fn unique(&mut self, wanted: String) -> SharedString {
        let mut key = SharedString::from(wanted.clone());
        let copy = self.copies.entry(wanted.clone()).or_insert(1);
        while !self.taken.insert(key.clone()) {
            *copy += 1;
            key = format!("{wanted}#{copy}").into();
        }
        key
    }
}

#[cfg(test)]
mod tests {
    use super::Keys;

    #[test]
    fn repeated_ids_get_keys_of_their_own() {
        let mut keys = Keys::default();
        let wanted = ["a", "a", "a#3", "a", "b", "a#2"];
        let keys = wanted.map(|key| keys.unique(key.into()));
        assert_eq!(keys, ["a", "a#2", "a#3", "a#4", "b", "a#2#2"]);
    }
}
