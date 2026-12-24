//! Every variant of the subscription form and the opt-in prompt, against a pretend server.
//!
//! Addresses that contain "offline" cannot be registered, and ones that contain "nope" are
//! refused.

use std::{fmt::Debug, sync::Arc, time::Duration};

use airship_channel::EmailOptions;
use airship_core::{Error, MemoryStorage, Result, SystemClock};
use airship_forms::{
    Automatic, CommercialOptIn, Country, EmailChannel, Environment, FormChannels, FormSize,
    FormString, FormText, ModalOptions, OptInPrompt, OptInServices, OptInStatus, Palette,
    PromptOptions, SmsChannel, SubscriptionForm, SubscriptionModal, SubscriptionOptions,
    SubscriptionServices, Theme, Timing, ToastEdge, Translations,
};
use airship_ui::{Button, FocusScope};
use async_trait::async_trait;
use futures::{FutureExt, channel::oneshot};
use gpui::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    WindowBounds, WindowOptions, div, px, rgb, size,
};

const BANNER: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="90">
<rect width="360" height="90" fill="#1d4ed8"/>
<circle cx="70" cy="45" r="28" fill="#fde68a"/>
<path d="M130 70 L200 20 L270 70 Z" fill="#bfdbfe"/>
</svg>"##;

struct PretendServer;

/// Answers after a moment, so that the busy state can be seen.
async fn answer(address: &str) -> Result<String> {
    let (done, wait) = oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1200));
        done.send(()).ok();
    });
    wait.await.ok();
    if address.contains("offline") {
        return Err(Error::Network("pretending to be offline".into()));
    }
    if address.contains("nope") {
        return Err(Error::Validation("pretending to know better".into()));
    }
    Ok("sample-channel".into())
}

#[async_trait]
impl SubscriptionServices for PretendServer {
    async fn register_email(&self, address: &str, _: EmailOptions) -> Result<String> {
        answer(address).await
    }

    async fn register_sms(&self, msisdn: &str, _: &str) -> Result<String> {
        answer(msisdn).await
    }
}

#[async_trait]
impl OptInServices for PretendServer {
    async fn status(&self) -> OptInStatus {
        OptInStatus::Undecided
    }

    async fn opt_in(&self) -> Result<()> {
        Ok(())
    }
}

fn environment(locale: &str) -> Environment {
    Environment {
        clock: Arc::new(SystemClock),
        storage: Arc::new(MemoryStorage::default()),
        locale: locale.parse().expect("a valid locale"),
        images: Arc::new(|_| async { Ok(BANNER.as_bytes().to_vec()) }.boxed()),
        open_url: Arc::new(|url, cx| cx.open_url(url)),
    }
}

fn form_text() -> FormText {
    FormText::new(
        r#"I agree to the <a href="https://example.com/terms">terms</a> and the
        <a href="https://example.com/privacy">privacy policy</a>."#,
    )
}

fn options(channels: FormChannels, text: FormText) -> SubscriptionOptions {
    let french = FormText::new("J'accepte les <b>conditions</b>.");
    SubscriptionOptions::new(channels, Translations::new("en", text).with("fr", french))
}

fn sms() -> SmsChannel {
    SmsChannel::new("15035550100")
        .country(Country::united_states())
        .country(Country::new("GB", "United Kingdom", "44"))
        .country(Country::new("IN", "India", "91"))
}

fn plum() -> Theme {
    let hex = |hex| rgb(hex).into();
    let palette = Palette {
        background: hex(0x3b0764),
        text: hex(0xfaf5ff),
        muted: hex(0xe9d5ff),
        accent: hex(0xfacc15),
        on_accent: hex(0x1c1917),
        field: hex(0x581c87),
        border: hex(0xc084fc),
        error: hex(0xfda4af),
    };
    Theme {
        light: palette,
        dark: palette,
        corner_radius: px(2.),
        ..Theme::default()
    }
}

