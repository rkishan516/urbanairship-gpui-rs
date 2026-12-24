use airship_layout::model::{AsyncViewAuth, MediaType, NodeId, VideoOptions};
use airship_layout::scene::{
    AsyncViewError, InputToValidate, InputVerdict, SceneEvent, VideoPlayback,
};
use airship_ui::ImageLoader;
use futures::FutureExt;
use futures::future::BoxFuture;
use gpui::{AnyView, App, SharedString, WeakEntity, Window};
use serde_json::{Map, Value};

use crate::scene_view::SceneView;

/// What a scene needs from the app around it.
///
/// Futures are dropped when the scene closes.
pub trait SceneServices: 'static {
    fn image_loader(&self) -> ImageLoader;

    /// Asks Airship whether an address can be reached. The scene gives up after
    /// a minute, and asks again.
    fn validate_input(&self, input: InputToValidate) -> BoxFuture<'static, InputVerdict> {
        let _ = input;
        async { InputVerdict::Unavailable }.boxed()
    }

    /// Loads the JSON body of a view that is fetched while the scene shows. The
    /// scene gives up after a minute.
    fn load_async_view(
        &self,
        url: String,
        auth: Option<AsyncViewAuth>,
    ) -> BoxFuture<'static, Result<Value, AsyncViewError>> {
        let _ = (url, auth);
        async { Err(AsyncViewError::Client) }.boxed()
    }

    /// The text for a localization key such as `ua_dismiss`, or `None` to use
    /// the next key or the text of the layout.
    fn translate(&self, key: &str) -> Option<SharedString> {
        let _ = key;
        None
    }

    /// Whether [`Self::host_view`] has an answer for `need`.
    fn provides(&self, need: HostNeed<'_>) -> bool {
        let _ = need;
        false
    }

    /// Builds what GPUI has no element for. Called once for each place in the
    /// scene, which keeps the view until it closes, or until the state of the
    /// scene puts a video with another address there.
    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        let _ = (view, window, cx);
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostNeed<'a> {
    /// A `custom_view` with this name.
    CustomView(&'a str),
    WebView,
    Video(MediaType),
}

/// A part of a scene that the host draws.
pub enum HostView {
    Custom {
        name: String,
        properties: Map<String, Value>,
    },
    Web {
        url: String,
    },
    Video(VideoPlayer),
}

impl HostView {
    /// What tells it from another view at the same place.
    pub(crate) fn source(&self) -> &str {
        match self {
            Self::Custom { name, .. } => name,
            Self::Web { url } => url,
            Self::Video(video) => &video.url,
        }
    }
}

/// A video that the host plays, and its connection to the scene around it.
///
/// Observe [`Self::scene`] to follow [`Self::playback`].
#[derive(Clone)]
pub struct VideoPlayer {
    pub scene: WeakEntity<SceneView>,
    /// A file, or a page of the service in `media_type`.
    pub url: String,
    pub media_type: MediaType,
    pub options: VideoOptions,
    /// Whether it is a decoration behind other content.
    pub is_background: bool,
    pub(crate) node: NodeId,
}

impl VideoPlayer {
    /// What the scene's own buttons and page changes ask of the video.
    pub fn playback(&self, cx: &App) -> VideoPlayback {
        self.scene
            .upgrade()
            .map(|scene| scene.read(cx).state().video(self.node))
            .unwrap_or_default()
    }

    /// The user used the player's own play button.
    pub fn set_playing(&self, is_playing: bool, window: &mut Window, cx: &mut App) {
        let media = self.node;
        self.tell(
            SceneEvent::VideoPlayingChanged { media, is_playing },
            window,
            cx,
        );
    }

    /// The user used the player's own mute button.
    pub fn set_muted(&self, is_muted: bool, window: &mut Window, cx: &mut App) {
        let media = self.node;
        self.tell(
            SceneEvent::VideoMutedChanged { media, is_muted },
            window,
            cx,
        );
    }

    /// Holds the clock of the page until [`Self::ready`], but for no longer than
    /// half a minute.
    pub fn loading(&self, window: &mut Window, cx: &mut App) {
        self.tell(SceneEvent::MediaLoading(self.node), window, cx);
    }

    pub fn ready(&self, window: &mut Window, cx: &mut App) {
        self.tell(SceneEvent::MediaReady(self.node), window, cx);
    }

    /// Waits for the current update, because hosts call this from views that
    /// the scene is drawing.
    fn tell(&self, event: SceneEvent, window: &mut Window, cx: &mut App) {
        let scene = self.scene.clone();
        window.defer(cx, move |window, cx| {
            scene
                .update(cx, |scene, cx| scene.apply(event, window, cx))
                .ok();
        });
    }
}
