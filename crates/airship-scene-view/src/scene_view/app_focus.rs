//! What had the focus of a window before its scenes took it.
//!
//! There is one record for all scenes of a window, because they take the focus from each other and
//! close in any order.

use std::collections::HashMap;

use gpui::{App, FocusHandle, Global, Window, WindowId};

#[derive(Default)]
struct Records(HashMap<WindowId, Record>);

impl Global for Records {}

#[derive(Default)]
struct Record {
    scenes: Vec<Scene>,
    /// The places that a scene took the focus from, the last one at the end. The app has at most
    /// one of them, and so has each scene.
    left: Vec<Place>,
}

struct Scene {
    root: FocusHandle,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Open,
    /// It gives the focus away and gets none, but can still be drawn.
    Closed,
    /// It has closed and has given the focus back, which it does once.
    Left,
    /// Its view is gone as well. The last frame can still have it.
    Released,
}

struct Place {
    /// The root of a scene, or `None` for the app.
    owner: Option<FocusHandle>,
    focus: FocusHandle,
}

impl Record {
    fn owner(&self, focus: &FocusHandle, window: &Window) -> Option<&Scene> {
        let mut scenes = self.scenes.iter();
        scenes.find(|it| it.root.contains(focus, window))
    }

    /// Whether the last frame has `focus`, and no scene takes it away with it.
    fn stays(&self, focus: &FocusHandle, window: &Window) -> bool {
        let owner = self.owner(focus, window);
        focus.is_rendered(window) && owner.is_none_or(|it| it.stage == Stage::Open)
    }

    fn set_stage(&mut self, root: &FocusHandle, stage: Stage) {
        if let Some(scene) = self.scenes.iter_mut().find(|it| it.root == *root) {
            scene.stage = stage;
        }
        self.left.retain(|it| it.owner.as_ref() != Some(root));
    }
}

/// A scene shows in `window` from now on.
pub(super) fn enter(root: &FocusHandle, window: &Window, cx: &mut App) {
    let records = &mut cx.default_global::<Records>().0;
    let record = records
        .entry(window.window_handle().window_id())
        .or_default();
    if record.scenes.iter().all(|it| it.stage != Stage::Open) {
        record.left.clear();
    }
    let is_drawn = |it: &Scene| it.stage != Stage::Released || it.root.is_rendered(window);
    record.scenes.retain(|it| it.root != *root && is_drawn(it));
    record.scenes.push(Scene {
        root: root.clone(),
        stage: Stage::Open,
    });
}

/// The scene with this `root` is about to take the focus from what has it, if that is not in the
/// scene itself.
pub(super) fn note(root: &FocusHandle, window: &Window, cx: &mut App) {
    let Some(focus) = window.focused(cx) else {
        return;
    };
    let window_id = window.window_handle().window_id();
    let Some(record) = cx.default_global::<Records>().0.get_mut(&window_id) else {
        return;
    };
    let owner = match record.owner(&focus, window) {
        Some(scene) if scene.stage != Stage::Open || scene.root == *root => return,
        Some(scene) => Some(scene.root.clone()),
        // It is new, or what is left of a scene. Then the app has a better place.
        None if !focus.is_rendered(window) && record.left.iter().any(|it| it.owner.is_none()) => {
            return;
        }
        None => None,
    };
    record.left.retain(|it| it.owner != owner);
    record.left.push(Place { owner, focus });
}

/// The scene closes. Whoever had the focus before gets it from the next [`restore`].
pub(super) fn close(root: &FocusHandle, window: WindowId, cx: &mut App) {
    if let Some(record) = cx.default_global::<Records>().0.get_mut(&window) {
        let is_open = |it: &Scene| it.root == *root && it.stage == Stage::Open;
        if record.scenes.iter().any(is_open) {
            record.set_stage(root, Stage::Closed);
        }
    }
}

/// The view of the scene is gone.
pub(super) fn release(root: &FocusHandle, window: WindowId, cx: &mut App) {
    let records = &mut cx.default_global::<Records>().0;
    if let Some(record) = records.get_mut(&window) {
        record.set_stage(root, Stage::Released);
        if record.scenes.iter().all(|it| it.stage == Stage::Released) {
            records.remove(&window);
        }
    }
}

/// Moves the focus out of the scene with this `root`, which has closed, unless the user is
/// elsewhere already.
pub(super) fn restore(root: &FocusHandle, window: &mut Window, cx: &mut App) {
    let window_id = window.window_handle().window_id();
    let Some(mut record) = cx.default_global::<Records>().0.remove(&window_id) else {
        return;
    };
    let has_left = |it: &Scene| it.root == *root && it.stage == Stage::Left;
    if record.scenes.iter().any(has_left) && !root.contains_focused(window, cx) {
        cx.default_global::<Records>().0.insert(window_id, record);
        return;
    }
    record.set_stage(root, Stage::Left);
    let is_elsewhere = (window.focused(cx)).is_some_and(|it| record.stays(&it, window));
    if !is_elsewhere && !record.left.is_empty() {
        let mut places = record.left.iter().rev().map(|it| &it.focus);
        if let Some(place) = places.find(|it| record.stays(it, window)) {
            window.focus(place, cx);
        } else {
            step_out(root, &record, window, cx);
        }
    }
    cx.default_global::<Records>().0.insert(window_id, record);
}

/// Focuses the stop before the scene, which is as near as it gets.
fn step_out(root: &FocusHandle, record: &Record, window: &mut Window, cx: &mut App) {
    window.focus(root, cx);
    let mut first = None;
    loop {
        window.focus_prev(cx);
        let reached = window.focused(cx);
        let is_out = (reached.as_ref()).is_some_and(|it| record.stays(it, window));
        if is_out || reached.is_none() || reached == first {
            return;
        }
        first = first.or(reached);
    }
}
