//! The model that an app may have for the text of inputs that ask for one.

use std::future::Future;
use std::time::Duration;

use airship_layout::model::AiInference;
use airship_layout::scene::{InferenceRequestId, SceneEvent};
use futures::future::{Either, select};
use futures::pin_mut;
use gpui::{App, Context, Window};

use super::SceneView;

/// How long the model may take. The Airship Android SDK waits as long.
const TIMEOUT: Duration = Duration::from_secs(120);

impl SceneView {
    /// Tells the scene whether the model of the app can be used from now on.
    /// [`SceneServices::text_model`](crate::SceneServices::text_model) says it
    /// for the time when the scene opens.
    pub fn set_text_model(
        &mut self,
        is_available: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = SceneEvent::TextInferenceChanged { is_available };
        self.apply(event, window, cx);
    }

    /// Asks the app whether it has a model, before the first frame.
    pub(super) fn meet_text_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(is_available) = self.services.text_model() {
            self.set_text_model(is_available, window, cx);
        }
    }

    /// The answer of the app's model as an event for the scene.
    pub(super) fn infer_from_text(
        &self,
        request: InferenceRequestId,
        text: String,
        inference: AiInference,
        cx: &App,
    ) -> impl Future<Output = SceneEvent> + use<> {
        let output = self.services.infer_from_text(text, inference);
        let timeout = cx.background_executor().timer(TIMEOUT);
        async move {
            pin_mut!(timeout);
            let output = match select(output, timeout).await {
                Either::Left((output, _)) => output,
                Either::Right(_) => None,
            };
            SceneEvent::TextInferred { request, output }
        }
    }
}
