//! Connects a [`SceneView`] with the SDK.

use std::{rc::Rc, sync::Arc};

use airship::{
    InAppMessage, Locale, MessageDetails, SceneSession, Scenes,
    layout::{
        environment::LayoutDirection,
        legacy::DisplayContent,
        model::{AirshipLayout, AsyncViewAuth},
        report::Resolution,
        scene::{AsyncViewError, InputToValidate, InputVerdict, SceneEffect, SceneEvent},
    },
};
use airship_scene_view::{
    HostNeed, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent,
};
use airship_ui::ImageLoader;
use futures::{FutureExt, future::BoxFuture};
use gpui::{AnyView, App, AppContext, Entity, SharedString, Window};
use serde_json::Value;

use crate::{options::SceneExtensions, sdk::Sdk};

const RIGHT_TO_LEFT: [&str; 7] = ["ar", "ckb", "dv", "fa", "he", "ur", "yi"];

/// The scene that shows a message, also one of the older kinds.
pub(crate) fn layout_of(message: &InAppMessage) -> Result<AirshipLayout, String> {
    let kind = serde_json::to_value(message.display_type).unwrap_or_default();
    let kind = kind.as_str().unwrap_or_default();
    DisplayContent::parse(kind, message.display.clone())
        .map_err(|error| error.to_string())?
        .into_layout()
        .ok_or_else(|| "the app draws messages of this kind itself".into())
}

pub(crate) fn open(
    layout: Arc<AirshipLayout>,
    message: &MessageDetails,
    window: &mut Window,
    cx: &mut App,
) -> Entity<SceneView> {
    let sdk = cx.global::<Sdk>();
    let airship = &sdk.airship;
    let services = Rc::new(Services {
        scenes: airship.scenes().clone(),
        images: sdk.images.clone(),
        extensions: sdk.hooks.scenes.clone(),
    });
    let user = airship.channel().id();
    let user = user.as_ref().map_or("", |id| id.as_str());
    let mut options = SceneOptions::new(format!("{}:{user}", message.id), window);
    let locale = airship.locale().get();
    options.environment.direction = direction(&locale);
    options.environment.locale = locale.to_string();
    cx.new(|cx| SceneView::new(layout, options, services, window, cx))
}

pub(crate) fn direction(locale: &Locale) -> LayoutDirection {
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

/// Reports that a scene closed which could not close itself, because it was taken away or its
/// window is gone. A scene that is closing already has said so.
pub(crate) fn report_closed(view: &Entity<SceneView>, session: &SceneSession, cx: &App) {
    let mut state = view.read(cx).state().clone();
    for effect in state.apply(SceneEvent::DismissRequested(Resolution::UserDismissed)) {
        if let SceneEffect::Report { report, context } = effect {
            session.report(&report, &context);
        }
    }
}

struct Services {
    scenes: Scenes,
    images: ImageLoader,
    extensions: Rc<dyn SceneExtensions>,
}

impl SceneServices for Services {
    fn image_loader(&self) -> ImageLoader {
        self.images.clone()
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
        self.extensions.provides(need)
    }

    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        self.extensions.view(view, window, cx)
    }
}
