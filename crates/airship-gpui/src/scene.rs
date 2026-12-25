//! Connects a [`SceneView`] with the SDK.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use airship::{
    DisplayOutcome, InAppMessage, Locale, MessageDetails, SceneSession, Scenes,
    layout::{
        environment::LayoutDirection,
        legacy::DisplayContent,
        model::{AirshipLayout, AsyncViewAuth},
        report::Resolution,
        scene::{AsyncViewError, InputToValidate, InputVerdict, SceneEffect, SceneEvent},
    },
};
use airship_scene_view::{
    HostNeed, HostStyle, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent,
};
use airship_ui::ImageLoader;
use futures::{FutureExt, future::BoxFuture};
use gpui::{AnyView, App, AppContext, Entity, EntityId, Global, SharedString, WeakEntity, Window};
use serde_json::{Map, Value};

use crate::{options::SceneExtensions, sdk::Sdk};

const RIGHT_TO_LEFT: [&str; 7] = ["ar", "ckb", "dv", "fa", "he", "ur", "yi"];

/// Draws the custom views of messages, as an `InAppCustomViewDelegate` does for the web SDK.
///
/// ```no_run
/// use std::{collections::HashMap, rc::Rc};
///
/// use airship_gpui::{CustomViewDelegate, set_custom_view_delegate};
/// use gpui::{AnyView, App, Context, Window, div, prelude::*};
///
/// struct StoreMap {
///     city: String,
/// }
///
/// impl Render for StoreMap {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         div().child(format!("Stores in {}", self.city))
///     }
/// }
///
/// struct ShopViews;
///
/// impl CustomViewDelegate for ShopViews {
///     fn custom_view_shown(
///         &self,
///         name: &str,
///         properties: &HashMap<String, String>,
///         _: &mut Window,
///         cx: &mut App,
///     ) -> Option<AnyView> {
///         if name != "store_map" {
///             return None;
///         }
///         let city = properties.get("city")?.clone();
///         Some(cx.new(|_| StoreMap { city }).into())
///     }
/// }
///
/// fn draw_custom_views(cx: &mut App) {
///     set_custom_view_delegate(Some(Rc::new(ShopViews)), cx);
/// }
/// ```
pub trait CustomViewDelegate: 'static {
    /// Called once for each custom view of a message, when its place is first drawn, with the
    /// name and the properties that the message gives it.
    ///
    /// Every value is text here. A number, a truth value, a list or an object comes as its JSON,
    /// for example `"3"` or `"true"`, so parse it. The Web SDK hands over the typed value.
    ///
    /// The view fills the place of the custom view, and is dropped when the message closes.
    /// `None` leaves the place empty.
    fn custom_view_shown(
        &self,
        name: &str,
        properties: &HashMap<String, String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView>;
}

struct CustomViews(Option<Rc<dyn CustomViewDelegate>>);

impl Global for CustomViews {}

/// Sets who draws the custom views of messages from now on, or nobody with `None`. There is one
/// delegate at a time, and the app may set it at any time, also before [`init`](crate::init).
///
/// A custom view that is on screen keeps what it has. One that nobody draws is an empty place
/// in its message, so set the delegate before the first message can show.
pub fn set_custom_view_delegate(delegate: Option<Rc<dyn CustomViewDelegate>>, cx: &mut App) {
    cx.set_global(CustomViews(delegate));
}

/// The scene that shows a message, also one of the older kinds.
pub(crate) fn layout_of(message: &InAppMessage) -> Result<AirshipLayout, String> {
    let kind = serde_json::to_value(message.display_type).unwrap_or_default();
    let kind = kind.as_str().unwrap_or_default();
    DisplayContent::parse(kind, message.display.clone())
        .map_err(|error| error.to_string())?
        .into_layout()
        .ok_or_else(|| "the app draws messages of this kind itself".into())
}

/// The message that a scene shows, for a view of the app inside it.
///
/// An HTML page can show the name and the extras of its message, for example.
#[derive(Clone)]
pub struct ShownMessage {
    pub details: MessageDetails,
    /// Reports go out under the message. The scene sends its own ones by itself.
    pub session: SceneSession,
}

#[derive(Default)]
struct ShownMessages(HashMap<EntityId, ShownMessage>);

impl Global for ShownMessages {}

/// The message that `scene` shows. `None` for a scene that the app opened without the SDK.
///
/// A [`HostView`] names its scene.
pub fn message_of(scene: &WeakEntity<SceneView>, cx: &App) -> Option<ShownMessage> {
    let shown = cx.try_global::<ShownMessages>()?;
    shown.0.get(&scene.entity_id()).cloned()
}

