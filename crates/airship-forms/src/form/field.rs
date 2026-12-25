use airship_ui::{InputColors, Select, SelectColors, SelectOption, TextInput};
use gpui::{App, AppContext, Context, Entity, Focusable, Pixels, SharedString, Styled, Window, px};

use super::SubscriptionForm;
use crate::{
    address,
    i18n::Strings,
    markup,
    options::{EmailChannel, SmsChannel},
    text::FormString,
    theme::Palette,
};

/// One address that a form asks for.
pub(super) struct Field {
    pub kind: FieldKind,
    pub input: Entity<TextInput>,
    pub error: Option<FormString>,
    /// The server has taken the address, and only the other field is still open.
    pub registered: bool,
}

pub(super) enum FieldKind {
    Email(EmailChannel),
    Phone {
        channel: SmsChannel,
        /// Only if there is something to choose.
        country: Option<Entity<Select>>,
    },
}

impl Field {
    pub fn email(
        channel: EmailChannel,
        window: &mut Window,
        cx: &mut Context<SubscriptionForm>,
    ) -> Self {
        Self::new(FieldKind::Email(channel), window, cx)
    }

    pub fn phone(
        channel: SmsChannel,
        strings: &Strings<FormString>,
        window: &mut Window,
        cx: &mut Context<SubscriptionForm>,
    ) -> Self {
        let country = channel
            .countries
            .first()
            .filter(|_| channel.countries.len() > 1);
        let country = country.map(|first| {
            let options = channel.countries.iter().map(|country| {
                let label = format!("+{} {}", country.calling_code, country.name);
                SelectOption::new(country.code.clone(), label)
            });
            let select = cx.new(|cx| Select::new(options.collect(), window, cx));
            select.update(cx, |select, cx| {
                select.set_label(strings.get(FormString::Country), cx);
                select.set_selected(Some(&first.code), cx);
            });
            select
        });
        Self::new(FieldKind::Phone { channel, country }, window, cx)
    }

    fn new(kind: FieldKind, window: &mut Window, cx: &mut Context<SubscriptionForm>) -> Self {
        Self {
            kind,
            input: cx.new(|cx| TextInput::single_line(window, cx)),
            error: None,
            registered: false,
        }
    }

    pub fn id(&self) -> &'static str {
        match self.kind {
            FieldKind::Email(_) => "email",
            FieldKind::Phone { .. } => "phone",
        }
    }

    fn name(&self) -> FormString {
        match self.kind {
            FieldKind::Email(_) => FormString::EmailPlaceholder,
            FieldKind::Phone { .. } => FormString::PhonePlaceholder,
        }
    }

    /// The code in front of the field when there is only one country. The United States and
    /// Canada get none, as in the Web SDK.
    pub fn calling_code(&self) -> Option<SharedString> {
        match &self.kind {
            FieldKind::Phone { channel, .. } => match channel.countries.as_slice() {
                [country] if !country.is_north_american() => {
                    Some(format!("+{}", country.calling_code).into())
                }
                _ => None,
            },
            FieldKind::Email(_) => None,
        }
    }

    /// Whether there is a list of countries, which leaves no room for a button.
    pub fn has_country_choice(&self) -> bool {
        matches!(
            self.kind,
            FieldKind::Phone {
                country: Some(_),
                ..
            }
        )
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.input.read(cx).text().trim().is_empty()
    }

    /// The address as Airship takes it, or what is wrong with it.
    pub fn address(&self, cx: &App) -> Result<String, FormString> {
        let typed = self.input.read(cx).text();
        match &self.kind {
            FieldKind::Email(_) => address::email(typed).ok_or(FormString::InvalidEmail),
            FieldKind::Phone { channel, country } => {
                let chosen = country
                    .as_ref()
                    .and_then(|select| select.read(cx).selected());
                let country = match chosen {
                    Some(chosen) => channel.countries.iter().find(|c| c.code == chosen.value),
                    None => channel.countries.first(),
                };
                match country {
                    Some(country) => country.phone(typed),
                    None => address::phone(typed),
                }
                .ok_or(FormString::InvalidPhone)
            }
        }
    }

    /// Also puts the error into the name of the field, because GPUI cannot link the two.
    pub fn set_error(
        &mut self,
        error: Option<FormString>,
        strings: &Strings<FormString>,
        cx: &mut App,
    ) {
        self.error = error;
        let name = strings.get(self.name());
        let label = match error {
            Some(error) => format!("{name}. {}", markup::plain(&strings.get(error))).into(),
            None => name,
        };
        self.input
            .update(cx, |input, cx| input.set_label(label, cx));
    }

    pub fn set_disabled(&self, disabled: bool, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.set_disabled(disabled, cx));
        if let FieldKind::Phone {
            country: Some(country),
            ..
        } = &self.kind
        {
            country.update(cx, |country, cx| country.set_disabled(disabled, cx));
        }
    }

    pub fn clear(&mut self, strings: &Strings<FormString>, cx: &mut App) {
        self.registered = false;
        self.input.update(cx, |input, cx| input.set_text("", cx));
        self.set_error(None, strings, cx);
        self.set_disabled(false, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.focus_handle(cx), cx);
    }

    pub fn paint(
        &self,
        palette: Palette,
        radius: Pixels,
        strings: &Strings<FormString>,
        cx: &mut App,
    ) {
        let border = if self.error.is_some() {
            palette.error
        } else {
            palette.border
        };
        self.input.update(cx, |input, cx| {
            input.set_placeholder(strings.get(self.name()), cx);
            input.set_style(
                |style| boxed(style, palette).border_color(border).rounded(radius),
                cx,
            );
            input.set_focused_style(|style| style.border_color(palette.accent), cx);
            let colors = InputColors {
                placeholder: palette.muted,
                selection: palette.accent.opacity(0.3),
                caret: Some(palette.accent),
            };
            input.set_colors(colors, cx);
        });
        let FieldKind::Phone {
            country: Some(country),
            ..
        } = &self.kind
        else {
            return;
        };
        country.update(cx, |country, cx| {
            country.set_style(|style| boxed(style, palette).rounded(radius), cx);
            country.set_focused_style(|style| style.border_color(palette.accent), cx);
            let colors = SelectColors {
                placeholder: palette.muted,
                options: palette.field,
                options_border: palette.border,
                highlight: palette.accent.opacity(0.2),
            };
            country.set_colors(colors, cx);
        });
    }
}

fn boxed(style: gpui::StyleRefinement, palette: Palette) -> gpui::StyleRefinement {
    style
        .w_full()
        .px_3()
        .py(px(7.))
        .border_1()
        .border_color(palette.border)
        .bg(palette.field)
        .text_color(palette.text)
}
