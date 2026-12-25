//! What keeps a scene from opening.

use std::sync::Arc;

use crate::environment::Environment;
use crate::model::{AirshipLayout, Unsupported, View, ViewKind};
use crate::scene::SceneState;

impl AirshipLayout {
    /// The views because of which the scene must not be shown, as the Web SDK shows nothing of
    /// it. The place of every other unsupported view stays empty.
    ///
    /// A view that is hidden when the scene opens stops nothing, and neither does one behind the
    /// next page of a pager, unless it [`stops_unseen`](Unsupported::stops_unseen).
    pub fn stopping_views(&self) -> Vec<&Unsupported> {
        let unsupported = self.unsupported_views();
        if unsupported.is_empty() || self.view.is_blank() {
            return unsupported;
        }
        let scene = SceneState::new(Arc::new(self.clone()), Environment::default(), "");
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

/// Whether the Web SDK builds the view when the scene opens: everything that is switched on, on
/// the page that shows and the one after it.
fn is_built(scene: &SceneState, view: &View) -> bool {
    let line: Vec<&Arc<View>> = scene.with_parents(view.id).collect();
    let is_near = |child: &View, parent: &View| {
        let ViewKind::Pager(pager) = &parent.kind else {
            return true;
        };
        let Some(position) = scene.pager(parent.id) else {
            return true;
        };
        let ahead = position.path.iter().skip(position.index).take(2);
        ahead
            .filter_map(|page| pager.items.get(*page))
            .any(|page| page.view.id == child.id)
    };
    line.iter().all(|it| scene.is_visible(it.id))
        && line.windows(2).all(|pair| is_near(pair[0], pair[1]))
}
