use std::{rc::Rc, sync::Arc};

use airship::{
    Airship, AirshipBuilder, Config, CoreContext, PushTransport, Result,
    layout::environment::{Breakpoints, LayoutDirection},
};
use airship_forms::Registration;
use airship_preference_view::{PreferenceCenterText, PreferenceCenterTheme};
use airship_scene_view::{HostNeed, HostStyle, HostView};
use airship_ui::{Scheme, ToastAlign, ToastEdge};
use gpui::{AnyView, App, SharedString, Window};
use url::Url;

type BeforeStart = Box<dyn FnOnce(&Airship, &mut App) -> Result<()>>;
type OpenPreferenceCenter = Rc<dyn Fn(&str, &mut App)>;
type OpenWindow = Rc<dyn Fn(&mut App)>;
type OpenUrl = Rc<dyn Fn(&str, bool, &mut App) -> bool>;
type OnRegistration = Rc<dyn Fn(&Registration, &mut App)>;
type AskHostStyle = Rc<dyn Fn(&Window, &App) -> HostStyle>;
type Share = Rc<dyn Fn(&str, &mut App)>;

/// What [`init`](crate::init) needs from the app. Only the configuration is required.
#[must_use]
pub struct Options {
    pub(crate) builder: AirshipBuilder,
    pub(crate) notifications: Notifications,
    pub(crate) notification_position: (ToastEdge, ToastAlign),
    pub(crate) hooks: Hooks,
    pub(crate) before_start: Option<BeforeStart>,
    pub(crate) embedded_selectors: Vec<(SharedString, SharedString)>,
}

/// What the app does itself.
pub(crate) struct Hooks {
    pub scenes: Rc<dyn SceneExtensions>,
    pub open_preference_center: Option<OpenPreferenceCenter>,
    pub open_url: Option<OpenUrl>,
    pub open_window: Option<OpenWindow>,
    pub share: Option<Share>,
    pub registration: Option<OnRegistration>,
    pub preference_center_theme: PreferenceCenterTheme,
    pub preference_center_text: PreferenceCenterText,
    pub words: Words,
    /// The app's own, or `None` to follow the window.
    pub scheme: Option<Scheme>,
    /// The app's own, or `None` to follow the language.
    pub layout_direction: Option<LayoutDirection>,
    pub host_style: AskHostStyle,
    pub breakpoints: Breakpoints,
    /// Whether a message waits for all of its custom views.
    pub requires_custom_views: bool,
}

/// Who shows the pushes that are not silent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Notifications {
    /// Cards in the corner of the window, in the front [`AirshipLayer`](crate::AirshipLayer).
    ///
    /// A card leaves after eight seconds, unless the push requires an interaction. Only time in
    /// which the user can see it counts: a push that comes while the window is hidden or another
    /// app is in front waits. The time starts again when the pointer or the keyboard was on the
    /// cards. There are at most 20, and the oldest gives way.
    InApp,
    /// The system. The id and the name tell it which app they come from. On macOS the app has
    /// to run from a bundle.
    System {
        app_id: SharedString,
        app_name: SharedString,
    },
    /// The system, for an app with notifications of its own. The app calls
    /// `App::set_app_identity`, and passes the responses it gets on to
    /// [`handle_notification_response`](crate::handle_notification_response).
    SystemSharedWithApp,
    /// The app, which follows [`Push::events`](crate::Push::events).
    App,
    /// The system where the SDK reaches it without help from the app, and the cards of
    /// [`InApp`](Self::InApp) everywhere else. A browser shows a push as a notification of the
    /// system, so this is the default.
    ///
    /// Today the system is Windows, for an app outside a package. The notifications come under
    /// the name of the program. Windows shows only those of an app it knows, so before the first
    /// one the SDK writes that name to `Software\Classes\AppUserModelId` in the registry of the
    /// user. [`System`](Self::System) gives the id and the name instead. Both draw the icon, the
    /// image and the buttons of the push, and the notification makes the sound of the system.
    ///
    /// On GPUI's test platform nothing reaches the system, and the cards stand in.
    #[default]
    Automatic,
}

/// The few words that this crate says itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// What assistive technology calls the preference center that opens over the window.
    pub preferences: SharedString,
    pub close: SharedString,
    pub dismiss_notification: SharedString,
    /// Said when text that a message wanted to share went to the clipboard instead.
    pub copied: SharedString,
}

impl Default for Words {
    fn default() -> Self {
        Self {
            preferences: "Preferences".into(),
            close: "Close".into(),
            dismiss_notification: "Dismiss notification".into(),
            copied: "Copied to the clipboard".into(),
        }
    }
}

