use airship_ui::{Button, FocusScope, Toggle, ToggleStyle};
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, accesskit::Live, div,
    prelude::FluentBuilder, px, text,
};

use super::{FormField, SubscriptionForm};
use crate::{FormSize, FormString, Html, Part, theme::Skin};

impl Render for SubscriptionForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.skin.palette();
        let form = div()
            .id("subscription-form")
            .role(Role::Form)
            .aria_label(self.name())
            .track_focus(&self.focus)
            .focus_scope();
        if let Some(view) = &self.view {
            return form.child(view.draw(self, window, cx));
        }
        let form = form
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
        let heading = self.heading().plain();
        if heading.is_empty() {
            self.text(FormString::Submit).plain()
        } else {
            heading
        }
    }

    fn heading(&self) -> Html {
        self.text(if self.is_complete() {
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
        let name = heading.plain();
        if name.is_empty() {
            return None;
        }
        let title = div()
            .id("heading")
            .role(Role::Heading)
            .aria_label(name)
            .text_xl()
            .font_weight(FontWeight::SEMIBOLD);
        Some(self.skin.part(part, title)?.child(heading))
    }

    fn success(&self) -> impl IntoElement {
        let message = self.success_message();
        let said = message.as_ref().map(Html::plain);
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
            .children(message.and_then(|message| self.muted(Part::SuccessMessage, message)))
    }

    /// Puts the questions into the box of the form.
    fn ask(&self, form: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        // A list of countries leaves no room for the button.
        let is_beside = self.size == FormSize::Small
            && self.fields.len() == 1
            && self.fields().all(|field| field.country().is_none());
        let submit = self.submit_button(cx);
        let (mut beside, below) = if is_beside {
            (submit, None)
        } else {
            (None, submit)
        };
        let fields = self.fields().map(|it| self.row(&it, beside.take()));
        let fields: Vec<_> = fields.collect();
        let alert = |id, message: Option<Html>| message.and_then(|it| self.alert(id, it));
        let footer = Some(self.text(FormString::Footer)).filter(|it| !it.is_empty());
        form.children(self.title(Part::Heading))
            .children(fields)
            .children(self.checkbox(cx))
            .children(alert("terms-error", self.terms_error()))
            .children(below)
            .children(alert("problem", self.problem()))
            .children(footer.and_then(|footer| self.muted(Part::Footer, footer)))
    }

    fn row(&self, field: &FormField<'_>, submit: Option<Button>) -> Stateful<Div> {
        let id = field.id();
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
                    .children(field.country().map(|country| {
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
                            .child(field.input()),
                    )
                    .children(submit),
            )
            .children(field.error().and_then(|error| self.alert("error", error)))
    }

    fn checkbox(&self, cx: &mut Context<Self>) -> Option<Toggle> {
        let palette = self.skin.palette();
        let terms = Toggle::checkbox("terms", self.accepts_terms())
            .debug_selector(|| "terms".into())
            .aria_label(self.terms().plain())
            .items_start()
            .disabled(self.is_submitting())
            .focus_handle(self.terms_focus())
            .toggle_style(ToggleStyle {
                size: px(18.),
                on: palette.accent,
                off: palette.field,
                border: palette.border,
                mark: palette.on_accent,
                focus_ring: palette.accent,
                corner_radius: px(4.),
            })
            .on_change(cx.listener(|form, accepts, _, cx| form.set_accepts_terms(*accepts, cx)));
        let text = div().flex_1().min_w_0().mt(px(-2.)).child(self.terms());
        Some(self.skin.part(Part::Terms, terms)?.child(text))
    }

    fn submit_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let palette = self.skin.palette();
        let label = self.text(if self.is_submitting() {
            FormString::Submitting
        } else {
            FormString::Submit
        });
        let button = Button::new("submit")
            .debug_selector(|| "submit".into())
            .aria_label(label.plain())
            .disabled(self.is_submitting())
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
        Some(self.skin.part(Part::Submit, button)?.child(label))
    }

    fn alert(&self, id: &'static str, message: Html) -> Option<Stateful<Div>> {
        let alert = div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Alert)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
            .aria_label(message.plain())
            .text_color(self.skin.palette().error);
        Some(self.skin.part(Part::Error, alert)?.child(message))
    }

    fn muted(&self, part: Part, text: Html) -> Option<Div> {
        let row = div().text_color(self.skin.palette().muted);
        Some(self.skin.part(part, row)?.child(text))
    }
}
