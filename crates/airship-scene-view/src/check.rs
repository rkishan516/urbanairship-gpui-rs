use std::fmt;

use airship_layout::environment::Environment;
use airship_layout::model::{AirshipLayout, View, ViewKind};

use crate::services::{HostNeed, SceneServices};

/// Something in a layout that would leave a hole in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Obstacle {
    /// A view that cannot be read, or nothing but views of unknown types.
    Unsupported { view_type: String, reason: String },
    /// A custom view that the host does not provide.
    CustomView { name: String },
    /// An HTML message, and the host has no web view or does not let it show this page.
    WebPage { url: String },
}

impl fmt::Display for Obstacle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported { view_type, reason } => {
                write!(f, "the view type {view_type} is not supported ({reason})")
            }
            Self::CustomView { name } => write!(f, "the custom view {name} is not provided"),
            Self::WebPage { url } => {
                // What follows the path can hold personal data, and this text goes to logs.
                let page = url.split(['?', '#']).next().unwrap_or_default();
                write!(f, "there is no web view to show {page}")
            }
        }
    }
}

/// Why a layout cannot be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotDisplayable {
    pub obstacles: Vec<Obstacle>,
}

impl fmt::Display for NotDisplayable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, obstacle) in self.obstacles.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            obstacle.fmt(f)?;
        }
        Ok(())
    }
}

impl std::error::Error for NotDisplayable {}

/// The same as [`can_display_in`] for a window that nobody knows yet.
pub fn can_display(
    layout: &AirshipLayout,
    services: &dyn SceneServices,
) -> Result<(), NotDisplayable> {
    can_display_in(layout, &Environment::default(), "", services)
}

/// Whether `layout` can be drawn with `services` in a window with this
/// `environment`. The `seed` is that of the [`SceneOptions`](crate::SceneOptions).
///
/// A view of an unknown type leaves its place empty, as on the web, and is an
/// obstacle only if the scene has nothing else. A view that cannot be read is no
/// obstacle if it does not show when the scene opens. The scene goes away when it
/// would show later.
///
/// A web page inside a scene and a video are no obstacle, because the user can
/// open them outside. An HTML in-app message is one: it is nothing but the page,
/// and the page closes it through a bridge that only a web view can offer.
pub fn can_display_in(
    layout: &AirshipLayout,
    environment: &Environment,
    seed: &str,
    services: &dyn SceneServices,
) -> Result<(), NotDisplayable> {
    let mut obstacles = Vec::new();
    for view in layout.stopping_views_in(environment, seed) {
        let obstacle = Obstacle::Unsupported {
            view_type: view.view_type.clone(),
            reason: view.reason.clone(),
        };
        if !obstacles.contains(&obstacle) {
            obstacles.push(obstacle);
        }
    }
    layout.view.walk(&mut |view: &View| {
        let obstacle = match &view.kind {
            ViewKind::CustomView(it) if !services.provides(HostNeed::CustomView(&it.name)) => {
                Obstacle::CustomView {
                    name: it.name.clone(),
                }
            }
            ViewKind::WebView(it)
                if layout.legacy.is_some()
                    && !services.provides(HostNeed::WebView { url: &it.url }) =>
            {
                Obstacle::WebPage {
                    url: it.url.clone(),
                }
            }
            _ => return,
        };
        if !obstacles.contains(&obstacle) {
            obstacles.push(obstacle);
        }
    });
    if obstacles.is_empty() {
        Ok(())
    } else {
        Err(NotDisplayable { obstacles })
    }
}
