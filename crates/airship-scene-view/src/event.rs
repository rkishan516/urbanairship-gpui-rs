use airship_layout::report::{LayoutContext, Report};
use airship_layout::scene::{AttributeChange, ChannelRegistration};
use gpui::EventEmitter;
use serde_json::{Map, Value};

use crate::check::NotDisplayable;
use crate::scene_view::SceneView;

/// What a scene asks of its host.
///
/// `Displayed` or `NotDisplayable` comes first and only once. `Dismissed` comes
/// last, when the scene has left the screen and its view can be dropped.
#[derive(Debug, Clone)]
pub enum SceneViewEvent {
    Displayed,
    /// The layout needs something this host cannot draw. Nothing was shown.
    NotDisplayable(NotDisplayable),
    Report {
        report: Report,
        context: LayoutContext,
    },
    RunActions {
        actions: Map<String, Value>,
        context: LayoutContext,
    },
    SetAttributes(Vec<AttributeChange>),
    RegisterChannels(Vec<ChannelRegistration>),
    OpenUrl(String),
    /// `cancel` ends the whole schedule, not only this display.
    Dismissed {
        cancel: bool,
    },
}

impl EventEmitter<SceneViewEvent> for SceneView {}
