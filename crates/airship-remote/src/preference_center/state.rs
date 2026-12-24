//! What a preference center shows for the current subscriptions, and what a toggle changes.

use std::collections::BTreeSet;

use super::model::{
    Condition, ContactLists, GroupComponent, Item, OptInStatus, PreferenceCenter, Scope, Section,
};

/// The installation state that conditions look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConditionState {
    pub is_notification_opted_in: bool,
}

/// Whether content with these `conditions` shows. One match is enough, and so is having none.
pub fn is_visible(conditions: &[Condition], state: ConditionState) -> bool {
    conditions.is_empty()
        || conditions.iter().any(|condition| match condition {
            Condition::NotificationOptIn(OptInStatus::OptIn) => state.is_notification_opted_in,
            Condition::NotificationOptIn(OptInStatus::OptOut) => !state.is_notification_opted_in,
            Condition::Unknown => false,
        })
}

/// One switch or chip on the screen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Toggle {
    Channel {
        list_id: String,
    },
    Contact {
        list_id: String,
        scopes: BTreeSet<Scope>,
    },
}

impl Toggle {
    /// The toggle of a subscription item. Groups have one for each component instead.
    pub fn of_item(item: &Item) -> Option<Self> {
        match item {
            Item::ChannelSubscription(item) => Some(Self::Channel {
                list_id: item.list_id.clone(),
            }),
            Item::ContactSubscription(item) => Some(Self::Contact {
                list_id: item.list_id.clone(),
                scopes: item.scopes.clone(),
            }),
            Item::ContactSubscriptionGroup(_) | Item::Alert(_) | Item::ContactManagement(_) => None,
        }
    }

    /// The toggle of one component in the group for `list_id`.
    pub fn of_component(list_id: &str, component: &GroupComponent) -> Self {
        Self::Contact {
            list_id: list_id.to_owned(),
            scopes: component.scopes.clone(),
        }
    }
}

/// A subscription change to hand to the channel's or the contact's editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscriptionEdit {
    Channel {
        list_id: String,
        subscribe: bool,
    },
    Contact {
        list_id: String,
        scopes: BTreeSet<Scope>,
        subscribe: bool,
    },
}

/// A preference center together with the current subscriptions.
///
/// Holds plain data. The owner feeds it fresh lists and applies the edits it returns.
#[derive(Debug, Clone, PartialEq)]
pub struct PreferenceCenterState {
    center: PreferenceCenter,
    channel_lists: BTreeSet<String>,
    contact_lists: ContactLists,
    conditions: ConditionState,
}

impl PreferenceCenterState {
    pub fn new(center: PreferenceCenter) -> Self {
        Self {
            center,
            channel_lists: BTreeSet::new(),
            contact_lists: ContactLists::new(),
            conditions: ConditionState::default(),
        }
    }

    pub fn center(&self) -> &PreferenceCenter {
        &self.center
    }

    pub fn set_channel_lists(&mut self, lists: impl IntoIterator<Item = String>) {
        self.channel_lists = lists.into_iter().collect();
    }

    pub fn set_contact_lists(&mut self, lists: ContactLists) {
        self.contact_lists = lists;
    }

    pub fn set_conditions(&mut self, conditions: ConditionState) {
        self.conditions = conditions;
    }

    /// Whether the screen needs the channel's subscription lists.
    pub fn uses_channel_lists(&self) -> bool {
        self.center.options.merge_channel_data_to_contact
            || self
                .items()
                .any(|item| matches!(item, Item::ChannelSubscription(_)))
    }

    /// Whether the screen needs the contact's subscription lists.
    pub fn uses_contact_lists(&self) -> bool {
        self.items().any(|item| {
            matches!(
                item,
                Item::ContactSubscription(_) | Item::ContactSubscriptionGroup(_)
            )
        })
    }

    /// Whether the screen needs the contact's email addresses and phone numbers.
    pub fn uses_contact_channels(&self) -> bool {
        self.items()
            .any(|item| matches!(item, Item::ContactManagement(_)))
    }

    /// The sections to show now, holding only the items to show now.
    pub fn visible_sections(&self) -> Vec<Section> {
        self.center
            .sections
            .iter()
            .filter(|section| is_visible(section.conditions(), self.conditions))
            .cloned()
            .map(|mut section| {
                if let Section::Items(section) = &mut section {
                    section
                        .items
                        .retain(|item| is_visible(item.conditions(), self.conditions));
                }
                section
            })
            .collect()
    }

    /// A contact toggle is on when any of its scopes is subscribed.
    pub fn is_on(&self, toggle: &Toggle) -> bool {
        match toggle {
            Toggle::Channel { list_id } => self.channel_lists.contains(list_id),
            Toggle::Contact { list_id, scopes } => {
                self.is_on_through_channel(list_id, scopes)
                    || self
                        .contact_lists
                        .get(list_id)
                        .is_some_and(|subscribed| !subscribed.is_disjoint(scopes))
            }
        }
    }

    /// Applies the toggle here at once and returns the edits that make it real.
    pub fn set(&mut self, toggle: &Toggle, on: bool) -> Vec<SubscriptionEdit> {
        match toggle {
            Toggle::Channel { list_id } => vec![self.set_channel(list_id, on)],
            Toggle::Contact { list_id, scopes } => {
                let mut edits = vec![SubscriptionEdit::Contact {
                    list_id: list_id.clone(),
                    scopes: scopes.clone(),
                    subscribe: on,
                }];
                // Without this the merged channel subscription would switch the toggle back on.
                if !on && self.is_on_through_channel(list_id, scopes) {
                    edits.push(self.set_channel(list_id, false));
                }
                let subscribed = self.contact_lists.entry(list_id.clone()).or_default();
                if on {
                    subscribed.extend(scopes);
                } else {
                    subscribed.retain(|scope| !scopes.contains(scope));
                }
                edits
            }
        }
    }

    fn set_channel(&mut self, list_id: &str, on: bool) -> SubscriptionEdit {
        if on {
            self.channel_lists.insert(list_id.to_owned());
        } else {
            self.channel_lists.remove(list_id);
        }
        SubscriptionEdit::Channel {
            list_id: list_id.to_owned(),
            subscribe: on,
        }
    }

    fn is_on_through_channel(&self, list_id: &str, scopes: &BTreeSet<Scope>) -> bool {
        self.center.options.merge_channel_data_to_contact
            && scopes.contains(&Scope::App)
            && self.channel_lists.contains(list_id)
    }

    fn items(&self) -> impl Iterator<Item = &Item> {
        self.center.sections.iter().flat_map(|section| {
            let items: &[Item] = match section {
                Section::Items(section) => &section.items,
                Section::LabeledSectionBreak(_) => &[],
            };
            items.iter()
        })
    }
}
