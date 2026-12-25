use std::cell::{Cell, RefCell};
use std::rc::Rc;

use airship_layout::model::{AsyncViewAuth, MediaFit, MediaType, NodeId, Position, VideoOptions};
use airship_layout::scene::{
    AsyncViewError, InputToValidate, InputVerdict, SceneEvent, VideoPlayback,
};
use airship_ui::{ImageLoader, LoadedImage};
use futures::FutureExt;
use futures::future::BoxFuture;
use gpui::{
    AnyView, App, Bounds, EntityId, IntoElement, Pixels, SharedString, Styled, WeakEntity, Window,
    canvas,
};
use serde_json::{Map, Value};

use crate::host_style::HostStyle;
use crate::paint_order::HostPlace;
use crate::scene_view::SceneView;

/// What a scene needs from the app around it.
///
/// Futures are dropped when the scene closes.
pub trait SceneServices: 'static {
    fn image_loader(&self) -> ImageLoader;

    /// How the scene looks where a web page would decide it with its stylesheet. Asked once each
    /// time the scene is drawn.
    fn host_style(&self, window: &Window, cx: &App) -> HostStyle {
        let _ = (window, cx);
        HostStyle::default()
    }

    /// The image at `url`, if the host has it already. The scene then draws it from its first
    /// frame on, and does not ask the loader for it.
    fn loaded_image(&self, url: &str, cx: &App) -> Option<LoadedImage> {
        let _ = (url, cx);
        None
    }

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
    ///
    /// The view is dropped when the scene lets go of it. A [`HostAreaFollower`]
    /// tells it where it is in `window`, and when it is out of sight.
    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        let _ = (view, window, cx);
        None
    }

    /// Whether the app has a model that derives values from what the user
    /// types, and whether it can be used now. `None` when the app has none. A
    /// text input that asks for a model is then a plain input, as in the Web
    /// SDK. Read when the scene opens. [`SceneView::set_text_model`] tells a
    /// later change.
    fn text_model(&self) -> Option<bool> {
        None
    }

    /// Derives from `text` what `inference` asks for, with the model of the
    /// app. `None` when the model gave no answer. An answer that does not fit
    /// `inference.output_schema` counts as none. The scene asks once for a
    /// text and again when the text has changed, and it gives up on an answer
    /// after two minutes.
    fn infer_from_text(
        &self,
        text: String,
        inference: airship_layout::model::AiInference,
    ) -> BoxFuture<'static, Option<Value>> {
        let _ = (text, inference);
        async { None }.boxed()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostNeed<'a> {
    /// A `custom_view` with this name.
    CustomView(&'a str),
    /// A `web_view` with the page at this address.
    WebView {
        url: &'a str,
    },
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
        place: HostPlace,
    },
    Video(VideoPlayer),
}

impl HostView {
    /// What tells it from another view at the same place.
    pub(crate) fn source(&self) -> &str {
        match self {
            Self::Custom { name, .. } => name,
            Self::Web { url, .. } => url,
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
    /// How the picture fills the place.
    pub fit: MediaFit,
    /// Where [`MediaFit::FitCrop`] crops. The Web SDK crops every video around its middle.
    pub position: Option<Position>,
    /// Whether it is a decoration behind other content.
    pub is_background: bool,
    pub place: HostPlace,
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

    /// Whether the pages around the video stand still, because a button or a long press paused
    /// them. The video pauses with them, and [`Self::set_playing`] is not for that.
    pub fn is_held(&self, cx: &App) -> bool {
        self.scene
            .upgrade()
            .and_then(|scene| scene.read(cx).state().pager(self.node))
            .is_some_and(|pager| pager.is_paused)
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

/// Where a view of the host is in its window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostArea {
    /// The place of the view, in the coordinates of the window.
    pub bounds: Bounds<Pixels>,
    /// The part of it that shows. What is around the view cuts off the rest.
    pub visible: Bounds<Pixels>,
}

/// Tells a view of the host where it is, for what lies over the window and is not drawn by
/// GPUI, such as a native web view.
///
/// The view keeps the follower for as long as it lives, and draws its
/// [`marker`](Self::marker).
pub struct HostAreaFollower(Rc<Followed>);

type AreaChanged = dyn Fn(Option<HostArea>, &mut Window, &mut App);

struct Followed {
    on_change: Box<AreaChanged>,
    /// Where the marker is painted, each place for an unbroken run of frames. The first one
    /// counts.
    places: RefCell<Vec<(EntityId, HostArea)>>,
    told: Cell<Option<HostArea>>,
}

/// Exists for as long as one frame after the other paints the marker at one place.
struct Place;

impl HostAreaFollower {
    /// `on_change` is called after the first frame that shows the view, and after each frame
    /// in which its area differs from the frame before. It is called with `None` after a
    /// frame without the view, because its page is not the current one, or because its scene
    /// is not drawn or has closed. It is not called when the window closes.
    ///
    /// A handle to the view in `on_change` must be a weak one, or the view is never dropped.
    pub fn new(on_change: impl Fn(Option<HostArea>, &mut Window, &mut App) + 'static) -> Self {
        Self(Rc::new(Followed {
            on_change: Box::new(on_change),
            places: RefCell::default(),
            told: Cell::new(None),
        }))
    }

    /// Draw it as a child of the element whose area counts. It takes no room and no clicks.
    pub fn marker(&self) -> impl IntoElement + use<> {
        let followed = self.0.clone();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let area = HostArea {
                    bounds,
                    visible: bounds.intersect(&window.content_mask().bounds),
                };
                // A view may draw several followers. The state holds on to its own one, so no
                // other follower gets the address meanwhile.
                let key = ("airship-host-area", Rc::as_ptr(&followed) as usize);
                let place = window.use_keyed_state(key, cx, |window, cx| {
                    let followed = followed.clone();
                    let place = cx.entity_id();
                    cx.on_release_in(window, move |_, window, cx| {
                        followed.places.borrow_mut().retain(|(it, _)| *it != place);
                        followed.tell(window, cx);
                    })
                    .detach();
                    Place
                });
                followed.note(place.entity_id(), area);
                if followed.has_news() {
                    // The host may change what GPUI is drawing right now.
                    window.defer(cx, move |window, cx| followed.tell(window, cx));
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

impl Followed {
    /// Notes where a place is in this frame.
    fn note(&self, place: EntityId, area: HostArea) {
        let mut places = self.places.borrow_mut();
        match places.iter_mut().find(|(it, _)| *it == place) {
            Some((_, known)) => *known = area,
            None => places.push((place, area)),
        }
    }

    fn current(&self) -> Option<HostArea> {
        self.places.borrow().first().map(|(_, area)| *area)
    }

    fn has_news(&self) -> bool {
        self.current() != self.told.get()
    }

    fn tell(&self, window: &mut Window, cx: &mut App) {
        if !self.has_news() {
            return;
        }
        let area = self.current();
        self.told.set(area);
        (self.on_change)(area, window, cx);
    }
}
