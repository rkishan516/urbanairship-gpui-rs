//! What a renderer asks about views: what shows, what reacts, what was
//! entered.

use std::sync::Arc;

use super::SceneState;
use super::async_view::AsyncViewPhase;
use super::field::{Field, FieldStatus, Input};
use super::form::FormStatus;
use super::input::option_of;
use crate::environment::Environment;
use crate::model::{
    ActionsPayload, AirshipLayout, EventKind, NodeId, ValidationMode, View, ViewKind,
};

/// Where the user is in a pager.
#[derive(Debug, Clone, PartialEq)]
pub struct PagerPosition {
    /// The page that shows, counted into `Pager::items`.
    pub page: usize,
    /// How many pages come before it on the path.
    pub index: usize,
    /// The pages in the order in which they show, counted into `Pager::items`.
    /// An indicator draws one dot for each. With branching this changes along
    /// with the state.
    pub path: Vec<usize>,
    /// Seconds until each page of the path moves on by itself, or `None` for a
    /// page that waits for the user.
    pub durations: Vec<Option<f64>>,
    /// How far the current page has run, from 0 to 1.
    pub progress: f64,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub is_paused: bool,
}

/// What a video controller wants from a video. `None` for a video without a
/// controller, which follows its own options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VideoPlayback {
    pub is_playing: Option<bool>,
    pub is_muted: Option<bool>,
}

impl SceneState {
    pub fn layout(&self) -> &Arc<AirshipLayout> {
        &self.layout
    }

    /// The environment with the conditions of the layout filled in.
    pub fn environment(&self) -> &Environment {
        &self.environment
    }

    /// False once the scene is dismissed.
    pub fn is_open(&self) -> bool {
        !self.is_over
    }

    /// Views that arrived in an async view are included.
    pub fn view(&self, node: NodeId) -> Option<&Arc<View>> {
        self.nodes.get(&node).map(|it| &it.view)
    }

    /// The view and all that it is in, from the inside out.
    pub fn with_parents(&self, node: NodeId) -> impl Iterator<Item = &Arc<View>> {
        let inmost = self.nodes.get(&node);
        std::iter::successors(inmost, |it| self.nodes.get(&it.parent?)).map(|it| &it.view)
    }

    /// Whether the view itself is switched on by its `visibility`. A renderer
    /// that walks down from the root needs only this.
    pub fn is_visible(&self, node: NodeId) -> bool {
        let Some(visibility) = self
            .nodes
            .get(&node)
            .and_then(|it| it.view.common.visibility.as_ref())
        else {
            return true;
        };
        let is_inverted = visibility
            .invert_when_state_matches
            .matches(self.context(node));
        visibility.default != is_inverted
    }

    /// Whether the view and everything around it is visible and on a page that
    /// shows.
    pub fn is_shown(&self, node: NodeId) -> bool {
        let mut current = node;
        loop {
            let Some(it) = self.nodes.get(&current) else {
                return false;
            };
            if !self.is_visible(current) {
                return false;
            }
            let Some(parent) = it.parent else { return true };
            if !self.is_presented_by(parent, current) {
                return false;
            }
            current = parent;
        }
    }

    /// Whether `parent` gives its place on screen to `child` at the moment.
    fn is_presented_by(&self, parent: NodeId, child: NodeId) -> bool {
        match self.nodes.get(&parent).map(|it| &it.view.kind) {
            Some(ViewKind::Pager(pager)) => {
                let page = self.pager(parent).map_or(0, |it| it.page);
                pager.items.get(page).is_some_and(|it| it.view.id == child)
            }
            Some(ViewKind::AsyncViewController(_)) => {
                self.async_content(parent).is_some_and(|it| it.id == child)
            }
            _ => true,
        }
    }

    /// Whether the view takes input. Draw it dimmed when not.
    pub fn is_enabled(&self, node: NodeId) -> bool {
        let Some(it) = self.nodes.get(&node) else {
            return false;
        };
        if !self.is_allowed(node) {
            return false;
        }
        match &it.view.kind {
            ViewKind::Button(_) => !self.forms.iter().any(|it| it.is_waiting_for(node)),
            kind if is_input(kind) => {
                let has_room = match (option_of(&it.view), it.field.map(|it| &self.fields[it])) {
                    (Some(_), Some(field)) => match &field.input {
                        Input::Choices { selected, max, .. } => {
                            selected.len() < *max || self.is_selected(node)
                        }
                        _ => true,
                    },
                    _ => true,
                };
                has_room && it.scope.form.is_none_or(|it| self.is_form_enabled(it))
            }
            _ => true,
        }
    }

    /// Whether the behaviours of the view and of those around it allow it.
    fn is_allowed(&self, node: NodeId) -> bool {
        let mut current = Some(node);
        while let Some(id) = current {
            let Some(it) = self.nodes.get(&id) else {
                return false;
            };
            if !self.allows(&it.view.common.enable_behaviors, id) {
                return false;
            }
            current = it.parent;
        }
        true
    }

    /// Whether the message as a whole takes a click, see
    /// `SceneEvent::MessageTapped`.
    pub fn is_message_tappable(&self) -> bool {
        self.tap_actions().is_some()
    }

    pub(super) fn tap_actions(&self) -> Option<&ActionsPayload> {
        self.layout.legacy.as_ref()?.tap_actions.as_ref()
    }

