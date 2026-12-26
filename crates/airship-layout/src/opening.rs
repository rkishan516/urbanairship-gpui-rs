//! What keeps a scene from opening.

use std::sync::Arc;

use crate::environment::Environment;
use crate::model::{AirshipLayout, Label, Lacking, Unsupported, View, ViewKind};
use crate::scene::SceneState;

impl AirshipLayout {
    /// The views because of which the scene must not be shown, as the Web SDK shows nothing of
    /// it. The place of every other unsupported view stays empty.
    ///
    /// A view that is hidden when the scene opens stops nothing, and neither does one behind the
    /// next page of a pager, unless it [`stops_unseen`](Unsupported::stops_unseen).
    pub fn stopping_views(&self) -> Vec<&Unsupported> {
        let unsupported = self.unsupported_views();
        let mut has_lacking = false;
        self.view
            .walk(&mut |view| has_lacking |= lacking(view).is_some());
        if (unsupported.is_empty() && !has_lacking) || self.view.is_blank() {
            return unsupported;
        }
        let scene = SceneState::new(Arc::new(self.clone()), Environment::default(), "");
        let mut found = Vec::new();
        self.view.walk(&mut |view| {
            let stopping = match &view.kind {
                ViewKind::Unsupported(it) => Some(it),
                _ => lacking(view)
                    .filter(|(label, lacking)| !is_given(&scene, view, label, lacking))
                    .map(|(_, lacking)| &lacking.otherwise),
            };
            if let Some(it) = stopping
                && it.is_known
                && (it.stops_unseen || is_built(&scene, view))
            {
                found.push(it);
            }
        });
        found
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
