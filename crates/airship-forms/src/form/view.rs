use airship_ui::{Button, FocusScope, Toggle, ToggleStyle};
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, accesskit::Live, div,
    prelude::FluentBuilder, px, text,
};

use super::{
    Phase, SubscriptionForm,
    field::{Field, FieldKind},
};
use crate::{
    FormSize, FormString, Part,
    markup::{self, Base, Html},
    theme::Skin,
};

impl Render for SubscriptionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.skin.palette();
        let form = div()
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
            .rounded(self.skin.theme.corner_radius)
            .when_some(self.skin.theme.font_family.clone(), |form, font| {
                form.font_family(font)
            });
        let form = self
            .skin
            .dress(Part::Form, form)
            .children(self.banner.clone());
        if self.is_complete() {
            form.child(self.success())
        } else {
            self.ask(form, cx)
        }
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

    pub(crate) fn skin(&self) -> &Skin {
        &self.skin
    }

    /// Nothing for a heading without words, as the web leaves out a heading it was not given.
    fn title(&self, part: Part) -> Option<Stateful<Div>> {
        let heading = self.heading();
        let name = markup::plain(&heading);
        if name.is_empty() {
            return None;
        }
        let title = div()
            .id("heading")
            .role(Role::Heading)
            .aria_label(name)
            .text_xl()
            .font_weight(FontWeight::SEMIBOLD);
        let title = self.skin.part(part, title)?;
        Some(title.child(self.html("heading-text", heading)))
    }

    fn success(&self) -> impl IntoElement {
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
            .children(self.title(Part::SuccessHeading))
            .children(message.and_then(|it| self.muted(Part::SuccessMessage, "success-text", it)))
    }

    /// Puts the questions into the box of the form.
    fn ask(&self, form: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let is_beside = self.size == FormSize::Small
            && matches!(self.fields.as_slice(), [field] if !field.has_country_choice());
        let submit = self.submit_button(cx);
        let (mut beside, below) = if is_beside {
            (submit, None)
        } else {
            (None, submit)
        };
        let fields = self.fields.iter();
        let fields: Vec<_> = fields.map(|it| self.field(it, beside.take())).collect();
        let terms_error = self.was_submitted && !self.accepts_terms;
        let terms_error = terms_error.then_some(FormString::TermsRequired);
        let footer = Some(self.strings.get(FormString::Footer)).filter(|it| !it.is_empty());
        form.children(self.title(Part::Heading))
            .children(fields)
            .children(self.terms(cx))
            .children(terms_error.and_then(|error| self.error("terms-error", error)))
            .children(below)
            .children(self.problem.and_then(|error| self.error("problem", error)))
            .children(footer.and_then(|footer| self.muted(Part::Footer, "footer", footer)))
    }

    fn field(&self, field: &Field, submit: Option<Button>) -> Stateful<Div> {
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
            .children(field.error.and_then(|error| self.error("error", error)))
    }

    fn terms(&self, cx: &mut Context<Self>) -> Option<Toggle> {
        let palette = self.skin.palette();
        let terms = Toggle::checkbox("terms", self.accepts_terms)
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
            }));
        let text = self.html("terms-text", self.terms.clone());
        let text = div().flex_1().min_w_0().mt(px(-2.)).child(text);
        Some(self.skin.part(Part::Terms, terms)?.child(text))
    }

    fn submit_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let palette = self.skin.palette();
        let submitting = matches!(self.phase, Phase::Submitting);
        let label = self.strings.get(if submitting {
            FormString::Submitting
        } else {
            FormString::Submit
        });
        let button = Button::new("submit")
            .debug_selector(|| "submit".into())
            .aria_label(markup::plain(&label))
            .disabled(submitting)
            .flex_none()
            .px_4()
            .py_2()
            .text_center()
            .font_weight(FontWeight::MEDIUM)
            .rounded(self.skin.theme.corner_radius)
            .bg(palette.accent)
            .text_color(palette.on_accent)
            .focus_ring(palette.text)
            .hover(self.skin.hovered(Part::HoveredSubmit, 0.9))
            .active(|style| style.opacity(0.75))
            .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx)));
        // A link inside a button would take the click from it.
        let label = Html::new("submit-text", label, Base::form(palette.accent), None);
        Some(self.skin.part(Part::Submit, button)?.child(label))
    }

    fn error(&self, id: &'static str, error: FormString) -> Option<Stateful<Div>> {
        let message = self.strings.get(error);
        let alert = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Alert)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
            .aria_label(markup::plain(&message))
            .text_color(self.skin.palette().error);
        let alert = self.skin.part(Part::Error, alert)?;
        Some(alert.child(self.html("error-text", message)))
    }

    fn muted(&self, part: Part, id: &'static str, text: SharedString) -> Option<Div> {
        let row = div().text_color(self.skin.palette().muted);
        Some(self.skin.part(part, row)?.child(self.html(id, text)))
    }

    fn html(&self, id: &'static str, markup: SharedString) -> Html {
        let base = Base::form(self.skin.palette().accent);
        Html::new(id, markup, base, Some(&self.environment.open_url))
    }
}
