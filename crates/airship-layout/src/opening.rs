//! What keeps a scene from opening, and what takes an open one away.

use std::sync::{Arc, LazyLock};

use crate::environment::Environment;
use crate::model::{AirshipLayout, Label, Lacking, Unsupported, View, ViewKind};
use crate::scene::SceneState;

/// Stands for a placement that applies and cannot be read.
static NO_PLACEMENT: LazyLock<Unsupported> = LazyLock::new(|| Unsupported {
    view_type: "presentation".into(),
    reason: "the placement for this window cannot be read".into(),
    is_known: true,
    stops_unseen: true,
    stops_hidden: false,
});

impl AirshipLayout {
    /// The same as [`stopping_views_in`](Self::stopping_views_in) for a window that nobody knows
    /// yet. Which views are hidden can depend on it, so ask with the real one before a display.
    pub fn stopping_views(&self) -> Vec<&Unsupported> {
        self.stopping_views_in(&Environment::default(), "")
    }

    /// The views because of which the scene must not be shown in `environment`, as the Web SDK
    /// shows nothing of it. The place of every other unsupported view stays empty.
    ///
    /// A view that is hidden when the scene opens stops nothing, and neither does one behind the
    /// next page of a pager, unless it [`stops_unseen`](Unsupported::stops_unseen) or
    /// [`stops_hidden`](Unsupported::stops_hidden). Once the user gets there,
    /// [`SceneState::is_broken`] says so. A placement that cannot be read is listed too, as the view
    /// type `presentation`.
    pub fn stopping_views_in(&self, environment: &Environment, seed: &str) -> Vec<&Unsupported> {
        let host = self.environment(environment.clone());
        if self.presentation.is_unplaced(&host) {
            return vec![&NO_PLACEMENT];
        }
        let unsupported = self.unsupported_views();
        let mut has_lacking = false;
        self.view
            .walk(&mut |view| has_lacking |= lacking(view).is_some());
        if (unsupported.is_empty() && !has_lacking) || self.view.is_blank() {
            return unsupported;
        }
        let scene = SceneState::new(Arc::new(self.clone()), environment.clone(), seed);
        let mut found = Vec::new();
        self.view.walk(&mut |view| {
            if let Some(it) = unreadable(&scene, view)
                && (it.stops_unseen && !is_at_grid_edge(&scene, view) || breaks(&scene, view, it))
            {
                found.push(it);
            }
        });
        found
    }
}

impl SceneState {
    /// Whether the scene has come to a view that cannot be read, or to a window size whose placement
    /// cannot. The Web SDK takes the whole scene away then, at once and without a report of its end.
    pub fn is_broken(&self) -> bool {
        self.layout().presentation.is_unplaced(self.environment())
            || self
                .views()
                .any(|view| unreadable(self, view).is_some_and(|it| breaks(self, view, it)))
    }
}

/// Why the view cannot be drawn at the moment.
fn unreadable<'a>(scene: &SceneState, view: &'a View) -> Option<&'a Unsupported> {
    match &view.kind {
        ViewKind::Unsupported(it) => Some(it),
        _ => lacking(view)
            .filter(|(label, lacking)| !is_given(scene, view, label, lacking))
            .map(|(_, lacking)| &lacking.otherwise),
    }
}

fn lacking(view: &View) -> Option<(&Label, &Lacking)> {
    match &view.kind {
        ViewKind::Label(label) => Some((label, label.lacking.as_ref()?)),
        _ => None,
    }
}

/// Whether overrides give the label all that it lacks.
fn is_given(scene: &SceneState, view: &View, label: &Label, lacking: &Lacking) -> bool {
    let it = &label.overrides;
    let text = scene.overridden(view.id, &it.text, None);
    let look = scene.overridden(view.id, &it.text_appearance, None);
    (!lacking.text || text.is_some()) && (!lacking.text_appearance || look.is_some())
}

/// Whether the view belongs to the header or the footer of a grid. The Web SDK looks for pictures in
/// the whole scene before it opens, except there.
fn is_at_grid_edge(scene: &SceneState, view: &View) -> bool {
    let line: Vec<&Arc<View>> = scene.with_parents(view.id).collect();
    line.windows(2).any(|pair| match &pair[1].kind {
        ViewKind::Grid(grid) => [&grid.header, &grid.footer]
            .into_iter()
            .flatten()
            .any(|it| it.view.id == pair[0].id),
        _ => false,
    })
}

/// Whether the Web SDK has come to the view and fails on it.
fn breaks(scene: &SceneState, view: &View, unsupported: &Unsupported) -> bool {
    // It builds no indicator outside of a pager controller, so there it misses nothing.
    let counts_pages = || {
        unsupported.view_type == "pager_indicator"
            && scene
                .with_parents(view.id)
                .any(|it| matches!(it.kind, ViewKind::PagerController(_)))
    };
    (unsupported.is_known || counts_pages()) && is_built(scene, view, unsupported.stops_hidden)
}

/// Whether the Web SDK has built the view: everything that is switched on, on the pages around the
/// one that shows and on those it has built before. With `is_hidden_too` the view itself can be
/// switched off.
fn is_built(scene: &SceneState, view: &View, is_hidden_too: bool) -> bool {
    let line: Vec<&Arc<View>> = scene.with_parents(view.id).collect();
    let is_near = |child: &View, parent: &View| match &parent.kind {
        ViewKind::Pager(pager) => {
            let page = pager.items.iter().position(|it| it.view.id == child.id);
            page.is_some_and(|it| scene.has_built_page(parent.id, it))
        }
        ViewKind::AsyncViewController(_) => scene
            .async_content(parent.id)
            .is_some_and(|content| content.id == child.id),
        _ => true,
    };
    let mut switched = line.iter().skip(usize::from(is_hidden_too));
    switched.all(|it| scene.is_visible(it.id))
        && line.windows(2).all(|pair| is_near(pair[0], pair[1]))
}
