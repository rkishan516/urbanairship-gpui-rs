//! Systems on which this crate cannot put a web view into a GPUI window.

use std::rc::Rc;

use airship_gpui::scene_view::{HostPlace, VideoPlayer};
use gpui::{AnyView, App, SharedString, Window};

use crate::content::Settings;

/// Never exists, so that scenes keep what they do without web views.
pub(crate) enum Host {}

impl Host {
    pub(crate) fn start(_: &mut App) -> Option<Self> {
        None
    }

    pub(crate) fn prepare(&self, _: &Settings, _: &mut App) {
        match *self {}
    }

    pub(crate) fn page(
        &self,
        _: String,
        _: HostPlace,
        _: SharedString,
        _: &Rc<Settings>,
        _: &mut Window,
        _: &mut App,
    ) -> AnyView {
        match *self {}
    }

    pub(crate) fn video(
        &self,
        _: VideoPlayer,
        _: &Rc<Settings>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<AnyView> {
        match *self {}
    }
}
