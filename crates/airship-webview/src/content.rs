//! The one object that an app adds to show web pages and videos inside its window.

use std::{path::PathBuf, rc::Rc};

use airship_gpui::{
    SceneExtensions,
    scene_view::{HostNeed, HostView},
};
use gpui::{AnyView, App, SharedString, Window};

#[cfg(target_os = "windows")]
use crate::host::Host;
#[cfg(not(target_os = "windows"))]
use crate::no_host::Host;
use crate::{UrlAllowList, page::PageRules};

/// Shows the page of an HTML message, and the web views and videos of scenes, inside the window.
///
/// Without it an HTML message is not shown, and a web view or a video of a scene is a button
/// that opens it in the browser. It needs the WebView2 runtime of Windows. Where that is
/// missing, and on other systems, everything stays as it is without it.
///
/// ```no_run
/// use airship_gpui::{Config, Options};
/// use airship_webview::WebContent;
///
/// fn start(config: Config, cx: &mut gpui::App) -> airship_gpui::Result<()> {
///     let content = WebContent::new(cx);
///     airship_gpui::init(Options::new(config).scene_extensions(content), cx)?;
///     Ok(())
/// }
/// ```
pub struct WebContent {
    host: Option<Host>,
    settings: Rc<Settings>,
    app: Option<Box<dyn SceneExtensions>>,
}

/// What the app chose for all its pages.
#[derive(Debug, Clone, Default)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) struct Settings {
    pub(crate) rules: PageRules,
    pub(crate) data_directory: Option<PathBuf>,
}

impl WebContent {
    /// Make it before the first scene shows, which is before `airship_gpui::init`.
    pub fn new(cx: &mut App) -> Self {
        Self {
            host: Host::start(cx),
            settings: Rc::default(),
            app: None,
        }
    }

    /// Whether pages and videos can show on this machine.
    pub fn is_available(&self) -> bool {
        self.host.is_some()
    }

    /// Which addresses a message may show, and which of them get the `UAirship` object.
    ///
    /// Without it every address may show and only Airship's own get the object.
    pub fn allow_list(mut self, allow_list: UrlAllowList) -> Self {
        Rc::make_mut(&mut self.settings).rules = PageRules::new(allow_list);
        self
    }

    /// Where the browser keeps cookies and its cache.
    ///
    /// Without it that is `WebView2` in a folder with the name of the program, in the local
    /// application data of the user.
    pub fn data_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        Rc::make_mut(&mut self.settings).data_directory = Some(directory.into());
        self
    }

    /// The app's own translations and custom views.
    pub fn extensions(mut self, extensions: impl SceneExtensions) -> Self {
        self.app = Some(Box::new(extensions));
        self
    }
}

impl SceneExtensions for WebContent {
    fn translate(&self, key: &str) -> Option<SharedString> {
        self.app.as_ref()?.translate(key)
    }

    fn provides(&self, need: HostNeed<'_>) -> bool {
        match need {
            HostNeed::CustomView(_) => self.app.as_ref().is_some_and(|app| app.provides(need)),
            HostNeed::WebView | HostNeed::Video(_) => self.host.is_some(),
        }
    }

    fn view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        match view {
            HostView::Custom { .. } => self.app.as_ref()?.view(view, window, cx),
            HostView::Web { url, place } => {
                let dismiss = self.translate("ua_dismiss");
                let dismiss = dismiss.unwrap_or_else(|| "Dismiss".into());
                let host = self.host.as_ref()?;
                Some(host.page(url, place, dismiss, &self.settings, window, cx))
            }
            HostView::Video(video) => self.host.as_ref()?.video(video, &self.settings, window, cx),
        }
    }
}
