//! One scene on screen: its state, and what it keeps between frames.

mod app_focus;
mod clock;
mod effects;
mod page_drag;
mod pager_gesture;
mod selection;
mod text_model;
mod window;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use airship_layout::environment::{Environment, Extent};
use airship_layout::model::{AirshipLayout, NodeId, ViewKind};
use airship_layout::report::Resolution;
use airship_layout::scene::{SceneEffect, SceneEvent, SceneState};
use airship_ui::{Scheme, ScrollState, focus_first, keeps_focus, pressing_key};
use gpui::{
    AnyElement, AnyWindowHandle, App, BackgroundExecutor, ClickEvent, Context, FocusHandle,
    Focusable, IntoElement, KeyDownEvent, KeyboardButton, MouseButton, MouseDownEvent, Render,
    Subscription, Task, Window, div,
};

use clock::Clock;
use effects::told;
pub(crate) use page_drag::{PageTurn, SLIDE, Track};
use pager_gesture::PagerPress;
pub(crate) use pager_gesture::{Under, note_front, note_front_button, note_link};
pub(crate) use selection::{BEHIND, BEHIND_OPACITY, PressOn, Texts};

use crate::check::can_display_in;
use crate::draw::{
    Composite, Controls, GridWidths, Hosted, LabelRuns, PagerMotion, RetainedImage, ends_clicks,
    ends_clicks_when_off, is_control, is_native_button,
};
use crate::event::SceneViewEvent;
use crate::host_style::HostStyle;
use crate::paint_order::PaintOrder;
use crate::presentation::{BannerMotion, PressedPlace};
use crate::services::SceneServices;

/// How a scene starts.
#[derive(Debug, Clone)]
pub struct SceneOptions {
    /// Selectors, colours and text direction depend on it. Light or dark stays as it is here
    /// while the scene shows, also if the window changes. A [`HostStyle::scheme`] counts more.
    pub environment: Environment,
    /// Decides the order of shuffled items. Something that stays the same when
    /// this message shows again to this user keeps the order too.
    pub seed: String,
}

impl SceneOptions {
    /// The size and appearance of `window`, in English.
    pub fn new(seed: impl Into<String>, window: &Window) -> Self {
        let environment = Environment {
            window: extent(window.viewport_size()),
            dark_mode: Scheme::from(window.appearance()) == Scheme::Dark,
            ..Environment::default()
        };
        Self {
            environment,
            seed: seed.into(),
        }
    }
}

