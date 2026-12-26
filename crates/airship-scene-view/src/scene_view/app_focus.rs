//! What had the focus of a window before its scenes took it.
//!
//! There is one record for all scenes of a window, because they take the focus from each other and
//! close in any order.

use std::collections::HashMap;

use gpui::{App, FocusHandle, Global, WeakFocusHandle, Window, WindowId};

#[derive(Default)]
struct Records(HashMap<WindowId, Record>);

impl Global for Records {}

/// Each scene knows where the focus came from when it took it. A scene that closes, or that takes
/// the focus again, passes that on to the scenes that have it from this one, so the places lead
/// from one scene to the next and in the end to the app.
#[derive(Default)]
struct Record {
    scenes: Vec<Scene>,
    /// The root of the scene that was the last one to take the focus, or to have it when the
    /// window was left.
    last: Option<FocusHandle>,
    /// What had the focus in that scene when the window was left. A button that is not drawn any
    /// more would drop its handle, which looks as if the app had taken the focus away.
    held: Option<FocusHandle>,
    stranded: Option<Stranded>,
}

/// The view that had the focus went out of a scene that still shows, and nothing has had the focus
/// since.
struct Stranded {
    root: FocusHandle,
    view: WeakFocusHandle,
}

struct Scene {
    root: FocusHandle,
    stage: Stage,
    /// `None` if nothing had the focus.
    came_from: Option<Place>,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Open,
    /// It gives the focus away and gets none, but can still be drawn.
    Closed,
    /// It has given the focus back, which it does once.
    Left,
    /// Its view is gone as well. The last frame can still have it.
    Released,
}

#[derive(Clone)]
struct Place {
    /// The root of an open scene, or `None` for the app.
    owner: Option<FocusHandle>,
    focus: FocusHandle,
}

impl Record {
    fn scene(&self, root: &FocusHandle) -> Option<&Scene> {
        self.scenes.iter().find(|it| it.root == *root)
    }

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
        if stage != Stage::Open {
            self.pass_on(root);
        }
    }

    /// Who has the focus from this scene has it from where the scene has it from.
    fn pass_on(&mut self, root: &FocusHandle) {
        let before = self.scene(root).and_then(|it| it.came_from.clone());
        for scene in &mut self.scenes {
            let owner = scene.came_from.as_ref().and_then(|it| it.owner.as_ref());
            if owner == Some(root) {
                scene.came_from.clone_from(&before);
            }
        }
    }

    /// Remembers where the focus is now for the scene with this `root`.
    fn remember(&mut self, root: &FocusHandle, window: &Window, cx: &App) {
        let focus = window.focused(cx);
        let is_drawn = focus.as_ref().is_some_and(|it| it.is_rendered(window));
        // What is not drawn was on the last page of a scene, or is new in the app.
        let owner = match &focus {
            Some(focus) if is_drawn => self.owner(focus, window),
            Some(_) => self.last.as_ref().and_then(|it| self.scene(it)),
            // The same, or the user has left the place.
            None => self
                .scene(root)
                .filter(|_| self.last.as_ref() == Some(root)),
        };
        let owner = owner.map(|it| it.root.clone());
        if owner.as_ref() == Some(root) {
            return;
        }
        if owner.is_some() {
            self.pass_on(root);
        }
        let came_from = match owner.as_ref().and_then(|it| self.scene(it)) {
            Some(scene) if scene.stage != Stage::Open => scene.came_from.clone(),
            _ => focus.map(|focus| Place { owner, focus }),
        };
        if let Some(scene) = self.scenes.iter_mut().find(|it| it.root == *root) {
            scene.came_from = came_from;
        }
    }

    /// Where the focus was before the scene with this `root` took it, as far as that is still
    /// there. Otherwise tells whether there was such a place.
    fn way_back(&self, root: &FocusHandle, window: &Window) -> Result<FocusHandle, bool> {
        let mut root = root;
        for _ in &self.scenes {
            let Some(place) = self.scene(root).and_then(|it| it.came_from.as_ref()) else {
                return Err(false);
            };
            if self.stays(&place.focus, window) {
                return Ok(place.focus.clone());
            }
            let Some(owner) = &place.owner else {
                break;
            };
            root = owner;
        }
        Err(true)
    }
}

/// A scene shows in `window` from now on.
pub(super) fn enter(root: &FocusHandle, window: &Window, cx: &mut App) {
    with_record(window, cx, |record, cx| {
        let is_drawn = |it: &Scene| it.stage != Stage::Released || it.root.is_rendered(window);
        record.scenes.retain(|it| it.root != *root && is_drawn(it));
        record.scenes.push(Scene {
            root: root.clone(),
            stage: Stage::Open,
            came_from: None,
        });
        record.remember(root, window, cx);
    });
}

