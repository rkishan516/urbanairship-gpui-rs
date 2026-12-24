//! The preference center as the flat list of rows that is on screen.

use std::collections::HashSet;

use airship_remote::preference_center::{
    AlertButton, ContactSubscriptionGroup, Display, GroupComponent, Item, PreferenceCenterState,
    Scope, Section, Toggle,
};
use gpui::SharedString;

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
                Content::Alert { .. } => &[],
            },
            Row::Title(_) | Row::Break(_) | Row::SectionTitle(..) | Row::Empty => &[],
        }
    }

    /// The keys of everything here that can have focus.
    pub(crate) fn control_keys(&self) -> impl Iterator<Item = &SharedString> {
        let button = match self {
            Row::Item(item, _) => match &item.content {
                Content::Alert { button, .. } => button.as_ref(),
                Content::Switch(_) | Content::Chips(_) => None,
            },
            _ => None,
        };
        let toggles = self.toggles().iter().map(|control| &control.key);
        toggles.chain(button.map(|button| &button.key))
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

pub(crate) fn rows(state: &PreferenceCenterState) -> Vec<Row> {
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
                    .filter_map(|item| item_row(&section.id, item, state, &mut keys))
                    .collect();
                let count = items.len();
                if has_title {
                    let edges = Edges {
                        first: true,
                        last: count == 0,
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
        // Not part of a preference center on the web.
        Item::ContactManagement(_) => return None,
    };
    Some(ItemRow {
        heading: Heading::new(display),
        content,
    })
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
struct Keys(HashSet<SharedString>);

impl Keys {
    fn unique(&mut self, wanted: String) -> SharedString {
        let mut key = SharedString::from(wanted.clone());
        let mut copy = 1;
        while !self.0.insert(key.clone()) {
            copy += 1;
            key = format!("{wanted}#{copy}").into();
        }
        key
    }
}
