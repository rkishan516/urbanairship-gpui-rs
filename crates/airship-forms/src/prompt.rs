use std::{rc::Rc, sync::Arc, time::Duration};

use airship_core::Error;
use airship_ui::{
    Button, FocusScope, RemoteImage, Toast, ToastAlign, ToastEdge, ToastEvent, ToastOptions,
};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext, Bounds, Context, Div, Entity, EventEmitter,
    FocusHandle, FontWeight, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels,
    Render, SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity, WeakFocusHandle,
    Window, canvas, div, point, prelude::FluentBuilder, px,
};

use crate::{
    CustomView, Environment, OptInServices, OptInStatus, Part, PromptString, PromptText, Theme,
    Timing,
    i18n::{Strings, Translations},
    markup::{Base, Html},
    theme::Skin,
    timing::{Grain, Schedule, Stay, Step},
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
    /// Draws the prompt in place of this crate. It still slides in at `edge` and `align` when
    /// `timing` says so, and `kind` still tells which memory of the last time counts.
    ///
    /// ```
    /// use airship_forms::{CustomView, OptInPrompt, PromptOptions, PromptString};
    /// use airship_ui::Button;
    /// use gpui::{ParentElement, Styled, div, white};
    ///
    /// let mut options = PromptOptions::alert();
    /// options.view = Some(CustomView::new(|prompt: &OptInPrompt, _, cx| {
    ///     let later = cx.listener(|prompt: &mut OptInPrompt, _, _, cx| prompt.deny(cx));
    ///     let yes = cx.listener(|prompt: &mut OptInPrompt, _, _, cx| prompt.accept(cx));
    ///     div()
    ///         .p_4()
    ///         .bg(white())
    ///         .child(prompt.text(PromptString::Title))
    ///         .child(
    ///             Button::new("later")
    ///                 .on_click(later)
    ///                 .child(prompt.text(PromptString::Deny)),
    ///         )
    ///         .child(
    ///             Button::new("yes")
    ///                 .on_click(yes)
    ///                 .child(prompt.text(PromptString::Accept)),
    ///         )
    /// }));
    /// ```
    pub view: Option<CustomView<OptInPrompt>>,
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
            view: None,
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
    OptedOut,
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
    /// What the last call asked with.
    call: Call,
    schedule: Schedule,
    /// Waiting for the status of the user.
    check: Option<Task<()>>,
    timer: Option<Task<()>>,
    opt_in: Option<Task<()>>,
    toast: Option<Entity<Toast>>,
    /// What waits for an answer. The toast keeps showing it while it slides out.
    face: Option<Entity<Face>>,
}

/// The options of one call, and what is made of them.
struct Call {
    options: PromptOptions,
    strings: Strings<PromptString>,
    logo: Option<Entity<RemoteImage>>,
    skin: Skin,
}

impl Call {
    fn new(
        options: PromptOptions,
        environment: &Environment,
        cx: &mut Context<OptInPrompt>,
    ) -> Self {
        let (language, text) = options.text.pick(&environment.locale);
        let strings = Strings::new(language, text.own.clone());
        let logo = options
            .logo
            .clone()
            .map(|url| cx.new(|cx| RemoteImage::new(url, environment.images.clone(), cx)));
        let skin = Skin {
            theme: Rc::new(options.theme.clone()),
            // Until a window shows it.
            scheme: options.theme.scheme.unwrap_or_default(),
        };
        let call = Self {
            options,
            strings,
            logo,
            skin,
        };
        call.dress_logo(cx);
        call
    }

    fn follow_scheme(&mut self, window: &Window, cx: &mut App) {
        let skin = Skin::new(self.skin.theme.clone(), window);
        if self.skin.scheme != skin.scheme {
            self.skin = skin;
            self.dress_logo(cx);
        }
    }

    fn dress_logo(&self, cx: &mut App) {
        let Some(logo) = &self.logo else {
            return;
        };
        logo.update(cx, |logo, cx| {
            logo.set_style(
                |style| self.skin.dress(Part::Logo, style.size(px(48.)).flex_none()),
                cx,
            );
        });
    }
}

impl EventEmitter<PromptEvent> for OptInPrompt {}

impl OptInPrompt {
    pub fn new(
        options: PromptOptions,
        services: Arc<dyn OptInServices>,
        environment: Environment,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut prompt = Self {
            // The logo of a prompt is fetched before the first call needs it.
            call: Call::new(options.clone(), &environment, cx),
            schedule: Schedule::new(options.timing, Stay::SinceStart),
            options,
            services,
            environment,
            check: None,
            timer: None,
            opt_in: None,
            toast: None,
            face: None,
        };
        if prompt.options.automatic {
            prompt.prompt(cx);
        }
        prompt
    }