/// The app draws the open scene with this `root`. If it did not do so for a while, the scene has
/// given the focus back, and enters anew.
pub(super) fn come_back(root: &FocusHandle, window: &Window, cx: &mut App) {
    let window_id = window.window_handle().window_id();
    let records = &mut cx.default_global::<Records>().0;
    if let Some(record) = records.get_mut(&window_id)
        && (record.scene(root)).is_some_and(|it| it.stage == Stage::Left)
    {
        record.last.take_if(|it| it == root);
        enter(root, window, cx);
    }
}

/// The scene with this `root` is about to take the focus from what has it.
pub(super) fn take(root: &FocusHandle, window: &Window, cx: &mut App) {
    with_record(window, cx, |record, cx| {
        record.remember(root, window, cx);
        record.last = Some(root.clone());
    });
}

/// The user leaves the window, and the scene with this `root` may have the focus.
pub(super) fn note(root: &FocusHandle, window: &Window, cx: &mut App) {
    if root.contains_focused(window, cx) {
        with_record(window, cx, |record, cx| {
            record.last = Some(root.clone());
            record.held = window.focused(cx);
        });
    }
}

/// The user is back in the window, and the scene with this `root` has given the focus back if it
/// had to.
pub(super) fn let_go(root: &FocusHandle, window: &Window, cx: &mut App) {
    with_record(window, cx, |record, _| {
        if record.last.as_ref() == Some(root) {
            record.held = None;
        }
    });
}

fn with_record(window: &Window, cx: &mut App, change: impl FnOnce(&mut Record, &mut App)) {
    let window_id = window.window_handle().window_id();
    let records = &mut cx.default_global::<Records>().0;
    let mut record = records.remove(&window_id).unwrap_or_default();
    change(&mut record, cx);
    cx.default_global::<Records>().0.insert(window_id, record);
}

/// Whether the scene with this `root` had the focus, and it went to nothing else before the last
/// frame came without it. While that frame still has the scene, a focus that is not drawn is on
/// something new in the app.
pub(super) fn has_lost(root: &FocusHandle, window: &Window, cx: &App) -> bool {
    let window_id = window.window_handle().window_id();
    let records = cx.try_global::<Records>();
    let record = records.and_then(|it| it.0.get(&window_id));
    let focus = window.focused(cx);
    !root.is_rendered(window)
        && record.is_some_and(|it| it.last.as_ref() == Some(root))
        && focus.is_some_and(|it| !it.is_rendered(window))
}

/// The focus has left the scene with this `root`, which had it on `view`. If that is not drawn any
/// more and nothing else has the focus, it is still for the scene to give back.
pub(super) fn strand(root: &FocusHandle, view: WeakFocusHandle, window: &Window, cx: &mut App) {
    let is_drawn = (view.upgrade()).is_some_and(|it| it.is_rendered(window));
    if !is_drawn && is_nowhere_since(&view, window, cx) {
        let root = root.clone();
        with_record(window, cx, |record, _| {
            record.stranded = Some(Stranded { root, view });
        });
    }
}

/// The focus is lost once more, so it was somewhere since the scene with this `root` stranded.
pub(super) fn forget_stranded(root: &FocusHandle, window: &Window, cx: &mut App) {
    with_record(window, cx, |record, _| {
        record.stranded.take_if(|it| it.root == *root);
    });
}

/// Whether the focus of the scene with this `root` went with its view, and is nowhere since.
pub(super) fn is_stranded(root: &FocusHandle, window: &Window, cx: &App) -> bool {
    let window_id = window.window_handle().window_id();
    let records = cx.try_global::<Records>();
    let stranded = records.and_then(|it| it.0.get(&window_id)?.stranded.as_ref());
    stranded.is_some_and(|it| it.root == *root && is_nowhere_since(&it.view, window, cx))
}

/// A focus that is not drawn and not on `view` is on something new in the app.
fn is_nowhere_since(view: &WeakFocusHandle, window: &Window, cx: &App) -> bool {
    (window.focused(cx)).is_none_or(|it| *view == it && !it.is_rendered(window))
}

/// The scene closes. Whoever had the focus before gets it from the next [`restore`].
pub(super) fn close(root: &FocusHandle, window: WindowId, cx: &mut App) {
    if let Some(record) = cx.default_global::<Records>().0.get_mut(&window)
        && (record.scene(root)).is_some_and(|it| it.stage == Stage::Open)
    {
        record.set_stage(root, Stage::Closed);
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
    let has_focus = root.contains_focused(window, cx);
    let window_id = window.window_handle().window_id();
    let Some(mut record) = cx.default_global::<Records>().0.remove(&window_id) else {
        return;
    };
    let has_left = (record.scene(root)).is_none_or(|it| it.stage == Stage::Left);
    if !has_left || has_focus {
        record.set_stage(root, Stage::Left);
        let is_elsewhere = (window.focused(cx)).is_some_and(|it| record.stays(&it, window));
        if !is_elsewhere {
            match record.way_back(root, window) {
                Ok(place) => window.focus(&place, cx),
                Err(true) => step_out(root, &record, window, cx),
                Err(false) => {}
            }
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
