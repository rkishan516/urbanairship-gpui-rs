//! Finds everything in a layout that has state.

use std::sync::Arc;

use super::async_view::AsyncView;
use super::context::PredicateContext;
use super::field::Field;
use super::form::Form;
use super::pager::Pager;
use super::variables::Variables;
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
    pub variables: usize,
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
            ViewKind::StateController(it) => {
                self.variables.push(Variables::new(&it.initial_state));
                scope.variables = self.variables.len() - 1;
            }
            ViewKind::FormController(it) => {
                self.forms.push(Form::new(view.id, it, outer.form));
                scope.form = Some(self.forms.len() - 1);
                scope.choice = None;
                if it.is_child() && outer.form.is_some() {
                    self.fields
                        .push(Field::for_child_form(it, self.forms.len() - 1, outer));
                }
            }
            ViewKind::PagerController(it) => {
                self.pagers.push(Pager::new(view.id, it, outer));
                scope.pager = Some(self.pagers.len() - 1);
                scope.page = None;
            }
            ViewKind::Pager(it) => {
                if let Some(pager) = scope.pager {
                    self.pagers[pager].set_pages(view.id, &it.items, self.clock);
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
                field = self.add_field(view, scope);
                scope.choice = field;
            }
            ViewKind::ToggleLayout(_) => {
                field = self.add_field(view, scope).or(scope.choice);
                self.toggle_layouts.push((view.id, false));
            }
            ViewKind::Checkbox(_) | ViewKind::RadioInput(_) => field = scope.choice,
            _ => field = self.add_field(view, scope),
        }

        let triggers = 0..view.common.state_triggers.len();
        let precedes_pager = scope
            .pager
            .is_some_and(|it| self.pagers[it].pages.is_empty());
        self.triggers.extend(triggers.map(|index| Trigger {
            node: view.id,
            index,
            precedes_pager,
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
    }

    /// The view and everything around it, from the inside out.
    pub(super) fn up_from(&self, node: NodeId) -> impl Iterator<Item = NodeId> {
        std::iter::successors(Some(node), |node| self.nodes.get(node)?.parent)
    }

    /// How many views there are from the top down to `node`.
    pub(super) fn depth(&self, node: NodeId) -> usize {
        self.up_from(node).count()
    }

    fn add_field(&mut self, view: &View, scope: Scope) -> Option<usize> {
        self.fields.push(Field::for_view(view, scope)?);
        Some(self.fields.len() - 1)
    }

    fn context_index(&mut self, scope: Scope) -> usize {
        let known = self.contexts.iter().position(|it| it.scope == scope);
        known.unwrap_or_else(|| {
            self.contexts.push(PredicateContext::new(scope));
            self.contexts.len() - 1
        })
    }
}