pub(crate) fn open(
    layout: Arc<AirshipLayout>,
    message: ShownMessage,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SceneView> {
    let sdk = cx.global::<Sdk>();
    let airship = &sdk.airship;
    let services = Rc::new(Services {
        scenes: airship.scenes().clone(),
        images: sdk.images.clone(),
        extensions: sdk.hooks.scenes.clone(),
        requires_custom_views: sdk.hooks.requires_custom_views,
    });
    let user = airship.channel().id();
    let user = user.as_ref().map_or("", |id| id.as_str());
    let mut options = SceneOptions::new(format!("{}:{user}", message.details.id), window);
    let locale = airship.locale().get();
    let chosen = sdk.hooks.layout_direction;
    options.environment.direction = chosen.unwrap_or_else(|| direction(&locale));
    options.environment.locale = locale.to_string();
    options.environment.breakpoints = sdk.hooks.breakpoints;
    let scene = cx.new(|cx| SceneView::new(layout, options, services, window, cx));
    let id = scene.entity_id();
    cx.default_global::<ShownMessages>().0.insert(id, message);
    cx.observe_release(&scene, move |_, cx| {
        cx.default_global::<ShownMessages>().0.remove(&id);
    })
    .detach();
    scene
}

fn direction(locale: &Locale) -> LayoutDirection {
    if RIGHT_TO_LEFT.contains(&locale.language()) {
        LayoutDirection::RightToLeft
    } else {
        LayoutDirection::LeftToRight
    }
}

/// Passes on what the scene asks of the SDK. Its coming and going is up to the caller.
pub(crate) fn pass_on(event: &SceneViewEvent, session: &SceneSession) {
    match event {
        SceneViewEvent::Report { report, context } => session.report(report, context),
        SceneViewEvent::RunActions { actions, context } => session.run_actions(actions, context),
        SceneViewEvent::SetAttributes(changes) => {
            if let Err(error) = session.set_attributes(changes) {
                tracing::warn!(%error, "the answers of a form are not all stored");
            }
        }
        SceneViewEvent::RegisterChannels(registrations) => {
            session.register_channels(registrations.clone());
        }
        SceneViewEvent::OpenUrl(url) => session.open_url(url),
        SceneViewEvent::Displayed
        | SceneViewEvent::NotDisplayable(_)
        | SceneViewEvent::Dismissed { .. } => {}
    }
}

/// How the display ended, if the event is about that.
pub(crate) fn outcome(event: &SceneViewEvent) -> Option<DisplayOutcome> {
    match event {
        SceneViewEvent::NotDisplayable(reason) => {
            Some(DisplayOutcome::NotDisplayable(reason.to_string()))
        }
        SceneViewEvent::Dismissed { cancel: true } => Some(DisplayOutcome::Cancelled),
        SceneViewEvent::Dismissed { cancel: false } => Some(DisplayOutcome::Finished),
        _ => None,
    }
}

/// Whether the scene has closed itself. It reported that, and is there only for as long as its
/// exit animation takes.
pub(crate) fn is_leaving(view: &Entity<SceneView>, cx: &App) -> bool {
    dismissed_by_user(view, cx).is_empty()
}

/// Reports that a scene closed which could not close itself, because it was taken away or its
/// window is gone. Does nothing for one that is leaving.
pub(crate) fn report_closed(view: &Entity<SceneView>, session: &SceneSession, cx: &App) {
    for effect in dismissed_by_user(view, cx) {
        if let SceneEffect::Report { report, context } = effect {
            session.report(&report, &context);
        }
    }
}

/// What would follow if the user dismissed the scene now.
fn dismissed_by_user(view: &Entity<SceneView>, cx: &App) -> Vec<SceneEffect> {
    let mut state = view.read(cx).state().clone();
    state.apply(SceneEvent::DismissRequested(Resolution::UserDismissed))
}

struct Services {
    scenes: Scenes,
    images: ImageLoader,
    extensions: Rc<dyn SceneExtensions>,
    requires_custom_views: bool,
}

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        self.images.clone()
    }

    fn host_style(&self, window: &Window, cx: &App) -> HostStyle {
        let hooks = &cx.global::<Sdk>().hooks;
        let mut style = (hooks.host_style)(window, cx);
        style.scheme = style.scheme.or(hooks.scheme);
        style
    }

    fn validate_input(&self, input: InputToValidate) -> BoxFuture<'static, InputVerdict> {
        self.scenes.validate_input(input).boxed()
    }

    fn load_async_view(
        &self,
        url: String,
        auth: Option<AsyncViewAuth>,
    ) -> BoxFuture<'static, Result<Value, AsyncViewError>> {
        self.scenes.load_async_view(&url, auth).boxed()
    }

    fn translate(&self, key: &str) -> Option<SharedString> {
        self.extensions.translate(key)
    }

    fn provides(&self, need: HostNeed<'_>) -> bool {
        match need {
            // The web SDK shows a message whose custom view nobody draws, with that place empty.
            HostNeed::CustomView(_) if !self.requires_custom_views => true,
            _ => self.extensions.provides(need),
        }
    }

    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        let HostView::Custom { name, properties } = &view else {
            return self.extensions.view(view, window, cx);
        };
        let delegate = cx.try_global::<CustomViews>().and_then(|it| it.0.clone());
        let drawn = delegate.and_then(|delegate| {
            delegate.custom_view_shown(name, &as_texts(properties), window, cx)
        });
        if drawn.is_some() {
            return drawn;
        }
        // Extensions written for the stricter rule expect only the names that they provide.
        if !self.extensions.provides(HostNeed::CustomView(name)) {
            return None;
        }
        self.extensions.view(view, window, cx)
    }

    fn text_model(&self) -> Option<bool> {
        self.extensions.text_model()
    }

    fn infer_from_text(
        &self,
        text: String,
        inference: airship::layout::model::AiInference,
    ) -> BoxFuture<'static, Option<Value>> {
        self.extensions.infer_from_text(text, inference)
    }
}

fn as_texts(properties: &Map<String, Value>) -> HashMap<String, String> {
    let text = |value: &Value| match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let pairs = properties.iter();
    pairs
        .map(|(key, value)| (key.clone(), text(value)))
        .collect()
}
