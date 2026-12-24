use std::{collections::HashSet, rc::Rc, sync::Arc, time::Duration};

use airship_channel::EmailOptions;
use airship_core::Result;
use airship_ui::{Button, Modal};
use async_trait::async_trait;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, Focusable, Global, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, WindowId, black, div, px,
};

use crate::{
    Environment, FormString, SubscriptionEvent, SubscriptionForm, SubscriptionOptions,
    SubscriptionServices,
    timing::{Schedule, Step, Timing},
};

/// How a modal comes and goes.
#[derive(Clone)]
pub struct ModalOptions {
    /// What the modal is remembered as between runs. Modals with the same id count as one, so
    /// the user is asked once for all of them. Lowercase letters, digits and `_.-` only.
    pub id: String,
    /// Opens the modal without the app calling [`SubscriptionModal::open`].
    pub automatic: Option<Automatic>,
    /// How long the success message stays before the modal closes. `None` keeps it open.
    pub dismiss_after_success: Option<Duration>,
}

impl Default for ModalOptions {
    fn default() -> Self {
        Self {
            id: "modal".into(),
            automatic: None,
            dismiss_after_success: Some(Duration::from_secs(5)),
        }
    }
}

/// Opens a modal once, some time after it was created.
#[derive(Clone)]
pub struct Automatic {
    /// Typing, choosing or submitting something in the form keeps it from disappearing.
    pub timing: Timing,
    /// Asked right before the modal opens. If it says no, the modal stays closed, and the
    /// user does not count as asked.
    pub predicate: Option<DisplayPredicate>,
}

pub type DisplayPredicate = Rc<dyn Fn(&mut App) -> bool>;

impl Automatic {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            predicate: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalEvent {
    Opened,
    Closed,
}

/// The windows with an open modal of this crate. Each has at most one.
#[derive(Default)]
struct OpenModals(HashSet<WindowId>);

impl Global for OpenModals {}

/// A [`SubscriptionForm`] over the whole window.
///
/// Render it anywhere in the window it was created for. It draws nothing until it is open. An automatic modal
/// stays away from a user who registered through one with the same id.
///
/// Events of the form come from [`SubscriptionModal::form`]. Closing keeps what was typed, and
/// a registration under way goes on.
pub struct SubscriptionModal {
    form: Entity<SubscriptionForm>,
    options: ModalOptions,
    environment: Environment,
    window: WindowId,
    schedule: Schedule,
    is_open: bool,
    timer: Option<Task<()>>,
    farewell: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<ModalEvent> for SubscriptionModal {}

/// Remembers a registered user even if the modal is gone when the answer comes.
struct Remembering {
    services: Arc<dyn SubscriptionServices>,
    environment: Environment,
    id: String,
}

impl Remembering {
    fn remember(&self) {
        self.environment
            .change_history(&self.id, |history| history.registered = true);
    }
}

#[async_trait]
impl SubscriptionServices for Remembering {
    async fn register_email(&self, address: &str, options: EmailOptions) -> Result<String> {
        let channel_id = self.services.register_email(address, options).await?;
        self.remember();
        Ok(channel_id)
    }

    async fn register_sms(&self, msisdn: &str, sender: &str) -> Result<String> {
        let channel_id = self.services.register_sms(msisdn, sender).await?;
        self.remember();
        Ok(channel_id)
    }
}

impl SubscriptionModal {
    pub fn new(
        form: SubscriptionOptions,
        options: ModalOptions,
        services: Arc<dyn SubscriptionServices>,
        environment: Environment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let services = Arc::new(Remembering {
            services,
            environment: environment.clone(),
            id: options.id.clone(),
        });
        let form =
            cx.new(|cx| SubscriptionForm::new(form, services, environment.clone(), window, cx));
        let automatic = options.automatic.as_ref();
        let mut modal = Self {
            schedule: Schedule::new(automatic.map(|a| a.timing).unwrap_or_default()),
            _subscriptions: [
                cx.subscribe(&form, Self::on_form_event),
                cx.observe(&form, Self::on_form_change),
                cx.on_release(|modal, cx| modal.free_the_stage(cx)),
            ],
            form,
            options,
            environment,
            window: window.window_handle().window_id(),
            is_open: false,
            timer: None,
            farewell: None,
        };
        if modal.options.automatic.is_some() {
            modal.schedule.start(modal.environment.clock.now_ms());
            let follow =
                modal
                    .environment
                    .follow(|modal: &mut Self| &mut modal.schedule, Self::on_step, cx);
            modal.timer = Some(follow);
        }
        modal
    }

