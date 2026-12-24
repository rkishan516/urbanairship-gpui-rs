use airship_ui::{Button, FocusScope, RichText, Toggle, ToggleStyle};
use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, accesskit::Live, div,
    prelude::FluentBuilder, px, text,
};

use super::{
    Phase, SubscriptionForm,
    field::{Field, FieldKind},
};
use crate::{FormSize, FormString, Palette, markup};

impl Render for SubscriptionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let content = if self.is_complete() {
            self.success(palette).into_any_element()
        } else {
            self.questions(palette, cx).into_any_element()
        };
        div()
            .id("subscription-form")
            .role(Role::Form)
            .aria_label(self.heading())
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
    pub(crate) fn heading(&self) -> SharedString {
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

    fn title(&self) -> Stateful<Div> {
        let heading = self.heading();
        div()
            .id("heading")
            .role(Role::Heading)
            .aria_label(heading.clone())
            .text_xl()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(heading)
    }

    fn success(&self, palette: Palette) -> impl IntoElement {
        let confirms = self.fields.iter().any(|field| {
            let FieldKind::Email(channel) = &field.kind else {
                return false;
            };
            field.registered && channel.is_double_opt_in()
        });
        let message = self.strings.get(if confirms {
            FormString::ConfirmMessage
        } else {
            FormString::SuccessMessage
        });
        div()
            .id("success")
            .debug_selector(|| "success".into())
            .role(Role::Status)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Polite))
            .aria_label(message.clone())
            .flex()
            .flex_col()
            .gap_2()
            .child(self.title())
            .child(div().text_color(palette.muted).child(message))
    }

    fn questions(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let submit = self.submit_button(palette, cx);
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
            .map(|field| self.field(field, beside.take(), palette).into_any_element());
        let fields: Vec<AnyElement> = fields.collect();
        let terms_error = self.was_submitted && !self.accepts_terms;
        let footer = self.strings.get(FormString::Footer);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.title())
            .children(fields)
            .child(self.terms(palette, cx))
            .children(
                terms_error.then(|| self.error("terms-error", FormString::TermsRequired, palette)),
            )
            .children(below)
            .children(
                self.problem
                    .map(|problem| self.error("problem", problem, palette)),
            )
            .when(!footer.is_empty(), |form| {
                form.child(div().text_color(palette.muted).child(self.rich_text(
                    "footer",
                    &footer,
                    palette.accent,
                )))
            })
    }

    fn field(&self, field: &Field, submit: Option<Button>, palette: Palette) -> impl IntoElement {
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
            .children(field.error.map(|error| self.error("error", error, palette)))
    }

    fn terms(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let label = markup::plain(&markup::parse(&self.terms, palette.accent));
        Toggle::checkbox("terms", self.accepts_terms)
            .debug_selector(|| "terms".into())
            .aria_label(label)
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
            .child(div().flex_1().min_w_0().mt(px(-2.)).child(self.rich_text(
                "terms-text",
                &self.terms,
                palette.accent,
            )))
    }

    fn submit_button(&self, palette: Palette, cx: &mut Context<Self>) -> Button {
        let submitting = matches!(self.phase, Phase::Submitting);
        let label = self.strings.get(if submitting {
            FormString::Submitting
        } else {
            FormString::Submit
        });
        Button::new("submit")
            .debug_selector(|| "submit".into())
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
            .child(text!(label))
    }

    fn error(&self, id: &'static str, error: FormString, palette: Palette) -> Stateful<Div> {
        let message = self.strings.get(error);
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Alert)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
            .aria_label(message.clone())
            .text_color(palette.error)
            .child(message)
    }

    fn rich_text(&self, id: &'static str, markup: &str, link_color: Hsla) -> RichText {
        let open_url = self.environment.open_url.clone();
        RichText::new(id, markup::parse(markup, link_color))
            .focus_ring(link_color)
            .on_link(move |link, _, cx| open_url(link, cx))
    }
}
