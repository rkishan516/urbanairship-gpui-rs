//! Finds everything in a layout that has state.

use std::sync::Arc;

use super::async_view::AsyncView;
use super::context::PredicateContext;
use super::field::Field;
use super::{SceneState, Trigger};
use crate::model::{NodeId, View, ViewKind};

#[derive(Debug, Clone)]
pub(super) struct Node {
    pub view: Arc<View>,
    pub parent: Option<NodeId>,
    pub scope: Scope,
    /// Position in `SceneState::contexts`.
    pub context: usize,
    /// The field that this input answers, alone or together with others.
    pub field: Option<usize>,
}

/// The controllers a view sits under, as positions in the lists of
/// `SceneState`. A controller is in its own scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Scope {
    pub form: Option<usize>,
    pub pager: Option<usize>,
    /// Page of the nearest pager.
    pub page: Option<usize>,
    pub video: Option<usize>,
    pub async_view: Option<usize>,
    pub grid: Option<usize>,
    /// Field of the nearest checkbox, radio or score controller.
    pub choice: Option<usize>,
}

impl Scope {
    /// Without the parts that predicates cannot see.
    fn for_predicates(self) -> Self {
        Self {
            page: None,
            choice: None,
            ..self
        }
    }
}

impl SceneState {
    pub(super) fn add_view(&mut self, view: &Arc<View>, parent: Option<NodeId>, outer: Scope) {
        let mut scope = outer;
        let mut field = None;
        match &view.kind {
            ViewKind::FormController(it) => {
                scope.form = Some(self.add_form(view.id, it, parent, outer));
                scope.choice = None;
            }
            ViewKind::PagerController(it) => {
                scope.pager = Some(self.add_pager(view.id, it, outer));
                scope.page = None;
            }
            ViewKind::Pager(it) => {
                if let Some(pager) = scope.pager {
                    self.set_pages(pager, view.id, &it.items);
                }
            }
            ViewKind::VideoController(it) => scope.video = Some(self.videos.add(it)),
            ViewKind::AsyncViewController(it) => {
                self.async_views
                    .push(AsyncView::new(view.id, it.identifier.clone()));
                scope.async_view = Some(self.async_views.len() - 1);
            }
            ViewKind::Grid(_) => {
                self.grids.push((view.id, None));
                scope.grid = Some(self.grids.len() - 1);
            }
            ViewKind::CheckboxController(_)
            | ViewKind::RadioController(_)
            | ViewKind::ScoreController(_) => {
                field = self.add_input(view, parent, scope);
                scope.choice = field;
            }
            ViewKind::ToggleLayout(_) => {
                field = self.add_input(view, parent, scope).or(scope.choice);
                self.toggle_layouts.push((view.id, false));
            }
            ViewKind::Checkbox(_) | ViewKind::RadioInput(_) => field = scope.choice,
            _ => field = self.add_input(view, parent, scope),
        }

        let triggers = 0..view.common.state_triggers.len();
        let first_trigger = self.triggers.len();
        let precedes_pager = scope
            .pager
            .is_some_and(|it| self.pagers[it].pages.is_empty());
        self.triggers.extend(triggers.clone().map(|index| Trigger {
            node: view.id,
            index,
            precedes_pager,
            controllers_before: 0,
            has_fired: false,
            seen_revision: 0,
        }));

        let context = self.context_index(scope.for_predicates());
        self.nodes.insert(
            view.id,
            Node {
                view: view.clone(),
                parent,
                scope,
                context,
                field,
            },
        );
        let is_paged = matches!(view.kind, ViewKind::Pager(_)) && scope.pager.is_some();
        for (index, child) in view.children().into_iter().enumerate() {
            let page = if is_paged { Some(index) } else { scope.page };
            self.add_view(child, Some(view.id), Scope { page, ..scope });
        }
        if matches!(view.kind, ViewKind::PagerController(_)) {
            self.pager_order.extend(scope.pager);
        }
        if matches!(view.kind, ViewKind::StateController(_)) {
            self.state_controllers.push(view.id);
        }
        for trigger in &mut self.triggers[first_trigger..][triggers] {
            trigger.controllers_before = self.state_controllers.len();
        }
    }

    /// The view and everything around it, from the inside out.
    pub(super) fn up_from(&self, node: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(Some(node), |node| self.nodes.get(node)?.parent)
    }

    /// How many views there are from the top down to `node`.
    pub(super) fn depth(&self, node: NodeId) -> usize {
        self.up_from(node).count()
    }

    fn add_input(&mut self, view: &View, parent: Option<NodeId>, scope: Scope) -> Option<usize> {
        let field = Field::for_view(view, scope)?;
        Some(self.add_field(field, parent))
    }

    /// Adds a field, or its view to the field that it is the same as.
    pub(super) fn add_field(&mut self, mut field: Field, parent: Option<NodeId>) -> usize {
        let form_view = parent.and_then(|it| self.form_view_around(it));
        for view in &mut field.views {
            view.form_view = form_view;
            view.order = self.nodes.len();
        }
        if let Some(known) = self.fields.iter().position(|it| it.is_same(&field)) {
            self.fields[known].views.append(&mut field.views);
            return known;
        }
        self.fields.push(field);
        self.fields.len() - 1
    }

    fn context_index(&mut self, scope: Scope) -> usize {
        let known = self.contexts.iter().position(|it| it.scope == scope);
        known.unwrap_or_else(|| {
            self.contexts.push(PredicateContext::new(scope));
            self.contexts.len() - 1
        })
    }
}
