//! What a renderer asks about views: what shows, what reacts, what was
//! entered.

use std::sync::Arc;

use super::async_view::AsyncViewPhase;
use super::field::{Field, FieldStatus, Input};
use super::form::FormStatus;
use super::input::option_of;
use super::{Life, SceneState};
use crate::environment::Environment;
use crate::model::{
    ActionsPayload, AirshipLayout, ButtonContent, EventKind, MediaType, NodeId, View, ViewKind,
};

/// Where the user is in a pager.
#[derive(Debug, Clone, PartialEq)]
pub struct PagerPosition {
    /// The page that shows, counted into `Pager::items`. Pagers with the same
    /// identifier turn together, so it can lie past the end of a shorter one,
    /// which then shows nothing.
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
        matches!(self.life, Life::Open)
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

    /// All views in no order, those of loaded content included.
    pub(crate) fn views(&self) -> impl Iterator<Item = &Arc<View>> {
        self.nodes.values().map(|it| &it.view)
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

    /// Whether the view and everything around it is switched on, on whatever page
    /// it is. The Web SDK builds all pages of a pager at once.
    pub(super) fn is_built(&self, node: NodeId) -> bool {
        self.up_from(node).all(|it| self.is_visible(it))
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

    /// Whether the view is in a layout that can be pressed as a whole. A label button is none.
    pub fn is_in_pressable_layout(&self, node: NodeId) -> bool {
        self.up_from(node)
            .skip(1)
            .any(|it| match self.nodes.get(&it).map(|it| &it.view.kind) {
                Some(ViewKind::Button(button)) => {
                    !matches!(button.content, ButtonContent::Label { .. })
                }
                Some(ViewKind::ToggleLayout(_)) => true,
                _ => false,
            })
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

    /// Whether the view itself takes input. Draw a control dimmed when not.
    /// What is inside a view that takes none may take some all the same.
    ///
    /// An input goes by its form alone: the Web SDK passes over its `enabled`.
    pub fn is_enabled(&self, node: NodeId) -> bool {
        let Some(it) = self.nodes.get(&node) else {
            return false;
        };
        if is_input(&it.view.kind) {
            it.scope.form.is_none_or(|it| !self.is_submitted(it))
        } else {
            self.allows(&it.view.common.enable_behaviors, node)
        }
    }

    /// Whether a tap runs the tap handlers of the view. Those of an input go by
    /// its `enabled`, which the input itself does not.
    ///
    /// The Web SDK never runs those of a pager, a web view or a video, and
    /// those of a score also once its form is submitted.
    pub(super) fn runs_tap_handlers(&self, node: NodeId) -> bool {
        self.nodes.get(&node).is_some_and(|it| {
            let has_a_say = match &it.view.kind {
                ViewKind::Pager(_) | ViewKind::WebView(_) => false,
                ViewKind::Media(it) => it.media_type == MediaType::Image,
                ViewKind::Score(_) => true,
                _ => self.is_enabled(node),
            };
            has_a_say && self.allows(&it.view.common.enable_behaviors, node)
        })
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
            handlers.iter().any(|it| it.event == EventKind::Tap) && self.runs_tap_handlers(node)
        };
        (takes_taps && self.is_enabled(node)) || handles_taps()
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
    pub fn score(&self, node: NodeId) -> Option<f64> {
        match &self.input(node)?.1.input {
            Input::Choice {
                selected: Some(selected),
                is_score: true,
            } => selected.value.as_f64(),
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
        let views = self.input(node).map(|(_, field)| &field.views);
        let view = views.and_then(|it| it.iter().find(|it| it.node == node));
        view.map_or(0, |it| it.locale)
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
        self.input(node).map(|(_, field)| field.status())
    }

    /// Whether to tell the user that the answer in an input is wrong. That is
    /// once its form was found invalid, and until something changes.
    pub fn shows_error(&self, node: NodeId) -> bool {
        self.form_status(node) == Some(FormStatus::Invalid)
            && self.input(node).is_some_and(|(_, field)| field.is_wrong())
    }

    /// The status of the form around a view.
    pub fn form_status(&self, node: NodeId) -> Option<FormStatus> {
        let form = self.nodes.get(&node)?.scope.form?;
        Some(self.forms[form].status)
    }

    /// The position in the pager of the nearest pager controller, for the
    /// pager itself and for its indicators. `None` outside a controller, where
    /// a pager shows its first page.
    pub fn pager(&self, node: NodeId) -> Option<PagerPosition> {
        let index = self.nodes.get(&node)?.scope.pager?;
        let pager = self.state_of_pager(index);
        Some(PagerPosition {
            page: pager.page()?,
            index: pager.position,
            path: pager.path.clone(),
            durations: pager
                .path
                .iter()
                .map(|it| self.pagers[index].duration(*it))
                .collect(),
            progress: self.page_progress(index),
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

    /// Whether the Web SDK has built the view: everything that is switched on, on the pages around
    /// the one that shows and on those it has built before. With `is_hidden_too` the view itself
    /// can be switched off.
    pub(crate) fn has_built(&self, node: NodeId, is_hidden_too: bool) -> bool {
        let line: Vec<&Arc<View>> = self.with_parents(node).collect();
        let is_near = |child: &View, parent: &View| match &parent.kind {
            ViewKind::Pager(pager) => {
                let page = pager.items.iter().position(|it| it.view.id == child.id);
                page.is_some_and(|it| self.has_built_page(parent.id, it))
            }
            ViewKind::AsyncViewController(_) => self
                .async_content(parent.id)
                .is_some_and(|content| content.id == child.id),
            _ => true,
        };
        let mut switched = line.iter().skip(usize::from(is_hidden_too));
        switched.all(|it| self.is_visible(it.id))
            && line.windows(2).all(|pair| is_near(pair[0], pair[1]))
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
