use std::{collections::HashSet, rc::Rc, sync::Arc, time::Duration};

use airship_channel::EmailOptions;
use airship_core::Result;
use airship_ui::{Button, Modal};
use async_trait::async_trait;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, Fill, Focusable, Global, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, StyleRefinement, Styled,
    Subscription, Task, Window, WindowId, black, div, px,
};

use crate::{
    Environment, FormString, Part, SubscriptionEvent, SubscriptionForm, SubscriptionOptions,
    SubscriptionServices,
    timing::{Grain, Schedule, Stay, Step, Timing},
};

/// How a modal comes and goes.
#[derive(Clone)]
pub struct ModalOptions {
    /// What the modal is remembered as between runs. Modals with the same id count as one, so
    /// the user is asked once for all of them. Every modal has the same id unless the app
    /// names it, which is how the Web SDK remembers its modals. Lowercase letters, digits
    /// and `_.-` only.
    pub id: String,
    /// Opens the modal without the app calling [`SubscriptionModal::open`].
    pub automatic: Option<Automatic>,
    /// How long the success message stays before the modal closes. `None` keeps it open, and
    /// so does zero, as on the web.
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
///
/// The user counts as asked when the modal opens this way, and is left alone by every modal
/// with the same id until more than [`Timing::ask_again_after`] has passed. Opening and
/// closing by hand and registering do not count.
#[derive(Clone)]
pub struct Automatic {
    /// Typing, choosing or submitting something in the form keeps it from disappearing.
    pub timing: Timing,
    /// Asked right before the modal opens, if it is not too soon anyway. If it says no, the
    /// modal stays closed, and the user does not count as asked.
    pub predicate: Option<DisplayPredicate>,
    /// Never opens for a user who registered through a modal with the same id. The Web SDK
    /// asks such a user again, and so does this one unless this is set.
    pub skip_registered: bool,
}

pub type DisplayPredicate = Rc<dyn Fn(&mut App) -> bool>;

impl Automatic {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            predicate: None,
            skip_registered: false,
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
/// Render it anywhere in the window it was created for. It draws nothing until it is open.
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
        mut form: SubscriptionOptions,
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
        if form.view.is_none() {
            form.theme = form.theme.for_modal();
        }
        let form =
            cx.new(|cx| SubscriptionForm::new(form, services, environment.clone(), window, cx));
        let automatic = options.automatic.as_ref();
        let mut modal = Self {
            schedule: Schedule::new(
                automatic.map(|a| a.timing).unwrap_or_default(),
                Stay::SinceShown,
            ),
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
        let is_spared = automatic.skip_registered && history.registered;
        let wait = automatic.timing.ask_again_after;
        !is_spared
            && history.may_ask(wait, now_ms, Grain::Millisecond)
            && automatic.predicate.as_ref().is_none_or(|may| may(cx))
    }

    fn on_form_event(
        &mut self,
        _: Entity<SubscriptionForm>,
        event: &SubscriptionEvent,
        cx: &mut Context<Self>,
    ) {
        self.schedule.user_reacted();
        if *event == SubscriptionEvent::Dismissed {
            self.close(cx);
        }
    }

    fn on_form_change(&mut self, form: Entity<SubscriptionForm>, cx: &mut Context<Self>) {
        cx.notify();
        if form.read(cx).was_submitted() {
            self.schedule.user_reacted();
        }
        if !form.read(cx).is_complete() {
            self.farewell = None;
        } else if let Some(stay) = self.options.dismiss_after_success
            && !stay.is_zero()
            && self.is_open
            && self.farewell.is_none()
        {
            self.farewell = Some(cx.spawn(async move |modal, cx| {
                cx.background_executor().timer(stay).await;
                modal.update(cx, |modal, cx| modal.close(cx)).ok();
            }));
        }
    }

    fn close_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let form = self.form.read(cx);
        let skin = form.skin();
        let palette = skin.palette();
        let panel = skin.dress(Part::Panel, StyleRefinement::default());
        let button = Button::new("close")
            .debug_selector(|| "close".into())
            .aria_label(form.string(FormString::Close))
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
            .bg(panel.background.unwrap_or(palette.background.into()))
            .focus_ring(palette.accent)
            .hover(skin.hovered(Part::HoveredClose, 0.7));
        let button = skin.part(Part::Close, button)?;
        Some(
            button
                .child("\u{d7}")
                .on_click(cx.listener(|modal, _, _, cx| {
                    modal.close(cx);
                })),
        )
    }
}

impl Render for SubscriptionModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_open {
            return div().into_any_element();
        }
        let form = self.form.read(cx);
        let skin = form.skin();
        let modal = Modal::new("subscription-modal")
            .label(form.name())
            .scrim(black().opacity(0.6))
            .initial_focus(&form.focus_handle(cx))
            .p_4();
        let mut modal = skin.dress(Part::Backdrop, modal);
        // The modal paints its scrim over a background.
        let background = modal.style().background.as_ref().and_then(Fill::color);
        if let Some(color) = background.and_then(|background| background.as_solid()) {
            modal = modal.scrim(color);
        }
        let panel = div()
            .debug_selector(|| "panel".into())
            .relative()
            .flex()
            .flex_col()
            .w(px(400.))
            .max_w_full()
            .max_h_full();
        let panel = skin
            .dress(Part::Panel, panel)
            .child(
                div()
                    .id("scroll")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.form.clone()),
            )
            .children(self.close_button(cx));
        modal
            .on_dismiss(cx.listener(|modal, _, _, cx| {
                modal.close(cx);
            }))
            .child(panel)
            .into_any_element()
    }
}
