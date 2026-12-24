use std::{sync::Arc, time::Duration};

use airship_core::Error;
use airship_ui::{
    Button, FocusScope, RemoteImage, Toast, ToastAlign, ToastEdge, ToastEvent, ToastOptions,
};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Hsla,
    InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Task, WeakEntity, WeakFocusHandle, Window, canvas, div,
    point, prelude::FluentBuilder, px, text,
};

use crate::{
    Environment, OptInServices, OptInStatus, PromptString, PromptText, Theme, Timing,
    i18n::{Strings, Translations},
    timing::{Schedule, Step},
};

const TWO_WEEKS: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// What a prompt looks like and when it asks.
#[derive(Clone, Debug, PartialEq)]
pub struct PromptOptions {
    pub kind: PromptKind,
    /// Where in the window the prompt sits.
    pub edge: ToastEdge,
    pub align: ToastAlign,
    pub timing: Timing,
    pub text: Translations<PromptText>,
    /// The address of an image in an alert.
    pub logo: Option<SharedString>,
    pub theme: Theme,
    /// Asks as soon as the prompt is created, not first when [`OptInPrompt::prompt`] is called.
    pub automatic: bool,
}

/// The user is asked once per kind until the ask-again delay has passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    /// A box with a title, a message and two buttons.
    Alert,
    /// A round button. Clicking it accepts.
    Bell,
}

impl PromptKind {
    fn id(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::Bell => "bell",
        }
    }
}

impl PromptOptions {
    /// A box at the top of the window that asks again after two weeks.
    pub fn alert() -> Self {
        Self {
            kind: PromptKind::Alert,
            edge: ToastEdge::Top,
            align: ToastAlign::Center,
            timing: Timing {
                ask_again_after: TWO_WEEKS,
                ..Timing::default()
            },
            text: Translations::new("en", PromptText::default()).with("fr", PromptText::default()),
            logo: None,
            theme: Theme::default(),
            automatic: false,
        }
    }

    /// A bell in the bottom left corner that asks again after two weeks.
    pub fn bell() -> Self {
        Self {
            kind: PromptKind::Bell,
            edge: ToastEdge::Bottom,
            align: ToastAlign::Start,
            ..Self::alert()
        }
    }
}

/// Why a prompt did not ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suppression {
    OptedIn,
    /// Notifications are denied, unsupported or switched off.
    Unavailable,
    AskedRecently,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PromptEvent {
    Shown,
    /// The prompt left the screen, whether the user answered or not.
    Hidden,
    Accepted,
    Denied,
    OptedIn,
    /// The user wanted to opt in, but that failed.
    Failed(Error),
    Suppressed(Suppression),
}

/// Asks the user to turn on push notifications.
///
/// Render it anywhere in the window. It draws nothing until it asks. If the system lets the
/// app notify already, it opts in without asking.
pub struct OptInPrompt {
    options: PromptOptions,
    services: Arc<dyn OptInServices>,
    environment: Environment,
    strings: Strings<PromptString>,
    logo: Option<Entity<RemoteImage>>,
    schedule: Schedule,
    /// Waiting for the status of the user.
    check: Option<Task<()>>,
    timer: Option<Task<()>>,
    opt_in: Option<Task<()>>,
    toast: Option<Entity<Toast>>,
    is_shown: bool,
}

impl EventEmitter<PromptEvent> for OptInPrompt {}

impl OptInPrompt {
    pub fn new(
        options: PromptOptions,
        services: Arc<dyn OptInServices>,
        environment: Environment,
        cx: &mut Context<Self>,
    ) -> Self {
        let (language, text) = options.text.pick(&environment.locale);
        let strings = Strings::new(language, text.own.clone());
        let logo = options.logo.clone().map(|url| {
            cx.new(|cx| {
                let mut logo = RemoteImage::new(url, environment.images.clone(), cx);
                logo.set_style(|style| style.size(px(48.)).flex_none(), cx);
                logo
            })
        });
        let mut prompt = Self {
            strings,
            logo,
            schedule: Schedule::new(options.timing),
            options,
            services,
            environment,
            check: None,
            timer: None,
            opt_in: None,
            toast: None,
            is_shown: false,
        };
        if prompt.options.automatic {
            prompt.prompt(cx);
        }
        prompt
    }

