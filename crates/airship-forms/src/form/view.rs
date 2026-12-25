use airship_ui::{Button, FocusScope, Toggle, ToggleStyle};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, accesskit::Live, div,
    prelude::FluentBuilder, px, text,
};

use super::{
    Phase, SubscriptionForm,
    field::{Field, FieldKind},
};
use crate::{
    FormSize, FormString, Palette,
    markup::{self, Base},
};

/// What a form is drawn with.
#[derive(Clone, Copy)]
struct Look {
    palette: Palette,
    /// What the texts start from.
    text: Base,
    heading: Base,
}

impl Render for SubscriptionForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let rem = window.rem_size();
        // The sizes of `text_sm`, `text_base` and `text_xl`.
        let text = Base::form(
            match self.size {
                FormSize::Small => rem * 0.875,
                FormSize::Large => rem,
            },
            palette.accent,
        );
        let look = Look {
            palette,
            text,
            heading: text.with_size(rem * 1.25),
        };
        let content = if self.is_complete() {
            self.success(look).into_any_element()
        } else {
            self.questions(look, cx).into_any_element()
        };
        div()
            .id("subscription-form")
            .role(Role::Form)
            .aria_label(self.name())
            .track_focus(&self.focus)
            .focus_scope()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .bg(palette.background)
            .text_color(palette.text)
            .map(|form| match self.size {
                FormSize::Small => form.text_sm(),
                FormSize::Large => form.text_base(),
            })
            .rounded(self.theme.corner_radius)
            .when_some(self.theme.font_family.clone(), |form, font| {
                form.font_family(font)
            })
            .children(self.banner.clone())
            .child(content)
    }
}

impl SubscriptionForm {
    /// What assistive technology calls the form: its heading, or its button if it has none.
    pub(crate) fn name(&self) -> SharedString {
        let heading = markup::plain(&self.heading());
        if heading.is_empty() {
            markup::plain(&self.strings.get(FormString::Submit))
        } else {
            heading
        }
    }

    fn heading(&self) -> SharedString {
        self.strings.get(if self.is_complete() {
            FormString::SuccessHeading
        } else {
            FormString::Heading
        })
    }

    pub(crate) fn string(&self, string: FormString) -> SharedString {
        self.strings.get(string)
    }

    pub(crate) fn palette(&self) -> Palette {
        self.palette
    }

    /// Nothing for a heading without words, as the web leaves out a heading it was not given.
    fn title(&self, look: Look) -> Option<Stateful<Div>> {
        let heading = self.heading();
        let name = markup::plain(&heading);
        (!name.is_empty()).then(|| {
            div()
                .id("heading")
                .role(Role::Heading)
                .aria_label(name)
                .text_xl()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(self.html("heading-text", &heading, &look.heading))
        })
    }