/// What the app adds to messages.
pub trait SceneExtensions: 'static {
    /// The text for a localization key such as `ua_dismiss`, or `None` for the English one.
    fn translate(&self, _key: &str) -> Option<SharedString> {
        None
    }

    /// Whether [`Self::view`] has an answer to this need. The answer for a need must not change.
    ///
    /// Asked before a message shows. An HTML message without a web view is not shown at all. For
    /// a web page or a video inside a scene, false puts a button there which opens it in the
    /// browser. A custom view that the app does not provide is an empty place in its message,
    /// or keeps the message from showing with [`Options::require_custom_views`].
    fn provides(&self, _need: HostNeed<'_>) -> bool {
        false
    }

    /// A message with a web page or a video is about to show, so what the view takes long to
    /// start can start now. Called for each page and video, also when the message then does not
    /// show after all.
    fn prepare(&self, _need: HostNeed<'_>, _cx: &mut App) {}

    /// Builds the view, once for each place in a message.
    fn view(&self, _view: HostView, _window: &mut Window, _cx: &mut App) -> Option<AnyView> {
        None
    }

    /// Whether the app has a model for the text inputs of a message that ask for one, and
    /// whether it can be used now. `None` when the app has none. Such an input is then a plain
    /// text input, as in the Web SDK. Asked when a message opens.
    ///
    /// With a model, the result of a form says what the model made of a text, as the Android
    /// SDK reports it. Web SDK 2.25.2 sends no such thing.
    fn text_model(&self) -> Option<bool> {
        None
    }

    /// Derives from `text` what `inference` asks for, with the model of the app. `None` when the
    /// model gave no answer. The message gives up on an answer after two minutes.
    fn infer_from_text(
        &self,
        _text: String,
        _inference: airship::layout::model::AiInference,
    ) -> futures::future::BoxFuture<'static, Option<serde_json::Value>> {
        Box::pin(async { None })
    }
}

struct NoExtensions;

impl SceneExtensions for NoExtensions {}

impl Options {
    pub fn new(config: Config) -> Self {
        Self::from_builder(Airship::builder(config))
    }

    /// For an app that brings its own runtime, clock, storage or HTTP transport.
    pub fn with_core(core: CoreContext) -> Self {
        Self::from_builder(Airship::builder_with(core))
    }

    fn from_builder(builder: AirshipBuilder) -> Self {
        Self {
            builder,
            notifications: Notifications::default(),
            notification_position: (ToastEdge::Bottom, ToastAlign::End),
            hooks: Hooks {
                scenes: Rc::new(NoExtensions),
                open_preference_center: None,
                open_url: None,
                open_window: None,
                share: None,
                registration: None,
                preference_center_theme: PreferenceCenterTheme::default(),
                preference_center_text: PreferenceCenterText::default(),
                words: Words::default(),
                scheme: None,
                layout_direction: None,
                host_style: Rc::new(|_, _| HostStyle::default()),
                breakpoints: Breakpoints::default(),
                requires_custom_views: false,
            },
            before_start: None,
            embedded_selectors: Vec::new(),
        }
    }

    /// Receives pushes through the autopush server at this `wss` URL.
    pub fn push_server(mut self, url: Url) -> Self {
        self.builder = self.builder.push_server(url);
        self
    }

    pub fn push_transport(mut self, transport: Arc<dyn PushTransport>) -> Self {
        self.builder = self.builder.push_transport(transport);
        self
    }

    pub fn notifications(mut self, notifications: Notifications) -> Self {
        self.notifications = notifications;
        self
    }

    /// Short for [`Notifications::System`].
    pub fn system_notifications(
        self,
        app_id: impl Into<SharedString>,
        app_name: impl Into<SharedString>,
    ) -> Self {
        self.notifications(Notifications::System {
            app_id: app_id.into(),
            app_name: app_name.into(),
        })
    }

    /// Where the cards of [`Notifications::InApp`] are. The default is the bottom right corner.
    /// The newest is next to the edge.
    pub fn notification_position(mut self, edge: ToastEdge, align: ToastAlign) -> Self {
        self.notification_position = (edge, align);
        self
    }

    /// Opens a window of the app. Runs when the user clicks a system notification and the app
    /// has none.
    ///
    /// The click counts as soon as the new window has an [`AirshipLayer`](crate::AirshipLayer),
    /// so that a message it leads to appears there. A click that opens a URL needs no window.
    pub fn on_open_window(mut self, open: impl Fn(&mut App) + 'static) -> Self {
        self.hooks.open_window = Some(Rc::new(open));
        self
    }

    pub fn scene_extensions(mut self, extensions: impl SceneExtensions) -> Self {
        self.hooks.scenes = Rc::new(extensions);
        self
    }

    /// Goes to the app's own page when a message or a push opens a preference center by its id.
    pub fn on_open_preference_center(mut self, open: impl Fn(&str, &mut App) + 'static) -> Self {
        self.hooks.open_preference_center = Some(Rc::new(open));
        self
    }

