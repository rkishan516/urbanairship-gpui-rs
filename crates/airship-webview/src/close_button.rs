//! The close button that an older HTML message has above its page.

use airship_gpui::layout::model::{Container, IconName, Rgba, ViewKind};
use airship_gpui::layout::scene::SceneState;

/// The colours of the close button above the page of an HTML message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloseButton {
    pub icon: Rgba,
    /// The disc behind the icon, which keeps it apart from the page.
    pub plate: Option<Rgba>,
}

/// The close button that the message in `scene` has above its page at `url`.
///
/// `None` for a scene that is not an older HTML message. Its buttons are its
/// own, and a web view covers what the scene draws at the same place.
pub fn close_button(scene: &SceneState, url: &str) -> Option<CloseButton> {
    let layout = scene.layout();
    layout.legacy.as_ref()?;
    let mut found = None;
    layout.view.walk(&mut |view| {
        if found.is_none()
            && let ViewKind::Container(container) = &view.kind
        {
            found = beside_page(scene, container, url);
        }
    });
    found
}

fn beside_page(scene: &SceneState, container: &Container, url: &str) -> Option<CloseButton> {
    let views = || container.items.iter().map(|item| &item.view);
    views().find(|view| matches!(&view.kind, ViewKind::WebView(page) if page.url == url))?;
    let icon = views().find_map(|view| match &view.kind {
        ViewKind::IconView(it) if it.icon.icon == IconName::Close => Some(&it.icon.color),
        _ => None,
    })?;
    let plate = views().find_map(|view| match &view.kind {
        ViewKind::Empty => view.common.background_color.as_ref(),
        _ => None,
    });
    Some(CloseButton {
        icon: scene.color(icon),
        plate: plate.map(|color| scene.color(color)),
    })
}