    pub fn form(&self) -> &Entity<SubscriptionForm> {
        &self.form
    }

    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Opens the modal, or keeps it open, and cancels its automatic timing. Returns whether it
    /// opened, which it does not if it is open already. While another modal of this crate is open
    /// in the window it does nothing.
    pub fn open(&mut self, cx: &mut Context<Self>) -> bool {
        let opened = self.show(cx);
        if self.is_open {
            self.schedule.stop();
        }
        opened
    }

    /// Closes the modal and cancels its automatic timing. Returns whether it was open.
    pub fn close(&mut self, cx: &mut Context<Self>) -> bool {
        self.schedule.stop();
        self.farewell = None;
        if !self.is_open {
            return false;
        }
        self.free_the_stage(cx);
        self.is_open = false;
        cx.emit(ModalEvent::Closed);
        cx.notify();
        true
    }

    fn show(&mut self, cx: &mut Context<Self>) -> bool {
        if !cx.default_global::<OpenModals>().0.insert(self.window) {
            return false;
        }
        self.is_open = true;
        self.form.update(cx, |form, cx| {
            if form.is_complete() {
                form.reset(cx);
            }
        });
        cx.emit(ModalEvent::Opened);
        cx.notify();
        true
    }

    fn free_the_stage(&self, cx: &mut App) {
        if self.is_open {
            cx.default_global::<OpenModals>().0.remove(&self.window);
        }
    }

    fn on_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if step == Step::Disappear {
            self.close(cx);
            return;
        }
        if !self.may_appear(cx) || !self.show(cx) {
            self.schedule.stop();
            return;
        }
        let now_ms = self.environment.clock.now_ms();
        self.environment
            .change_history(&self.options.id, |history| {
                history.asked_at_ms = Some(now_ms);
            });
    }

    fn may_appear(&self, cx: &mut Context<Self>) -> bool {
        let Some(automatic) = &self.options.automatic else {
            return false;
        };
        let now_ms = self.environment.clock.now_ms();
        let history = self.environment.history(&self.options.id);
        history.may_ask(&automatic.timing, now_ms)
            && automatic.predicate.as_ref().is_none_or(|may| may(cx))
    }

    fn on_form_event(
        &mut self,
        _: Entity<SubscriptionForm>,
        _: &SubscriptionEvent,
        _: &mut Context<Self>,
    ) {
        self.schedule.user_reacted();
    }

    fn on_form_change(&mut self, form: Entity<SubscriptionForm>, cx: &mut Context<Self>) {
        cx.notify();
        if form.read(cx).was_submitted() {
            self.schedule.user_reacted();
        }
        if !form.read(cx).is_complete() {
            self.farewell = None;
        } else if let Some(stay) = self.options.dismiss_after_success
            && self.is_open
            && self.farewell.is_none()
        {
            self.farewell = Some(cx.spawn(async move |modal, cx| {
                cx.background_executor().timer(stay).await;
                modal.update(cx, |modal, cx| modal.close(cx)).ok();
            }));
        }
    }

    fn close_button(&self, cx: &mut Context<Self>) -> Button {
        let form = self.form.read(cx);
        let (palette, name) = (form.palette(), form.string(FormString::Close));
        Button::new("close")
            .debug_selector(|| "close".into())
            .aria_label(name)
            .absolute()
            .top_2()
            .right_2()
            .size_8()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_lg()
            .text_color(palette.text)
            .bg(palette.background)
            .focus_ring(palette.accent)
            .hover(|style| style.opacity(0.7))
            .child("\u{d7}")
            .on_click(cx.listener(|modal, _, _, cx| {
                modal.close(cx);
            }))
    }
}

impl Render for SubscriptionModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_open {
            return div().into_any_element();
        }
        let form = self.form.read(cx);
        Modal::new("subscription-modal")
            .label(form.heading())
            .scrim(black().opacity(0.6))
            .initial_focus(&form.focus_handle(cx))
            .on_dismiss(cx.listener(|modal, _, _, cx| {
                modal.close(cx);
            }))
            .p_4()
            .child(
                div()
                    .debug_selector(|| "panel".into())
                    .relative()
                    .w(px(400.))
                    .max_w_full()
                    .child(
                        div()
                            .id("scroll")
                            .max_h(window.viewport_size().height - px(32.))
                            .overflow_y_scroll()
                            .child(self.form.clone()),
                    )
                    .child(self.close_button(cx)),
            )
            .into_any_element()
    }
}