    /// Whether a click on the view means anything. Send `SceneEvent::Tapped`
    /// for these, and let clicks on others through to the view behind.
    pub fn is_tappable(&self, node: NodeId) -> bool {
        let Some(it) = self.nodes.get(&node) else {
            return false;
        };
        let takes_taps = matches!(
            it.view.kind,
            ViewKind::Button(_)
                | ViewKind::Checkbox(_)
                | ViewKind::RadioInput(_)
                | ViewKind::Toggle(_)
                | ViewKind::ToggleLayout(_)
        );
        let handles_taps = || {
            let handlers = &it.view.common.event_handlers;
            handlers.iter().any(|it| it.event == EventKind::Tap)
        };
        (takes_taps || handles_taps()) && self.is_enabled(node)
    }

    /// Whether a checkbox, radio button, toggle or toggle layout is on.
    pub fn is_selected(&self, node: NodeId) -> bool {
        let Some((it, field)) = self.input(node) else {
            return false;
        };
        let option = option_of(&it.view);
        let is_option = |it: &super::field::Selection| {
            option.as_ref().is_some_and(|own| own.is_same_option(it))
        };
        match &field.input {
            Input::Toggle { is_on, .. } => *is_on,
            Input::Choices { selected, .. } => selected.iter().any(is_option),
            Input::Choice { selected, .. } => selected.as_ref().is_some_and(is_option),
            _ => false,
        }
    }

    fn input(&self, node: NodeId) -> Option<(&super::tree::Node, &Field)> {
        let it = self.nodes.get(&node)?;
        Some((it, &self.fields[it.field?]))
    }

    /// The number chosen in a `score` view.
    pub fn score(&self, node: NodeId) -> Option<i64> {
        match &self.input(node)?.1.input {
            Input::Choice {
                selected: Some(selected),
                is_score: true,
            } => selected.value.as_i64(),
            _ => None,
        }
    }

    /// What is typed in a text input.
    pub fn text(&self, node: NodeId) -> &str {
        self.input(node)
            .and_then(|(_, field)| field.input.text())
            .unwrap_or_default()
    }

    /// The country chosen in an SMS input, counted into `TextInput::locales`.
    pub fn sms_locale(&self, node: NodeId) -> usize {
        match self.input(node).map(|(_, field)| &field.input) {
            Some(Input::Sms { locale, .. }) => *locale,
            _ => 0,
        }
    }

    /// The choice of a dropdown, counted into `Dropdown::options`.
    pub fn selected_option(&self, node: NodeId) -> Option<usize> {
        let (it, field) = self.input(node)?;
        let (ViewKind::Dropdown(dropdown), Input::Choice { selected, .. }) =
            (&it.view.kind, &field.input)
        else {
            return None;
        };
        let value = &selected.as_ref()?.value;
        dropdown
            .options
            .iter()
            .position(|it| it.reporting_value == *value)
    }

    /// The status of the field that an input belongs to.
    pub fn field_status(&self, node: NodeId) -> Option<FieldStatus> {
        self.input(node).map(|(_, field)| field.status)
    }

    /// Whether to tell the user that the answer in an input is wrong. An input nobody
    /// touched yet is only wrong in this sense after an on-demand check.
    pub fn shows_error(&self, node: NodeId) -> bool {
        let Some((it, field)) = self.input(node) else {
            return false;
        };
        let is_on_demand = it
            .scope
            .form
            .is_some_and(|form| self.forms[form].mode == ValidationMode::OnDemand);
        field.status == FieldStatus::Invalid && (field.is_edited || is_on_demand)
    }

    /// The status of the form around a view.
    pub fn form_status(&self, node: NodeId) -> Option<FormStatus> {
        let form = self.nodes.get(&node)?.scope.form?;
        Some(self.form_status_of(form))
    }

    /// The position in the pager of the nearest pager controller, for the
    /// pager itself and for its indicators. `None` outside a controller, where
    /// a pager shows its first page.
    pub fn pager(&self, node: NodeId) -> Option<PagerPosition> {
        let pager = &self.pagers[self.nodes.get(&node)?.scope.pager?];
        Some(PagerPosition {
            page: pager.page()?,
            index: pager.position,
            path: pager.path.clone(),
            durations: pager
                .path
                .iter()
                .map(|it| pager.pages[*it].duration())
                .collect(),
            progress: pager.progress(),
            can_go_next: pager.has_next(),
            can_go_previous: pager.has_previous(),
            is_paused: pager.is_paused,
        })
    }

    pub fn video(&self, node: NodeId) -> VideoPlayback {
        let Some((controller, identifier)) = self.video_of(node) else {
            return VideoPlayback::default();
        };
        let (is_playing, is_muted) = self.videos.commanded(controller, identifier.as_deref());
        VideoPlayback {
            is_playing,
            is_muted,
        }
    }

    /// How far an `async_view_controller` got.
    pub fn async_view(&self, controller: NodeId) -> Option<AsyncViewPhase> {
        let it = self.async_views.iter().find(|it| it.node == controller)?;
        Some(it.phase)
    }

    /// What an `async_view_controller` shows: the loaded view, or else the
    /// placeholder.
    pub fn async_content(&self, controller: NodeId) -> Option<&Arc<View>> {
        let it = self.async_views.iter().find(|it| it.node == controller)?;
        it.content.as_ref().or_else(|| {
            let ViewKind::AsyncViewController(controller) = &self.view(controller)?.kind else {
                return None;
            };
            Some(&controller.placeholder)
        })
    }
}

fn is_input(kind: &ViewKind) -> bool {
    matches!(
        kind,
        ViewKind::Checkbox(_)
            | ViewKind::RadioInput(_)
            | ViewKind::Toggle(_)
            | ViewKind::ToggleLayout(_)
            | ViewKind::Score(_)
            | ViewKind::TextInput(_)
            | ViewKind::Dropdown(_)
    )
}
