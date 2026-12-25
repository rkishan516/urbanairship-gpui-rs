use airship::DisplayOutcome;
use airship_preference_view::PreferenceCenterView;
use airship_scene_view::{SceneView, SceneViewEvent};
use airship_ui::{
    Button, Modal, Scheme, Toast, ToastEdge, ToastEvent, ToastOptions, track_presses,
};
use futures::channel::oneshot;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div, prelude::*, px, relative, rgb,
};

use crate::{
    lifecycle,
    preferences::preference_center,
    presence::{Presence, Present, presence_marker},
    scene::{self, ShownMessage},
    sdk::Sdk,
    stage::{self, Display},
};

const NOTICE_TIME: std::time::Duration = std::time::Duration::from_secs(4);

/// Where in-app messages, in-app notifications and preference centers appear in a window.
///
/// Render it anywhere in the window's root view. It takes no room itself and draws over
/// everything else. Of several windows that draw a layer, the one that was active last is used.
/// When a window closes, a message that the user has seen counts as closed, and others move on
/// to the next window.
///
/// A layer that the app keeps but does not draw gets no messages. One that is open in it stands
/// still until the app draws the layer again, and the next message waits for it to close.
///
/// The layer tells the SDK at once when its window becomes active, and with that the app comes
/// to the foreground. For a window without a layer the SDK finds out within a second.
///
/// It shows nothing before [`init`](crate::init) succeeded, and may be there already.
pub struct AirshipLayer {
    scenes: Vec<Scene>,
    preference_center: Option<OpenPreferenceCenter>,
    notice: Option<(Entity<Toast>, Subscription)>,
    presence: Presence,
    window_active: Option<Subscription>,
    _released: Subscription,
}

struct Scene {
    display: Display,
    view: Entity<SceneView>,
    is_displayed: bool,
    _events: Subscription,
}

struct OpenPreferenceCenter {
    view: Entity<PreferenceCenterView>,
    focus: FocusHandle,
    /// The messages that were open before it, one of which may have opened it.
    covers: Vec<u64>,
}

impl Scene {
    /// Only the end of the exit animation tells whether the message may come again. Its timer
    /// does not need the window.
    fn answer_when_gone(self, cx: &mut App) {
        let Self { display, view, .. } = self;
        let (gone, is_gone) = oneshot::channel();
        let mut gone = Some(gone);
        let events = cx.subscribe(&view, move |_, event, _| {
            if let Some(outcome) = scene::outcome(event)
                && let Some(gone) = gone.take()
            {
                let _ = gone.send(outcome);
            }
        });
        cx.spawn(async move |_| {
            if let Ok(outcome) = is_gone.await {
                let _ = display.done.send(outcome);
            }
            drop((view, events));
        })
        .detach();
    }
}