struct Page {
    forms: Vec<(&'static str, Entity<SubscriptionForm>)>,
    modal: Entity<SubscriptionModal>,
    automatic: Option<Entity<SubscriptionModal>>,
    prompts: Vec<(&'static str, Entity<OptInPrompt>)>,
    log: Vec<SharedString>,
    subscriptions: Vec<Subscription>,
}

impl Page {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let email = || FormChannels::Email(EmailChannel::default());
        let double = FormChannels::Email(EmailChannel {
            commercial: CommercialOptIn::Double { properties: None },
            ..EmailChannel::default()
        });
        let banner = form_text()
            .set(FormString::Heading, "Ten percent off")
            .set(FormString::BannerUrl, "https://example.com/banner.svg")
            .set(FormString::Submit, "Get the code")
            .set(FormString::Footer, "One letter a <b>month</b> at most.");
        let mut large = options(double, banner);
        large.size = FormSize::Large;
        let mut themed = options(
            FormChannels::Both(EmailChannel::default(), sms()),
            form_text(),
        );
        themed.theme = plum();
        let forms = [
            ("Email", options(email(), form_text()), "en-US"),
            ("Email, large, double opt-in", large, "en-US"),
            (
                "Phone",
                options(FormChannels::Sms(sms()), form_text()),
                "en-US",
            ),
            ("Both, own colours", themed, "en-US"),
            ("Email in French", options(email(), form_text()), "fr-FR"),
        ];
        let forms = forms.map(|(name, options, locale)| {
            let services = Arc::new(PretendServer);
            let environment = environment(locale);
            let form =
                cx.new(|cx| SubscriptionForm::new(options, services, environment, window, cx));
            (name, form)
        });
        let modal = cx.new(|cx| {
            SubscriptionModal::new(
                options(email(), form_text()),
                ModalOptions::default(),
                Arc::new(PretendServer),
                environment("en-US"),
                window,
                cx,
            )
        });

        let bottom = PromptOptions {
            edge: ToastEdge::Bottom,
            theme: plum(),
            logo: Some("https://example.com/logo.svg".into()),
            ..PromptOptions::alert()
        };
        let prompts = [
            ("Alert at the top", PromptOptions::alert()),
            ("Alert at the bottom", bottom),
            ("Bell", PromptOptions::bell()),
        ];
        let prompts = prompts.map(|(name, mut options)| {
            options.timing.ask_again_after = Duration::ZERO;
            let services = Arc::new(PretendServer);
            let environment = environment("en-US");
            (
                name,
                cx.new(|cx| OptInPrompt::new(options, services, environment, cx)),
            )
        });

        let mut page = Self {
            forms: forms.into(),
            modal,
            automatic: None,
            prompts: prompts.into(),
            log: Vec::new(),
            subscriptions: Vec::new(),
        };
        for (_, form) in page.forms.clone() {
            page.record(&form, cx);
        }
        page.record(&page.modal.clone(), cx);
        for (_, prompt) in page.prompts.clone() {
            page.record(&prompt, cx);
        }
        page
    }

    fn record<E: Debug + 'static, V: EventEmitter<E>>(
        &mut self,
        view: &Entity<V>,
        cx: &mut Context<Self>,
    ) {
        let subscription = cx.subscribe(view, |page, _, event, cx| {
            page.log.insert(0, format!("{event:?}").into());
            page.log.truncate(6);
            cx.notify();
        });
        self.subscriptions.push(subscription);
    }

    /// Opens after three seconds and leaves after ten, unless the user types.
    fn start_automatic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = options(FormChannels::Email(EmailChannel::default()), form_text());
        let timing = Timing {
            appear_after: Duration::from_secs(3),
            disappear_after: Some(Duration::from_secs(10)),
            ask_again_after: Duration::ZERO,
        };
        let modal = ModalOptions {
            automatic: Some(Automatic::new(timing)),
            ..ModalOptions::default()
        };
        let services = Arc::new(PretendServer);
        let environment = environment("en-US");
        let modal =
            cx.new(|cx| SubscriptionModal::new(options, modal, services, environment, window, cx));
        self.record(&modal, cx);
        self.automatic = Some(modal);
        cx.notify();
    }
}

fn button(name: &'static str) -> Button {
    Button::new(name)
        .px_3()
        .py_2()
        .rounded_md()
        .bg(rgb(0x334155))
        .text_color(rgb(0xffffff))
        .hover(|style| style.opacity(0.85))
        .aria_label(name)
        .child(name)
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prompts = self.prompts.iter().map(|(name, prompt)| {
            let prompt = prompt.clone();
            button(name).on_click(move |_, _, cx| prompt.update(cx, |prompt, cx| prompt.prompt(cx)))
        });
        let forms = self.forms.iter().map(|(name, form)| {
            div()
                .w(px(400.))
                .flex()
                .flex_col()
                .gap_1()
                .child(*name)
                .child(form.clone())
        });
        div()
            .focus_scope()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xe2e8f0))
            .text_color(rgb(0x0f172a))
            .text_sm()
            .child(
                div()
                    .p_3()
                    .flex()
                    .gap_2()
                    .child(button("Modal").on_click(cx.listener(|page, _, _, cx| {
                        page.modal.update(cx, |modal, cx| modal.open(cx));
                    })))
                    .child(button("Modal in 3 seconds").on_click(
                        cx.listener(|page, _, window, cx| page.start_automatic(window, cx)),
                    ))
                    .children(prompts),
            )
            .child(
                div()
                    .id("forms")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .children(forms),
            )
            .child(
                div()
                    .h(px(130.))
                    .p_3()
                    .overflow_hidden()
                    .bg(rgb(0xcbd5e1))
                    .children(self.log.iter().map(|line| div().child(line.clone()))),
            )
            .child(self.modal.clone())
            .children(self.automatic.clone())
            .children(self.prompts.iter().map(|(_, prompt)| prompt.clone()))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        airship_ui::init(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(860.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        let window = cx.open_window(options, |window, cx| cx.new(|cx| Page::new(window, cx)));
        cx.spawn(async move |cx| {
            if let Err(error) = window.await {
                eprintln!("the window did not open: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
}