    /// Asks the user after the appear delay, unless there is no point or it is too soon. The
    /// outcome comes as [`PromptEvent`]s. Does nothing while this prompt is on its way or
    /// shown.
    ///
    /// The user counts as asked as soon as the status of the user is known, not first when the
    /// prompt appears. That is the rule of the Web SDK.
    pub fn prompt(&mut self, cx: &mut Context<Self>) {
        self.prompt_with(self.options.clone(), cx);
    }

    /// Asks like [`OptInPrompt::prompt`], this once with other options than the prompt was
    /// made with. This is `prompt(options)` of the Web SDK. To change what the call needs and
    /// keep the rest, pass `PromptOptions { edge, ..prompt.options().clone() }`.
    ///
    /// Kind, place, delays, texts, logo and theme are those of the call. The kind also says
    /// which memory of the last time counts, the one of alerts or the one of bells. A theme
    /// that names no scheme keeps the one of the prompt. `automatic` means nothing here. The
    /// next call without options asks as the prompt was made.
    pub fn prompt_with(&mut self, mut options: PromptOptions, cx: &mut Context<Self>) {
        let is_waiting = self.schedule.is_waiting();
        if self.check.is_some() || self.opt_in.is_some() || is_waiting || self.is_shown() {
            return;
        }
        options.theme.scheme = options.theme.scheme.or(self.options.theme.scheme);
        if self.call.options != options {
            self.call = Call::new(options, &self.environment, cx);
            // What still slides out would show the texts of this call.
            self.toast = None;
            cx.notify();
        }
        self.schedule = Schedule::new(self.call.options.timing, Stay::SinceStart);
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

    /// The options that the prompt was made with.
    pub fn options(&self) -> &PromptOptions {
        &self.options
    }

    pub fn is_shown(&self) -> bool {
        self.face.is_some()
    }

    /// A text of the prompt, for a [`CustomView`].
    pub fn text(&self, string: PromptString) -> Html {
        let base = Base::prompt(self.call.skin.palette().accent);
        let markup = self.call.strings.get(string);
        let open_url = &self.environment.open_url;
        let text = Html::new(format!("{string:?}"), markup, base, open_url);
        match string {
            PromptString::Accept | PromptString::Deny => text.without_links(),
            PromptString::Title | PromptString::Message => text,
        }
    }

    /// The logo in the style of [`Part::Logo`], for a [`CustomView`].
    pub fn logo(&self) -> Option<Entity<RemoteImage>> {
        self.call.logo.clone()
    }

    /// Hides the prompt and opts the user in, as if they had clicked the button. Does nothing
    /// while no prompt is shown, so only the first answer counts.
    pub fn accept(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown() {
            return;
        }
        cx.emit(PromptEvent::Accepted);
        self.hide(cx);
        self.start_opt_in(cx);
    }

    /// Hides the prompt until the ask-again delay has passed, as if the user had clicked the
    /// button. Does nothing while no prompt is shown.
    pub fn deny(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown() {
            return;
        }
        cx.emit(PromptEvent::Denied);
        self.hide(cx);
    }

    /// Takes the prompt off the screen, or cancels it on its way there. The user still counts
    /// as asked, unless this comes before the status of the user is known.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        self.check = None;
        self.schedule.stop();
        let Some(face) = self.face.take() else {
            return;
        };
        face.update(cx, Face::give_focus_back);
        if let Some(toast) = &self.toast {
            toast.update(cx, |toast, cx| toast.dismiss(cx));
        }
        cx.emit(PromptEvent::Hidden);
    }

    fn proceed(&mut self, status: OptInStatus, cx: &mut Context<Self>) {
        let suppressed = match status {
            OptInStatus::OptedIn => Suppression::OptedIn,
            OptInStatus::OptedOut => Suppression::OptedOut,
            OptInStatus::Unavailable => Suppression::Unavailable,
            OptInStatus::Permitted => return self.start_opt_in(cx),
            OptInStatus::Undecided => {
                let now_ms = self.environment.clock.now_ms();
                let history = self.environment.history(&self.history_id());
                let wait = self.call.options.timing.ask_again_after;
                if history.may_ask(wait, now_ms, Grain::Second) {
                    // The Web SDK counts the user as asked from the call, seen or not.
                    self.environment
                        .change_history(&self.history_id(), |history| {
                            history.asked_at_ms = Some(now_ms);
                        });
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
        format!("prompt.{}", self.call.options.kind.id())
    }

    fn on_step(&mut self, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Appear => self.show(cx),
            Step::Disappear => self.hide(cx),
        }
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let options = ToastOptions {
            edge: self.call.options.edge,
            align: self.call.options.align,
            margin: px(20.),
            ..ToastOptions::default()
        };
        let prompt = cx.weak_entity();
        let face = cx.new(|cx| Face {
            prompt,
            focus: cx.focus_handle(),
            came_from: None,
        });
        let toast = cx.new(|cx| Toast::new(face.clone(), options, cx));
        cx.subscribe(&toast, |prompt, gone, ToastEvent::Dismissed(_), cx| {
            if prompt.toast.as_ref() == Some(&gone) {
                prompt.toast = None;
                cx.notify();
            }
        })
        .detach();
        self.toast = Some(toast);
        self.face = Some(face);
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

/// What slides in: the drawn prompt, and where focus goes when it leaves.
struct Face {
    prompt: WeakEntity<OptInPrompt>,
    focus: FocusHandle,
    /// What had focus before the user tabbed in here.
    came_from: Option<(AnyWindowHandle, WeakFocusHandle)>,
}

impl Render for Face {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.contains_focused(window, cx) {
            self.came_from = window
                .focused(cx)
                .map(|focused| (window.window_handle(), focused.downgrade()));
        }
        let drawn = self.prompt.update(cx, |prompt, cx| prompt.draw(window, cx));
        div()
            .id("opt-in-prompt")
            .track_focus(&self.focus)
            .focus_scope()
            .children(drawn.ok())
    }
}

impl Face {
    fn give_focus_back(&mut self, cx: &mut Context<Self>) {
        let Some((window, came_from)) = self.came_from.take() else {
            return;
        };
        let here = self.focus.clone();
        // The window may be the one that handles the click right now.
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    if here.contains_focused(window, cx)
                        && let Some(came_from) = came_from.upgrade()
                    {
                        window.focus(&came_from, cx);
                    }
                })
                .ok();
        });
    }
}