impl AirshipLayer {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let layer = cx.entity_id();
        let mut this = Self {
            scenes: Vec::new(),
            preference_center: None,
            notice: None,
            presence: Presence::default(),
            window_active: None,
            _released: cx.on_release(move |this, cx| {
                this.close_scenes(cx);
                stage::leave(layer, cx);
            }),
        };
        this.enter_stage(window, cx);
        this
    }

    fn enter_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let layer = cx.entity_id();
        stage::enter(window.window_handle(), cx.weak_entity(), cx);
        if window.is_window_active() {
            stage::raise(layer, cx);
        }
        if self.presence.is_on_page() {
            stage::set_on_page(layer, true, cx);
        }
        cx.defer(lifecycle::check);
        let activated = cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                stage::raise(cx.entity_id(), cx);
            }
            lifecycle::check(cx);
        });
        self.window_active = Some(activated);
    }

    pub(crate) fn show(&mut self, display: Display, window: &mut Window, cx: &mut Context<Self>) {
        let message = ShownMessage {
            details: display.message.details.clone(),
            session: display.session.clone(),
        };
        let view = scene::open(display.layout.clone(), message, window, cx);
        let id = display.id;
        let events = cx.subscribe(&view, move |this, _, event, cx| this.follow(id, event, cx));
        self.scenes.push(Scene {
            display,
            view,
            is_displayed: false,
            _events: events,
        });
        cx.notify();
    }

    fn follow(&mut self, id: u64, event: &SceneViewEvent, cx: &mut Context<Self>) {
        let Some(scene) = self.scenes.iter_mut().find(|it| it.display.id == id) else {
            return;
        };
        scene::pass_on(event, &scene.display.session);
        if matches!(event, SceneViewEvent::Displayed) {
            scene.is_displayed = true;
        } else if let Some(outcome) = scene::outcome(event)
            && let Some(scene) = self.take(id, cx)
        {
            let _ = scene.display.done.send(outcome);
        }
    }

    fn take(&mut self, id: u64, cx: &mut Context<Self>) -> Option<Scene> {
        let index = self.scenes.iter().position(|it| it.display.id == id)?;
        cx.notify();
        Some(self.scenes.remove(index))
    }

    /// The SDK wants the message off the screen.
    pub(crate) fn withdraw(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(scene) = self.take(id, cx).filter(|scene| scene.is_displayed) {
            scene::report_closed(&scene.view, &scene.display.session, cx);
        }
    }

    /// The window is gone, or about to be.
    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        self.close_scenes(cx);
        self.preference_center = None;
        self.notice = None;
        cx.notify();
    }

    fn close_scenes(&mut self, cx: &mut App) {
        self.hand_back_unseen(cx);
        for scene in self.scenes.drain(..) {
            if scene::is_leaving(&scene.view, cx) && !stage::is_closed(cx) {
                scene.answer_when_gone(cx);
                continue;
            }
            scene::report_closed(&scene.view, &scene.display.session, cx);
            let _ = scene.display.done.send(DisplayOutcome::Finished);
        }
    }

    /// For the next layer that is drawn.
    fn hand_back_unseen(&mut self, cx: &mut App) {
        let unseen = self.scenes.extract_if(.., |scene| !scene.is_displayed);
        stage::present_again(unseen.map(|scene| scene.display).collect(), cx);
    }

    pub(crate) fn open_preference_center(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = preference_center(id, window, cx);
        let focus = view.focus_handle(cx);
        self.preference_center = Some(OpenPreferenceCenter {
            view,
            focus,
            covers: self.scenes.iter().map(|scene| scene.display.id).collect(),
        });
        cx.notify();
    }

    /// Shows a short text for a moment.
    pub(crate) fn say(&mut self, text: SharedString, cx: &mut Context<Self>) {
        let options = ToastOptions {
            edge: ToastEdge::Bottom,
            duration: Some(NOTICE_TIME),
            above_modals: true,
            ..ToastOptions::default()
        };
        let toast = cx.new(|cx| {
            let notice = cx.new(|_| Notice(text));
            Toast::new(notice, options, cx)
        });
        let gone = cx.subscribe(&toast, |this, _, ToastEvent::Dismissed(_), cx| {
            this.notice = None;
            cx.notify();
        });
        self.notice = Some((toast, gone));
        cx.notify();
    }

    fn draw_preference_center(
        &self,
        open: &OpenPreferenceCenter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hooks = &cx.global::<Sdk>().hooks;
        let theme = &hooks.preference_center_theme;
        let scheme = theme.scheme.unwrap_or(Scheme::from(window.appearance()));
        let colors = scheme.pick(&theme.light, &theme.dark);
        let close = Button::new("close-preferences")
            .debug_selector(|| "airship-preferences-close".into())
            .aria_label(hooks.words.close.clone())
            .size_8()
            .rounded_full()
            .text_color(colors.secondary_text)
            .text_lg()
            .hover({
                let hovered = colors.divider;
                move |style| style.bg(hovered)
            })
            .on_click(cx.listener(|this, _, _, cx| this.close_preference_center(cx)))
            .child("\u{2715}");
        let panel = div()
            .flex()
            .flex_col()
            .w(relative(0.92))
            .max_w(px(640.))
            .h(relative(0.88))
            .max_h(px(820.))
            .rounded_xl()
            .overflow_hidden()
            .shadow_lg()
            .bg(colors.background)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .pt_2()
                    .px_2()
                    .child(close),
            )
            .child(div().flex_1().min_h_0().child(open.view.clone()));
        Modal::new("airship-preferences")
            .label(hooks.words.preferences.clone())
            .initial_focus(&open.focus)
            .on_dismiss({
                let layer = cx.weak_entity();
                move |_, _, cx| {
                    let closed = layer.update(cx, |this, cx| this.close_preference_center(cx));
                    closed.ok();
                }
            })
            .child(panel)
    }

    fn close_preference_center(&mut self, cx: &mut Context<Self>) {
        self.preference_center = None;
        cx.notify();
    }
}

impl Present for AirshipLayer {
    fn presence(&mut self) -> &mut Presence {
        &mut self.presence
    }

    fn presence_changed(&mut self, is_on_page: bool, window: &mut Window, cx: &mut Context<Self>) {
        for scene in &self.scenes {
            scene
                .view
                .update(cx, |view, cx| view.set_on_page(is_on_page, window, cx));
        }
        stage::set_on_page(cx.entity_id(), is_on_page, cx);
        if !is_on_page {
            self.hand_back_unseen(cx);
        }
    }

    /// The stage hears of it too, and takes everything from the layer.
    fn window_closed(&mut self, _: &mut Context<Self>) {}
}

impl Render for AirshipLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if stage::is_missing(cx.entity_id(), cx) {
            cx.defer_in(window, Self::enter_stage);
        }
        let open = self.preference_center.as_ref();
        let (below, above): (Vec<_>, Vec<_>) = self
            .scenes
            .iter()
            .partition(|scene| open.is_some_and(|it| it.covers.contains(&scene.display.id)));
        let preference_center = open.map(|open| {
            self.draw_preference_center(open, window, cx)
                .into_any_element()
        });
        let cards =
            stage::is_front(cx.entity_id(), cx).then(|| cx.global::<Sdk>().notifier.cards.clone());
        div()
            .absolute()
            .child(presence_marker(cx))
            .child(track_presses())
            .children(below.into_iter().map(|scene| scene.view.clone()))
            .children(preference_center)
            .children(above.into_iter().map(|scene| scene.view.clone()))
            .children(cards)
            .children(self.notice.as_ref().map(|(toast, _)| toast.clone()))
    }
}

struct Notice(SharedString);

impl Render for Notice {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "airship-notice".into())
            .px_4()
            .py_2()
            .rounded_lg()
            .shadow_md()
            .bg(rgb(0x1f2937))
            .text_color(rgb(0xffffff))
            .text_sm()
            .child(gpui::text!(self.0.clone()))
    }
}