pub(crate) fn extent(size: gpui::Size<gpui::Pixels>) -> Extent {
    Extent {
        width: f32::from(size.width).into(),
        height: f32::from(size.height).into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Phase {
    /// No frame was drawn yet.
    Waiting,
    Shown {
        since: Instant,
    },
    Leaving {
        since: Instant,
    },
    Closed,
}

/// The Web SDK passes over a click on a button that comes sooner than this after the last one.
const BETWEEN_CLICKS: Duration = Duration::from_millis(100);

/// Draws a layout and runs it. See the crate documentation.
pub struct SceneView {
    pub(crate) state: SceneState,
    pub(crate) services: Rc<dyn SceneServices>,
    /// The answer of the services for the frame that is being drawn.
    pub(crate) host_style: HostStyle,
    pub(crate) phase: Phase,
    /// The window that draws the scene, or did last.
    window: AnyWindowHandle,
    /// An embedded scene can be on a part of the app that does not show.
    is_on_page: bool,
    pub(crate) focus: FocusHandle,
    pub(crate) banner: BannerMotion,
    /// Whether a control keeps the press that is under way from the banner behind it.
    pub(crate) is_press_taken: bool,
    /// The view in front where the left button just went down or came up, and
    /// what it is to a pager. In a browser it is the target of the event.
    pub(crate) front: Option<(NodeId, Under)>,
    pub(crate) pressed_place: PressedPlace,
    /// What `front` was where the press began that the last release ended.
    pressed: Option<(NodeId, Under)>,
    /// Whether a view has kept the click that the last release was from all that it is in.
    is_click_kept: bool,
    /// When each button was clicked last.
    last_clicks: HashMap<NodeId, Instant>,
    /// The press that is under way, for each pager that it is on. The inner one
    /// comes first.
    pager_presses: Vec<PagerPress>,
    /// Starts the holds of the press that is under way.
    hold_due: Option<Task<()>>,

    pub(crate) scrolls: HashMap<NodeId, ScrollState>,
    /// Of the panel itself, for a layout that is higher than it may be.
    pub(crate) panel_scroll: ScrollState,
    pub(crate) composites: HashMap<(NodeId, usize), Composite>,
    pub(crate) images: HashMap<(NodeId, usize), RetainedImage>,
    /// The media that the page waits for.
    pub(crate) held_media: HashSet<NodeId>,
    media_timeouts: HashMap<NodeId, Task<()>>,
    pub(crate) label_runs: LabelRuns,
    pub(crate) texts: Texts,
    pub(crate) controls: Controls,
    pub(crate) hosted: HashMap<NodeId, Hosted>,
    pub(crate) paint_order: Rc<PaintOrder>,
    pub(crate) grid_widths: GridWidths,
    pub(crate) pagers: HashMap<NodeId, PagerMotion>,
    /// The page that takes the focus after this frame.
    pub(crate) page_to_focus: Option<FocusHandle>,
    /// The list items that are still to be drawn in this frame, each with its
    /// place in the list, counted from 0. An item outside of a list has none.
    pub(crate) list_places: HashMap<NodeId, Option<usize>>,
    /// Events that came up while drawing.
    pub(crate) later: Vec<SceneEvent>,

    clock: Clock,
    executor: BackgroundExecutor,
    /// Whether the last frame has a progress bar that moves with the time.
    pub(crate) draws_progress: bool,
    /// Whether the frame has something that takes the keyboard, so that the dialog need not.
    pub(crate) draws_stop: Cell<bool>,
    /// The tab stops that the web does not have. They do not get the first focus.
    pub(crate) later_stops: HashMap<NodeId, FocusHandle>,
    /// Whether the panel can have more in it than it shows, as it is drawn now.
    pub(crate) cuts_panel: bool,
    animation_end: Option<Task<()>>,
    departure: Option<Task<()>>,
    /// Whether the dismissal that is under way also ends the schedule.
    cancels_schedule: bool,
    jobs: HashMap<u64, Task<()>>,
    next_job: u64,
    _window_events: [Subscription; 5],
    _others: [Subscription; 2],
}

impl SceneView {
    /// If the layout cannot be drawn, the view stays empty and says so with
    /// [`SceneViewEvent::NotDisplayable`]. Ask [`can_display_in`] first to know
    /// before a display is counted.
    pub fn new(
        layout: Arc<AirshipLayout>,
        mut options: SceneOptions,
        services: Rc<dyn SceneServices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(scheme) = services.host_style(window, cx).scheme {
            options.environment.dark_mode = scheme == Scheme::Dark;
        }
        let mut phase = Phase::Waiting;
        let can_display = can_display_in(&layout, &options.environment, &options.seed, &*services);
        if let Err(reason) = can_display {
            phase = Phase::Closed;
            Self::defer(window, cx, move |_, _, cx| {
                cx.emit(SceneViewEvent::NotDisplayable(reason));
            });
        }
        let focus = cx.focus_handle();
        let window_events = Self::follow(&focus, window, cx);
        Self {
            state: SceneState::new(layout, options.environment, options.seed),
            services,
            host_style: HostStyle::default(),
            phase,
            window: window.window_handle(),
            is_on_page: true,
            panel_scroll: ScrollState::with_focus(focus.clone()),
            focus,
            banner: BannerMotion::default(),
            is_press_taken: false,
            front: None,
            pressed_place: PressedPlace::new(cx),
            pressed: None,
            is_click_kept: false,
            last_clicks: HashMap::new(),
            pager_presses: Vec::new(),
            hold_due: None,
            scrolls: HashMap::new(),
            composites: HashMap::new(),
            images: HashMap::new(),
            held_media: HashSet::new(),
            media_timeouts: HashMap::new(),
            label_runs: LabelRuns::default(),
            texts: Texts::default(),
            controls: Controls::default(),
            hosted: HashMap::new(),
            paint_order: Rc::default(),
            grid_widths: GridWidths::new(),
            pagers: HashMap::new(),
            page_to_focus: None,
            list_places: HashMap::new(),
            later: Vec::new(),
            clock: Clock::default(),
            executor: cx.background_executor().clone(),
            draws_progress: false,
            draws_stop: Cell::default(),
            later_stops: HashMap::new(),
            cuts_panel: false,
            animation_end: None,
            departure: None,
            cancels_schedule: false,
            jobs: HashMap::new(),
            next_job: 0,
            _window_events: window_events,
            _others: [
                cx.observe_keystrokes(Self::copy_on_key),
                cx.on_release(Self::release_focus),
            ],
        }
    }

    fn follow(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 5] {
        [
            cx.observe_window_bounds(window, |this, window, cx| {
                let environment = this.state.environment().clone();
                this.set_environment(environment, window, cx);
            }),
            cx.observe_window_visibility(window, |this, visibility, window, cx| {
                if !visibility.is_visible() {
                    this.end_presses(window, cx);
                }
                this.sync_clock(window, cx);
            }),
            cx.on_focus_lost(window, Self::keep_focus),
            // Tells more than the loss does, but nothing in a window that is not active.
            cx.on_focus_out(focus, window, |this, event, window, cx| {
                if !this.is_shown() {
                    return;
                }
                if !this.focus.is_rendered(window) {
                    app_focus::restore(&this.focus, window, cx);
                } else if !this.takes_window() {
                    app_focus::strand(&this.focus, event.blurred, window, cx);
                }
            }),
            // Nothing tells of a focus that is lost while the window is not active.
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    app_focus::note(&this.focus, window, cx);
                    return;
                }
                if app_focus::has_lost(&this.focus, window, cx) {
                    app_focus::restore(&this.focus, window, cx);
                }
                app_focus::let_go(&this.focus, window, cx);
            }),
        ]
    }

    /// The app shows an embedded scene in another window than before.
    fn move_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.release_focus(cx);
        self.window = window.window_handle();
        if self.is_shown() {
            app_focus::enter(&self.focus, window, cx);
        }
        self._window_events = Self::follow(&self.focus, window, cx);
    }

    pub fn state(&self) -> &SceneState {
        &self.state
    }

    /// Changes the theme, language, text size or direction while the scene
    /// shows. The size of the window is followed without this.
    pub fn set_environment(
        &mut self,
        mut environment: Environment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        environment.window = extent(window.viewport_size());
        environment.frame = environment.frame.or(self.state.environment().frame);
        if *self.state.environment() != environment {
            self.apply(SceneEvent::EnvironmentChanged(environment), window, cx);
        }
    }

    /// Closes the scene as if it closed itself: with its exit animation, its
    /// reports and [`SceneViewEvent::Dismissed`].
    pub fn dismiss(&mut self, resolution: Resolution, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(SceneEvent::DismissRequested(resolution), window, cx);
    }

    /// Tells an embedded scene whether the part of the app around it shows. Its
    /// clock stops while it does not.
    pub fn set_on_page(&mut self, is_on_page: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !is_on_page {
            self.end_presses(window, cx);
        }
        self.is_on_page = is_on_page;
        self.sync_clock(window, cx);
    }

    /// Ends the scene without its exit animation, because its window closed or
    /// the app quits. Returns what a subscriber would have heard until then, the
    /// last reports and [`SceneViewEvent::Dismissed`], and emits nothing. A
    /// scene that has closed itself returns nothing.
    pub fn end(&mut self, cx: &mut Context<Self>) -> Vec<SceneViewEvent> {
        if self.phase == Phase::Closed {
            return Vec::new();
        }
        let mut effects = self.catch_up(cx.background_executor().now());
        for event in std::mem::take(&mut self.later) {
            effects.extend(self.state.apply(event));
        }
        effects.extend(self.state.apply(SceneEvent::Gone));
        self.phase = Phase::Closed;
        app_focus::close(&self.focus, self.window.window_id(), cx);
        self.clock = Clock::default();
        self.departure = None;
        cx.notify();
        let mut events = Vec::new();
        for effect in effects {
            if let SceneEffect::Dismiss { cancel } = effect {
                self.cancels_schedule = cancel;
            }
            events.extend(told(effect));
        }
        events.push(SceneViewEvent::Dismissed {
            cancel: self.cancels_schedule,
        });
        events
    }

    /// Stops the clock of an embedded scene that the app keeps without a window. Call
    /// [`set_on_page`](Self::set_on_page) when another window shows it.
    pub fn window_closed(&mut self) {
        self.is_on_page = false;
        let untold = self.clock.stop(self.executor.now());
        // What follows from the time shows with the next frame.
        self.later.push(SceneEvent::Tick(untold));
        let ends = self.drop_presses();
        self.later.extend(ends);
    }

    pub(crate) fn take_press(&mut self, _: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_press_taken = true;
        self.note_press(PressOn::Control);
    }

    /// A press on a view that does something when it is tapped. Its text can be selected.
    pub(crate) fn take_tap(&mut self, _: &MouseDownEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_press_taken = true;
    }

    /// A click on `node` or on something in it, which hears of it first. With `keeps` it is over
    /// for all around `node`.
    pub(crate) fn click(
        &mut self,
        node: NodeId,
        event: &ClickEvent,
        keeps: bool,
        effect: SceneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.takes_click(node, event, keeps) {
            self.apply(effect, window, cx);
        }
    }

    /// Whether `event` is a click on `node`, and not only on something in it that keeps it.
    pub(crate) fn takes_click(&mut self, node: NodeId, event: &ClickEvent, keeps: bool) -> bool {
        if let ClickEvent::Mouse(click) = event {
            // GPUI also ends the press at the release of another button.
            let is_left = click.up.button == MouseButton::Left;
            if !is_left || self.is_click_kept || self.is_kept_inside(node) {
                return false;
            }
            // The click of a screen reader comes without a release.
            let front = self.front.filter(|_| click.up.click_count > 0);
            if self.is_on_turning_pages(front.map_or(node, |(front, _)| front)) {
                return false;
            }
            self.is_click_kept = keeps;
        }
        true
    }

    /// Whether clicks on `node` are lost, because the pages of a pager that it is on are still on
    /// their way. Keys and presses do what they always do.
    pub(crate) fn is_on_turning_pages(&self, node: NodeId) -> bool {
        let now = self.executor.now();
        let mut around = self.state.with_parents(node);
        around.any(|view| (self.pagers.get(&view.id)).is_some_and(|it| it.turn.drops_clicks(now)))
    }

    /// A click on `node`, which is tappable. A button leaves one that comes too soon to what it is
    /// in.
    pub(crate) fn tap(
        &mut self,
        node: NodeId,
        event: &ClickEvent,
        keeps: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let ClickEvent::Keyboard(click) = event {
            self.tap_by_key(node, click.button, window, cx);
        } else if self.takes_click(node, event, keeps) {
            if self.is_too_soon(node) {
                self.is_click_kept = false;
            } else {
                self.apply(SceneEvent::Tapped(node), window, cx);
            }
        }
    }

    /// Taps `node` with a key that went down on it or on a link in it, and what it is in as far as
    /// `node` leaves the key as it leaves a click: a button does while it is off, or for a click
    /// that comes too soon.
    pub(crate) fn tap_by_key(
        &mut self,
        node: NodeId,
        key: KeyboardButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut around = self.state.with_parents(node).peekable();
        // In the Web SDK a container takes only enter from what is in it, but any click of a button
        // of the browser.
        let is_for_containers =
            key == KeyboardButton::Enter || around.peek().is_some_and(|it| is_native_button(it));
        let takers = around.filter(|view| {
            let is_container = matches!(view.kind, ViewKind::Container(..));
            self.state.is_tappable(view.id) && (is_for_containers || !is_container)
        });
        let takers: Vec<_> = takers.cloned().collect();
        for view in takers {
            if self.is_too_soon(view.id) {
                continue;
            }
            self.apply(SceneEvent::Tapped(view.id), window, cx);
            if is_control(&view) {
                break;
            }
        }
    }

    /// Taps `node`, which is no control, when a key repeats that is held on something in it. The
    /// controls of the Web SDK stop the first press of a key on its way out, but not the repeats.
    pub(crate) fn tap_by_repeat(
        &mut self,
        node: NodeId,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held
            && pressing_key(&event.keystroke).is_some()
            && self.state.is_tappable(node)
            && !self.controls.have_focus(window, cx)
        {
            self.apply(SceneEvent::Tapped(node), window, cx);
        }
    }

    /// Whether a button passes over the click that it gets now. It counts for the next one.
    fn is_too_soon(&mut self, node: NodeId) -> bool {
        let view = self.state.view(node);
        if !view.is_some_and(|it| matches!(it.kind, ViewKind::Button(_))) {
            return false;
        }
        let now = self.executor.now();
        let last = self.last_clicks.insert(node, now);
        last.is_some_and(|last| now.duration_since(last) < BETWEEN_CLICKS)
    }

    /// Whether the press and the release were both on the same view in `node` that keeps clicks
    /// although it does nothing with them. Each number of a score is a view for itself.
    fn is_kept_inside(&self, node: NodeId) -> bool {
        let keepers = |(front, under): (NodeId, Under)| {
            let inside = self.state.with_parents(front);
            let inside = inside.take_while(move |view| view.id != node);
            let keeps = inside.filter(move |view| {
                ends_clicks(view)
                    || !self.state.is_enabled(view.id) && ends_clicks_when_off(view, under)
            });
            keeps.map(move |view| {
                let number = matches!(view.kind, ViewKind::Score(_)).then_some(under);
                (view.id, number)
            })
        };
        let (Some(pressed), Some(released)) = (self.pressed, self.front) else {
            return false;
        };
        keepers(pressed).any(|keeper| keepers(released).any(|it| it == keeper))
    }

    /// Applies the event after the next frame.
    pub(crate) fn apply_soon(&mut self, event: SceneEvent, cx: &mut Context<Self>) {
        self.later.push(event);
        cx.notify();
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Shown {
            since: cx.background_executor().now(),
        };
        app_focus::enter(&self.focus, window, cx);
        self.meet_text_model(window, cx);
        let takes_focus = self.takes_window();
        if takes_focus {
            app_focus::take(&self.focus, window, cx);
        }
        Self::defer(window, cx, move |this, window, cx| {
            cx.emit(SceneViewEvent::Displayed);
            this.apply(SceneEvent::Displayed, window, cx);
            this.sync_clock(window, cx);
            if takes_focus && this.is_shown() && !this.focus.contains_focused(window, cx) {
                let comes_later = |it: &_| this.later_stops.values().any(|later| later == it);
                focus_first(&this.focus, comes_later, window, cx);
            }
        });
    }

    fn is_shown(&self) -> bool {
        matches!(self.phase, Phase::Shown { .. })
    }

    /// As in the Web SDK, a page takes the focus from whatever has it, except from an open modal.
    /// It leaves it to a notification too, which on the web is no part of the page.
    fn focus_page(&mut self, page: &FocusHandle, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_shown() {
            return;
        }
        let focused = window.focused(cx).filter(|it| it.is_rendered(window));
        if focused.is_some_and(|it| !self.focus.contains(&it, window)) && keeps_focus(window) {
            return;
        }
        app_focus::take(&self.focus, window, cx);
        window.focus(page, cx);
    }

    fn leave(&mut self, cancel: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Leaving {
            since: cx.background_executor().now(),
        };
        self.cancels_schedule = cancel;
        self.sync_clock(window, cx);
        self.jobs.clear();
        self.media_timeouts.clear();
        app_focus::close(&self.focus, self.window.window_id(), cx);
        self.restore_focus(window, cx);
        let duration = if cx.reduce_motion() || !window.is_visible() {
            Duration::ZERO
        } else {
            self.state.exit_duration()
        };
        if duration.is_zero() {
            self.close(cx);
            return;
        }
        self.departure = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            this.update(cx, |this, cx| this.close(cx)).ok();
        }));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        for event in self.end(cx) {
            cx.emit(event);
        }
    }

    /// Takes focus back when the focused control inside the scene disappears.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_shown() {
            return;
        }
        if !self.focus.is_rendered(window) {
            // The app keeps the scene, but draws it no more.
            if app_focus::has_lost(&self.focus, window, cx) {
                app_focus::restore(&self.focus, window, cx);
            }
            return;
        }
        let target = window.focus_lost_restore_target(cx);
        let target = target.filter(|target| self.focus.contains(target, window));
        if !self.takes_window() {
            app_focus::forget_stranded(&self.focus, window, cx);
            // In a window that is not active nothing else tells of it.
            if let Some(view) = window.focused(cx).filter(|_| target.is_some()) {
                app_focus::strand(&self.focus, view.downgrade(), window, cx);
            }
            return;
        }
        window.focus(&target.unwrap_or_else(|| self.focus.clone()), cx);
    }

    /// The scene has closed, so the focus goes back to where it was before.
    fn restore_focus(&self, window: &mut Window, cx: &mut App) {
        let is_due = self.takes_window()
            || self.focus.contains_focused(window, cx)
            || app_focus::has_lost(&self.focus, window, cx)
            || app_focus::is_stranded(&self.focus, window, cx);
        if is_due {
            app_focus::restore(&self.focus, window, cx);
        }
    }

    fn release_focus(&mut self, cx: &mut App) {
        let window_id = self.window.window_id();
        app_focus::close(&self.focus, window_id, cx);
        // A scene that has closed did it then, unless the user went back into it.
        let is_due = self.is_shown() || self.takes_window();
        let restore = |_, window: &mut Window, cx: &mut App| {
            if is_due || self.focus.contains_focused(window, cx) {
                self.restore_focus(window, cx);
            }
        };
        // Fails if the window is gone too.
        self.window.update(cx, restore).ok();
        app_focus::release(&self.focus, window_id, cx);
    }
}

impl Focusable for SceneView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SceneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.paint_order.clear();
        if self.window != window.window_handle() {
            self.move_to(window, cx);
        }
        if self.phase == Phase::Closed {
            self.texts = Texts::default();
            return div().into_any_element();
        }
        if self.phase == Phase::Waiting {
            self.show(window, cx);
        } else if self.is_shown() {
            app_focus::come_back(&self.focus, window, cx);
        }
        self.draws_progress = false;
        self.draws_stop.set(false);
        self.host_style = self.services.host_style(window, cx);
        let scene: AnyElement = self.present(window, cx);
        self.pagers.values_mut().for_each(PagerMotion::end_frame);
        self.keep_texts(cx);
        self.plan_tick(cx);
        if let Some(page) = self.page_to_focus.take() {
            Self::defer(window, cx, move |this, window, cx| {
                this.focus_page(&page, window, cx);
            });
        }
        let later = std::mem::take(&mut self.later);
        if !later.is_empty() {
            Self::defer(window, cx, move |this, window, cx| {
                for event in later {
                    this.apply(event, window, cx);
                }
            });
        }
        scene
    }
}