impl OptInPrompt {
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.call.follow_scheme(window, cx);
        let options = &self.call.options;
        if let Some(view) = &options.view {
            return view.draw(self, window, cx);
        }
        match options.kind {
            PromptKind::Alert => self.alert(cx).into_any_element(),
            PromptKind::Bell => self.bell(cx).into_any_element(),
        }
    }

    fn alert(&self, cx: &mut Context<Self>) -> Div {
        let skin = &self.call.skin;
        let palette = skin.palette();
        let alert = div()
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
            .rounded(skin.theme.corner_radius)
            .shadow_lg()
            .when_some(skin.theme.font_family.clone(), |alert, font| {
                alert.font_family(font)
            });
        let title = div().text_base().font_weight(FontWeight::SEMIBOLD);
        let message = div().text_color(palette.muted);
        let buttons = div().pt_1().flex().flex_wrap().justify_end().gap_2();
        let texts = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .children(
                skin.part(Part::Title, title)
                    .map(|title| title.child(self.text(PromptString::Title))),
            )
            .children(
                skin.part(Part::Message, message)
                    .map(|message| message.child(self.text(PromptString::Message))),
            )
            .children(skin.part(Part::Buttons, buttons).map(|buttons| {
                buttons
                    .children(self.deny_button(cx))
                    .children(self.accept_button(cx))
            }));
        skin.dress(Part::Alert, alert)
            .children(self.logo())
            .child(texts)
    }

    fn deny_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let skin = &self.call.skin;
        let button = self
            .button("deny", PromptString::Deny)
            .hover(skin.hovered(Part::HoveredDeny, 0.85))
            .on_click(cx.listener(|prompt, _, _, cx| prompt.deny(cx)));
        skin.part(Part::Deny, button)
    }

    fn accept_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let skin = &self.call.skin;
        let palette = skin.palette();
        let button = self
            .button("accept", PromptString::Accept)
            .bg(palette.accent)
            .text_color(palette.on_accent)
            .hover(skin.hovered(Part::HoveredAccept, 0.85))
            .on_click(cx.listener(|prompt, _, _, cx| prompt.accept(cx)));
        skin.part(Part::Accept, button)
    }

    fn button(&self, id: &'static str, label: PromptString) -> Button {
        let skin = &self.call.skin;
        let label = self.text(label);
        Button::new(id)
            .debug_selector(move || id.into())
            .aria_label(label.plain())
            .px_4()
            .py_2()
            .rounded(skin.theme.corner_radius)
            .focus_ring(skin.palette().text)
            .active(|style| style.opacity(0.7))
            .child(label)
    }

    fn bell(&self, cx: &mut Context<Self>) -> Button {
        let skin = &self.call.skin;
        let palette = skin.palette();
        let button = Button::new("bell")
            .debug_selector(|| "bell".into())
            .aria_label(self.text(PromptString::Title).plain())
            .size(px(60.))
            .p_4()
            .rounded_full()
            .shadow_lg()
            .bg(palette.accent)
            .text_color(palette.on_accent)
            .focus_ring(palette.text)
            .hover(skin.hovered(Part::HoveredBell, 0.85))
            .active(|style| style.opacity(0.7))
            .child(bell_shape().size_full())
            .on_click(cx.listener(|prompt, _, _, cx| prompt.accept(cx)));
        skin.dress(Part::Bell, button)
    }
}

/// Draws a bell in the colour of the text around it.
fn bell_shape() -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        |bounds: Bounds<Pixels>, _, window, _| {
            let color = window.text_style().color;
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