    fn success(&self, look: Look) -> impl IntoElement {
        let confirms = self.fields.iter().any(|field| {
            let FieldKind::Email(channel) = &field.kind else {
                return false;
            };
            field.registered && channel.is_double_opt_in()
        });
        let given = |string| Some(self.strings.get(string)).filter(|text| !text.is_empty());
        let message = given(FormString::ConfirmMessage)
            .filter(|_| confirms)
            .or_else(|| given(FormString::SuccessMessage));
        let said = message.as_deref().map(markup::plain);
        div()
            .id("success")
            .debug_selector(|| "success".into())
            .role(Role::Status)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Polite))
            .aria_label(said.unwrap_or_else(|| self.name()))
            .flex()
            .flex_col()
            .gap_2()
            .children(self.title(look))
            .children(message.map(|message| {
                div().text_color(look.palette.muted).child(self.html(
                    "success-text",
                    &message,
                    &look.text,
                ))
            }))
    }

    fn questions(&self, look: Look, cx: &mut Context<Self>) -> impl IntoElement {
        let submit = self.submit_button(look, cx);
        let shares_row = self.size == FormSize::Small
            && matches!(self.fields.as_slice(), [field] if !field.has_country_choice());
        let (beside, below) = if shares_row {
            (Some(submit), None)
        } else {
            (None, Some(submit))
        };
        let mut beside = beside;
        let fields = self
            .fields
            .iter()
            .map(|field| self.field(field, beside.take(), look).into_any_element());
        let fields: Vec<AnyElement> = fields.collect();
        let terms_error = self.was_submitted && !self.accepts_terms;
        let footer = self.strings.get(FormString::Footer);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(self.title(look))
            .children(fields)
            .child(self.terms(look, cx))
            .children(
                terms_error.then(|| self.error("terms-error", FormString::TermsRequired, look)),
            )
            .children(below)
            .children(
                self.problem
                    .map(|problem| self.error("problem", problem, look)),
            )
            .when(!footer.is_empty(), |form| {
                form.child(
                    div()
                        .text_color(look.palette.muted)
                        .child(self.html("footer", &footer, &look.text)),
                )
            })
    }

    fn field(&self, field: &Field, submit: Option<Button>, look: Look) -> impl IntoElement {
        let id = field.id();
        let country = match &field.kind {
            FieldKind::Phone { country, .. } => country.clone(),
            FieldKind::Email(_) => None,
        };
        div()
            .id(id)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(country.map(|country| {
                        div()
                            .debug_selector(|| "country".into())
                            .flex_none()
                            .w(px(160.))
                            .child(country)
                    }))
                    .children(field.calling_code().map(|code| text!(code)))
                    .child(
                        div()
                            .debug_selector(move || id.into())
                            .flex_1()
                            .min_w_0()
                            .child(field.input.clone()),
                    )
                    .children(submit),
            )
            .children(field.error.map(|error| self.error("error", error, look)))
    }

    fn terms(&self, look: Look, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = look.palette;
        Toggle::checkbox("terms", self.accepts_terms)
            .debug_selector(|| "terms".into())
            .aria_label(markup::plain(&self.terms))
            .items_start()
            .disabled(self.is_submitting())
            .focus_handle(&self.terms_focus)
            .toggle_style(ToggleStyle {
                size: px(18.),
                on: palette.accent,
                off: palette.field,
                border: palette.border,
                mark: palette.on_accent,
                focus_ring: palette.accent,
                corner_radius: px(4.),
            })
            .on_change(cx.listener(|form, accepts: &bool, _, cx| {
                form.accepts_terms = *accepts;
                form.edited(None, cx);
            }))
            .child(div().flex_1().min_w_0().mt(px(-2.)).child(self.html(
                "terms-text",
                &self.terms,
                &look.text,
            )))
    }

    fn submit_button(&self, look: Look, cx: &mut Context<Self>) -> Button {
        let palette = look.palette;
        let submitting = matches!(self.phase, Phase::Submitting);
        let label = self.strings.get(if submitting {
            FormString::Submitting
        } else {
            FormString::Submit
        });
        Button::new("submit")
            .debug_selector(|| "submit".into())
            .aria_label(markup::plain(&label))
            .disabled(submitting)
            .flex_none()
            .px_4()
            .py_2()
            .text_center()
            .font_weight(gpui::FontWeight::MEDIUM)
            .rounded(self.theme.corner_radius)
            .bg(palette.accent)
            .text_color(palette.on_accent)
            .focus_ring(palette.text)
            .hover(|style| style.opacity(0.9))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)))
            // A link inside a button would take the click from it.
            .child(markup::draw("submit-text", &label, &look.text, None))
    }

    fn error(&self, id: &'static str, error: FormString, look: Look) -> Stateful<Div> {
        let message = self.strings.get(error);
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Alert)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
            .aria_label(markup::plain(&message))
            .text_color(look.palette.error)
            .child(self.html("error-text", &message, &look.text))
    }

    /// Draws a text that the web puts into the page as HTML. Its links open.
    fn html(&self, id: &'static str, markup: &str, base: &Base) -> Div {
        markup::draw(id, markup, base, Some(&self.environment.open_url))
    }
}