    /// Asks the user after the appear delay, unless there is no point or it is too soon. The
    /// outcome comes as [`PromptEvent`]s. Does nothing while this prompt is on its way or
    /// shown.
    pub fn prompt(&mut self, cx: &mut Context<Self>) {
        let is_waiting = self.schedule.is_waiting();
        if self.check.is_some() || self.opt_in.is_some() || is_waiting || self.is_shown {
            return;
        }
        let services = self.services.clone();
        self.check = Some(cx.spawn(async move |prompt, cx| {
            let status = services.status().await;
            prompt
                .update(cx, |prompt, cx| {
                    prompt.check = None;
                    prompt.proceed(status, cx);
                })
                .ok();
        }));
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    /// Hides the prompt and opts the user in, as if they had clicked the button.
    pub fn accept(&mut self, cx: &mut Context<Self>) {
        cx.emit(PromptEvent::Accepted);
        self.hide(cx);
        self.start_opt_in(cx);
    }

    /// Hides the prompt until the ask-again delay has passed, as if the user had clicked the
    /// button.
    pub fn deny(&mut self, cx: &mut Context<Self>) {
        cx.emit(PromptEvent::Denied);
        self.hide(cx);
    }

    /// Takes the prompt off the screen, or cancels it on its way there.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.check = None;
        self.schedule.stop();
        if !self.is_shown {
            return;
        }
        self.is_shown = false;
        if let Some(toast) = &self.toast {
            toast.update(cx, |toast, cx| toast.dismiss(cx));
        }
        cx.emit(PromptEvent::Hidden);
    }

    fn proceed(&mut self, status: OptInStatus, cx: &mut Context<Self>) {
        let suppressed = match status {
            OptInStatus::OptedIn => Suppression::OptedIn,
            OptInStatus::Unavailable => Suppression::Unavailable,
            OptInStatus::Permitted => return self.start_opt_in(cx),
            OptInStatus::Undecided => {
                let now_ms = self.environment.clock.now_ms();
                let history = self.environment.history(&self.history_id());
                if history.may_ask(&self.options.timing, now_ms) {
                    self.schedule.start(now_ms);
                    let follow = self.environment.follow(
                        |prompt: &mut Self| &mut prompt.schedule,
                        Self::on_step,
                        cx,
                    );
                    self.timer = Some(follow);
                    return;
                }
                Suppression::AskedRecently
            }
        };
        cx.emit(PromptEvent::Suppressed(suppressed));
    }

    fn history_id(&self) -> String {
        format!("prompt.{}", self.options.kind.id())
    }

    fn on_step(&mut self, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Appear => self.show(cx),
            Step::Disappear => self.hide(cx),
        }
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let now_ms = self.environment.clock.now_ms();
        self.environment
            .change_history(&self.history_id(), |history| {
                history.asked_at_ms = Some(now_ms);
            });
        let face = Face {
            kind: self.options.kind,
            theme: self.options.theme.clone(),
            strings: self.strings.clone(),
            logo: self.logo.clone(),
            prompt: cx.weak_entity(),
            focus: cx.focus_handle(),
            came_from: None,
        };
        let options = ToastOptions {
            edge: self.options.edge,
            align: self.options.align,
            margin: px(20.),
            ..ToastOptions::default()
        };
        let face = cx.new(|_| face);
        let toast = cx.new(|cx| Toast::new(face, options, cx));
        cx.subscribe(&toast, |prompt, gone, ToastEvent::Dismissed(_), cx| {
            if prompt.toast.as_ref() == Some(&gone) {
                prompt.toast = None;
                cx.notify();
            }
        })
        .detach();
        self.toast = Some(toast);
        self.is_shown = true;
        cx.emit(PromptEvent::Shown);
        cx.notify();
    }

    fn start_opt_in(&mut self, cx: &mut Context<Self>) {
        if self.opt_in.is_some() {
            return;
        }
        let services = self.services.clone();
        self.opt_in = Some(cx.spawn(async move |prompt, cx| {
            let result = services.opt_in().await;
            prompt
                .update(cx, |prompt, cx| {
                    prompt.opt_in = None;
                    cx.emit(match result {
                        Ok(()) => PromptEvent::OptedIn,
                        Err(error) => PromptEvent::Failed(error),
                    });
                })
                .ok();
        }));
    }
}

