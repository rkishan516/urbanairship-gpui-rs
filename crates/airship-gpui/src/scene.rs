//! Connects a [`SceneView`] with the SDK.

use std::{rc::Rc, sync::Arc};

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
    HostNeed, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent,
};
use airship_ui::{ImageLoader, Scheme};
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
    options.environment.breakpoints = sdk.hooks.breakpoints;
    if let Some(scheme) = sdk.hooks.scheme {
        options.environment.dark_mode = scheme == Scheme::Dark;
        options.follows_appearance = false;
    }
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
