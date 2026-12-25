use std::collections::HashMap;

use serde_json::{Value, json};

use super::SceneState;
use crate::model::{MediaAudio, MediaPlayback, NodeId, VideoController, VideoGroup, ViewKind};

/// The video controllers of a scene.
#[derive(Debug, Clone, Default)]
pub(super) struct Videos {
    controllers: Vec<Controller>,
    /// Play and sound switches. Controllers in one group point at the same one.
    switches: Vec<Option<bool>>,
    groups: HashMap<(Switch, String), usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Switch {
    Playing,
    Muted,
}

#[derive(Debug, Clone)]
struct Controller {
    /// Absent controls every video.
    videos: Option<Vec<String>>,
    playing: usize,
    muted: usize,
}

impl Videos {
    pub fn add(&mut self, controller: &VideoController) -> usize {
        let playing = self.switch(Switch::Playing, controller.play_group.as_ref());
        let muted = self.switch(Switch::Muted, controller.mute_group.as_ref());
        self.controllers.push(Controller {
            videos: controller.video_scope.clone(),
            playing,
            muted,
        });
        self.controllers.len() - 1
    }

    fn switch(&mut self, switch: Switch, group: Option<&VideoGroup>) -> usize {
        let fresh = self.switches.len();
        let index = match group {
            Some(group) => *self
                .groups
                .entry((switch, group.identifier.clone()))
                .or_insert(fresh),
            None => fresh,
        };
        if index == fresh {
            self.switches.push(None);
        }
        index
    }

    fn controls(&self, controller: usize, identifier: Option<&str>) -> bool {
        match &self.controllers[controller].videos {
            None => true,
            Some(videos) => identifier.is_some_and(|id| videos.iter().any(|it| it == id)),
        }
    }

    pub fn set_playing(&mut self, controller: usize, identifier: Option<&str>, is_playing: bool) {
        if self.controls(controller, identifier) {
            self.switches[self.controllers[controller].playing] = Some(is_playing);
        }
    }

    pub fn set_muted(&mut self, controller: usize, identifier: Option<&str>, is_muted: bool) {
        if self.controls(controller, identifier) {
            self.switches[self.controllers[controller].muted] = Some(is_muted);
        }
    }

    /// `(playing, muted)` as far as the controller has a say in it. A switch that nothing has set
    /// plays and mutes, whatever the options of the video say.
    pub fn commanded(
        &self,
        controller: usize,
        identifier: Option<&str>,
    ) -> (Option<bool>, Option<bool>) {
        if !self.controls(controller, identifier) {
            return (None, None);
        }
        let it = &self.controllers[controller];
        let read = |index: usize| Some(self.switches[index].unwrap_or(true));
        (read(it.playing), read(it.muted))
    }

    pub fn run_playback(&mut self, controller: usize, command: MediaPlayback) {
        let switch = &mut self.switches[self.controllers[controller].playing];
        *switch = Some(match command {
            MediaPlayback::Play => true,
            MediaPlayback::Pause => false,
            MediaPlayback::Toggle => !switch.unwrap_or(true),
        });
    }

    pub fn run_audio(&mut self, controller: usize, command: MediaAudio) {
        let switch = &mut self.switches[self.controllers[controller].muted];
        *switch = Some(match command {
            MediaAudio::Mute => true,
            MediaAudio::Unmute => false,
            MediaAudio::Toggle => !switch.unwrap_or(true),
        });
    }

    /// `$video.current`. The first controller speaks for views outside all of
    /// them.
    pub fn payload(&self, controller: Option<usize>) -> Value {
        let controller = self.controllers.get(controller.unwrap_or(0));
        let read = |index: Option<usize>| index.and_then(|it| self.switches[it]).unwrap_or(true);
        json!({
            "playing": read(controller.map(|it| it.playing)),
            "muted": read(controller.map(|it| it.muted)),
        })
    }
}

impl SceneState {
    /// The controller above a video, and the name the video goes by.
    pub(super) fn video_of(&self, media: NodeId) -> Option<(usize, Option<String>)> {
        let node = self.nodes.get(&media)?;
        let ViewKind::Media(it) = &node.view.kind else {
            return None;
        };
        Some((node.scope.video?, it.identifier.clone()))
    }
}