impl Render for OptInPrompt {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().children(self.toast.clone())
    }
}

/// What slides in.
struct Face {
    kind: PromptKind,
    theme: Theme,
    strings: Strings<PromptString>,
    logo: Option<Entity<RemoteImage>>,
    prompt: WeakEntity<OptInPrompt>,
    focus: FocusHandle,
    /// What had focus before the user tabbed in here.
    came_from: Option<WeakFocusHandle>,
}

impl Render for Face {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.contains_focused(window, cx) {
            self.came_from = window.focused(cx).map(|focused| focused.downgrade());
        }
        let face = match self.kind {
            PromptKind::Alert => self.alert(window, cx),
            PromptKind::Bell => self.bell(window, cx),
        };
        div()
            .id("opt-in-prompt")
            .track_focus(&self.focus)
            .focus_scope()
            .child(face)
    }
}

impl Face {
    fn answer(
        &mut self,
        answer: fn(&mut OptInPrompt, &mut Context<OptInPrompt>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let came_from = self.came_from.as_ref().and_then(|focus| focus.upgrade());
        if let Some(focus) = came_from.filter(|_| self.focus.contains_focused(window, cx)) {
            window.focus(&focus, cx);
        }
        self.prompt.update(cx, answer).ok();
    }

    fn alert(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme.palette(window);
        let button = |id: &'static str, label| {
            Button::new(id)
                .debug_selector(move || id.into())
                .px_4()
                .py_2()
                .rounded(self.theme.corner_radius)
                .focus_ring(palette.text)
                .hover(|style| style.opacity(0.85))
                .active(|style| style.opacity(0.7))
                .child(text!(self.strings.get(label)))
        };
        div()
            .debug_selector(|| "alert".into())
            .w(px(460.))
            .max_w_full()
            .p_4()
            .flex()
            .gap_4()
            .bg(palette.background)
            .text_color(palette.text)
            .text_sm()
            .border_1()
            .border_color(palette.border)
            .rounded(self.theme.corner_radius)
            .shadow_lg()
            .when_some(self.theme.font_family.clone(), |alert, font| {
                alert.font_family(font)
            })
            .children(self.logo.clone())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(text!(self.strings.get(PromptString::Title))),
                    )
                    .child(
                        div()
                            .text_color(palette.muted)
                            .child(text!(self.strings.get(PromptString::Message))),
                    )
                    .child(
                        div()
                            .pt_1()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap_2()
                            .child(button("deny", PromptString::Deny).on_click(cx.listener(
                                |face, _, window, cx| {
                                    face.answer(OptInPrompt::deny, window, cx);
                                },
                            )))
                            .child(
                                button("accept", PromptString::Accept)
                                    .bg(palette.accent)
                                    .text_color(palette.on_accent)
                                    .on_click(cx.listener(|face, _, window, cx| {
                                        face.answer(OptInPrompt::accept, window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn bell(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme.palette(window);
        Button::new("bell")
            .debug_selector(|| "bell".into())
            .aria_label(self.strings.get(PromptString::Title))
            .size(px(60.))
            .p_4()
            .rounded_full()
            .shadow_lg()
            .bg(palette.accent)
            .focus_ring(palette.text)
            .hover(|style| style.opacity(0.85))
            .active(|style| style.opacity(0.7))
            .child(bell_shape(palette.on_accent).size_full())
            .on_click(cx.listener(|face, _, window, cx| {
                face.answer(OptInPrompt::accept, window, cx);
            }))
            .into_any_element()
    }
}

fn bell_shape(color: Hsla) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let at = |x: f32, y: f32| {
                bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
            };
            let mut body = PathBuilder::fill();
            body.move_to(at(0.08, 0.76));
            body.curve_to(at(0.22, 0.42), at(0.22, 0.66));
            body.cubic_bezier_to(at(0.78, 0.42), at(0.22, -0.06), at(0.78, -0.06));
            body.curve_to(at(0.92, 0.76), at(0.78, 0.66));
            body.close();
            let mut clapper = PathBuilder::fill();
            clapper.move_to(at(0.38, 0.84));
            clapper.cubic_bezier_to(at(0.62, 0.84), at(0.40, 1.04), at(0.60, 1.04));
            clapper.close();
            for path in [body, clapper] {
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
}
