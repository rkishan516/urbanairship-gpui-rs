//! What keeps a scene from opening, and what takes an open one away.

use std::sync::Arc;

use crate::environment::Environment;
use crate::model::{AirshipLayout, Unsupported, View, ViewKind};
use crate::scene::SceneState;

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
    /// next page of a pager, unless it [`stops_unseen`](Unsupported::stops_unseen). Once the user
    /// gets there, [`SceneState::is_broken`] says so.
    pub fn stopping_views_in(&self, environment: &Environment, seed: &str) -> Vec<&Unsupported> {
        let unsupported = self.unsupported_views();
        if unsupported.is_empty() || self.view.is_blank() {
            return unsupported;
        }
        let scene = SceneState::new(Arc::new(self.clone()), environment.clone(), seed);
        let mut found = Vec::new();
        self.view.walk(&mut |view| {
            if let ViewKind::Unsupported(it) = &view.kind
                && it.is_known
                && (it.stops_unseen || is_built(&scene, view))
            {
                found.push(it);
            }
        });
        found
    }
}

impl SceneState {
    /// Whether the scene has come to a view that cannot be read. The Web SDK takes the whole scene
    /// away then, at once and without a report of its end.
    pub fn is_broken(&self) -> bool {
        let mut is_broken = false;
        self.layout().view.walk(&mut |view| {
            is_broken |= matches!(&view.kind, ViewKind::Unsupported(it) if it.is_known)
                && is_built(self, view);
        });
        is_broken
    }
}

/// Whether the Web SDK has built the view: everything that is switched on, on the pages around the
/// one that shows and on those it has built before.
fn is_built(scene: &SceneState, view: &View) -> bool {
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
    line.iter().all(|it| scene.is_visible(it.id))
        && line.windows(2).all(|pair| is_near(pair[0], pair[1]))
}