    /// Sees every URL that an action opens, and every link in a scene, a form or a preference
    /// center. Returning false leaves it to the system. The flag is false when nobody clicked,
    /// as with an automation's actions. A relative URL arrives whole once the app has told
    /// [`airship::Airship::set_url`] where the user is, and as it is before that.
    /// [`airship::is_plain_web_link`] tells web pages from everything else.
    pub fn on_open_url(mut self, open: impl Fn(&str, bool, &mut App) -> bool + 'static) -> Self {
        self.hooks.open_url = Some(Rc::new(open));
        self
    }

    /// Hears of every address that a form or a form dialog of this crate registered, also when
    /// the form has left the screen by then. The events of the form itself come as well.
    pub fn on_registration(mut self, hear: impl Fn(&Registration, &mut App) + 'static) -> Self {
        self.hooks.registration = Some(Rc::new(hear));
        self
    }

    /// Shares text. GPUI has no share sheet, so the default copies it to the clipboard and says
    /// so.
    pub fn on_share(mut self, share: impl Fn(&str, &mut App) + 'static) -> Self {
        self.hooks.share = Some(Rc::new(share));
        self
    }

    /// How preference centers look, unless the app changes the view it got.
    pub fn preference_center_theme(mut self, theme: PreferenceCenterTheme) -> Self {
        self.hooks.preference_center_theme = theme;
        self
    }

    pub fn preference_center_text(mut self, text: PreferenceCenterText) -> Self {
        self.hooks.preference_center_text = text;
        self
    }

    /// Draws messages, preference centers, forms and prompts light or dark, whatever the window
    /// is. For an app with a theme of its own.
    ///
    /// A scheme in the [preference center theme](Self::preference_center_theme), or in the
    /// theme of a form or prompt, counts more.
    pub fn scheme(mut self, scheme: Scheme) -> Self {
        self.hooks.scheme = Some(scheme);
        self
    }

    /// Lays scenes out from left to right or from right to left, whatever the language is, as the
    /// `dir` of a web page does. Without this the language of Airship decides.
    pub fn layout_direction(mut self, direction: LayoutDirection) -> Self {
        self.hooks.layout_direction = Some(direction);
        self
    }

    /// How scenes look where a web page would decide it with its stylesheet: scroll bars, focus
    /// rings and the colour scheme. Without this they look as on a page that has none.
    ///
    /// Asked each time a scene is drawn, so it can read the theme of the app. After a change,
    /// draw the windows again with `cx.refresh_windows()`. A scene keeps the colour scheme that
    /// it opened with. A scheme in it counts more than [`scheme`](Self::scheme).
    pub fn host_style(mut self, style: impl Fn(&Window, &App) -> HostStyle + 'static) -> Self {
        self.hooks.host_style = Rc::new(style);
        self
    }

    /// The lengths of the longer side of the window at which messages change to their medium and
    /// large designs. They are 1024 and 1920 by default, as in the web SDK.
    pub fn display_breakpoints(mut self, breakpoints: Breakpoints) -> Self {
        self.hooks.breakpoints = breakpoints;
        self
    }

    pub fn words(mut self, words: Words) -> Self {
        self.hooks.words = words;
        self
    }

    /// Runs when everything is there but nothing has happened yet: the moment to register
    /// actions, delegates and permissions, or to switch features off. After an error Airship
    /// does not start, and [`init`](crate::init) returns the error.
    pub fn before_start(
        mut self,
        prepare: impl FnOnce(&Airship, &mut App) -> Result<()> + 'static,
    ) -> Self {
        self.before_start = Some(Box::new(prepare));
        self
    }

    /// Does not show a message with a custom view unless [`SceneExtensions::provides`] says
    /// that the app has it. By default such a message shows, and a custom view that nobody
    /// draws is an empty place in it, as in the web SDK.
    pub fn require_custom_views(mut self) -> Self {
        self.hooks.requires_custom_views = true;
        self
    }

    /// The embedded id for each name of an [`EmbeddedPlace`](crate::EmbeddedPlace), as
    /// `embeddedViews.selectors` in the options of the web SDK.
    /// [`EmbeddedSelectors`](crate::EmbeddedSelectors) changes them while the app runs.
    pub fn embedded_selectors<S: Into<SharedString>, I: Into<SharedString>>(
        mut self,
        selectors: impl IntoIterator<Item = (S, I)>,
    ) -> Self {
        let selectors = selectors.into_iter();
        let selectors = selectors.map(|(name, id)| (name.into(), id.into()));
        self.embedded_selectors = selectors.collect();
        self
    }
}

impl From<Config> for Options {
    fn from(config: Config) -> Self {
        Self::new(config)
    }
}
