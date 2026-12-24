use std::collections::HashSet;

use airship_ui::{Button, FocusScope, ImageState, RemoteImage, Scheme, Toggle, ToggleStyle};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Role, SharedString, StatefulInteractiveElement, Styled, Window, accesskit::Live, div,
    prelude::FluentBuilder, px, relative, text,
};

use super::{LoadFailure, Notice, PreferenceCenterView, Screen};
use crate::{
    rows::{AlertControl, Content, Control, Edges, Heading, ItemRow, Row},
    theme::PreferenceCenterColors,
};

const RETRY: SharedString = SharedString::new_static("retry");
const DISMISS: SharedString = SharedString::new_static("dismiss");

impl Render for PreferenceCenterView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.was_drawn {
            self.was_drawn = true;
            self.refresh(cx);
        }
        let scheme = self
            .theme
            .scheme
            .unwrap_or_else(|| Scheme::from(window.appearance()));
        let colors = scheme.pick(self.theme.light, self.theme.dark);
        let mut drawn = HashSet::new();

        let content = match (&self.screen, &self.ledger) {
            (Screen::Ready, Some(ledger)) => {
                let rows = self.rows(ledger, cx);
                drawn.extend(rows.iter().flat_map(Row::control_keys).cloned());
                self.reveal_focused(&rows, window);
                self.list(rows, &colors, cx)
            }
            (Screen::Failed(failure), _) => {
                drawn.insert(RETRY);
                let message = match failure {
                    LoadFailure::NotFound => self.text.not_found.clone(),
                    LoadFailure::Error(_) => self.text.load_failed.clone(),
                };
                self.failure(message, &colors, cx)
            }
            (Screen::Loading | Screen::Ready, _) => self.loading(&colors),
        };
        let notice = self.notice(&colors, cx);
        if notice.is_some() {
            drawn.insert(DISMISS);
        }
        self.keep_controls(&drawn, window, cx);

        div()
            .id(("airship-preference-center", cx.entity_id()))
            .track_focus(&self.focus)
            .focus_scope()
            .on_key_down(cx.listener(Self::scroll_by_key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.text)
            .when_some(self.theme.fonts.family.clone(), |root, family| {
                root.font_family(family)
            })
            .child(content)
            .children(notice)
            .children(self.dialog(&colors, window, cx))
    }
}

impl PreferenceCenterView {
    fn loading(&self, colors: &PreferenceCenterColors) -> AnyElement {
        self.centred()
            .id("loading")
            .role(Role::Status)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Polite))
            .text_color(colors.secondary_text)
            .child(text!(self.text.loading.clone()))
            .into_any_element()
    }

    fn failure(
        &mut self,
        message: SharedString,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focus = self.control_focus(&RETRY, cx);
        let retry = self
            .filled_button(RETRY, self.text.retry.clone(), colors)
            .focus_handle(&focus)
            .on_click(cx.listener(|view, _, _, cx| view.refresh(cx)));
        self.centred()
            .child(
                div()
                    .id("failure")
                    .role(Role::Alert)
                    .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
                    .max_w_full()
                    .child(text!(message)),
            )
            .child(retry)
            .into_any_element()
    }

    /// Something short in the middle of an otherwise empty view.
    fn centred(&self) -> Div {
        self.theme
            .fonts
            .body
            .on(div())
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .p(self.theme.spacing.page)
            .text_center()
    }

    /// Every row is a direct child, because GPUI can only scroll to those.
    fn list(
        &mut self,
        rows: Vec<Row>,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let max_width = self.theme.spacing.max_width;
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(ix, row)| {
                self.row(row, colors, cx)
                    .id(("row", ix))
                    .flex_none()
                    .w_full()
                    .max_w(max_width)
                    .into_any_element()
            })
            .collect();
        div()
            .id("rows")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .p(self.theme.spacing.page)
            .children(rows)
            .into_any_element()
    }

    fn row(&mut self, row: Row, colors: &PreferenceCenterColors, cx: &mut Context<Self>) -> Div {
        let fonts = &self.theme.fonts;
        let space = self.theme.spacing;
        match row {
            Row::Title(heading) => self
                .heading(heading, 1, colors.text, colors)
                .pb(space.section),
            Row::Break(label) => div().flex().pb(space.section).child(
                fonts
                    .label
                    .on(div())
                    .id("break")
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(label.clone())
                    .max_w_full()
                    .px(px(12.))
                    .py(px(4.))
                    .rounded(px(16.))
                    .bg(colors.break_background)
                    .text_color(colors.break_text)
                    .child(label),
            ),
            Row::SectionTitle(heading, edges) => {
                let heading = self.heading(heading, 2, colors.accent, colors);
                self.in_section(heading, edges, colors)
            }
            Row::Item(item, edges) => {
                let item = self.item(item, colors, cx);
                self.in_section(item, edges, colors)
            }
            Row::Empty => fonts
                .body
                .on(div())
                .py(space.section)
                .text_center()
                .text_color(colors.secondary_text)
                .child(text!(self.text.empty.clone())),
        }
    }

    /// Draws the part of the section's box that is around one row.
    fn in_section(&self, row: Div, edges: Edges, colors: &PreferenceCenterColors) -> Div {
        let space = self.theme.spacing;
        let part = div()
            .bg(colors.surface)
            .border_color(colors.divider)
            .when(edges.first, |part| part.rounded_t(space.corner_radius))
            .when(!edges.last, |part| part.border_b_1())
            .when(edges.last, |part| part.rounded_b(space.corner_radius))
            .child(row.px(space.item_x).py(space.item_y));
        div()
            .when(edges.last, |row| row.pb(space.section))
            .child(part)
    }

    fn heading(
        &self,
        heading: Heading,
        level: usize,
        color: gpui::Hsla,
        colors: &PreferenceCenterColors,
    ) -> Div {
        let fonts = &self.theme.fonts;
        let font = if level == 1 {
            fonts.title
        } else {
            fonts.section_title
        };
        div()
            .children(heading.name.map(|name| {
                font.on(div())
                    .id("heading")
                    .role(Role::Heading)
                    .aria_level(level)
                    .aria_label(name.clone())
                    .text_color(color)
                    .child(name)
            }))
            .children(heading.description.map(|description| {
                fonts
                    .body
                    .on(div())
                    .text_color(colors.secondary_text)
                    .child(text!(description))
            }))
    }

    fn item(
        &mut self,
        item: ItemRow,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> Div {
        let ItemRow { heading, content } = item;
        match content {
            Content::Switch(control) => div().child(self.switch(control, heading, colors, cx)),
            Content::Chips(chips) => {
                let chips: Vec<_> = chips
                    .into_iter()
                    .map(|chip| self.chip(chip, colors, cx))
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap(self.theme.spacing.chip)
                    .child(self.item_text(heading, colors))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(self.theme.spacing.chip)
                            .children(chips),
                    )
            }
            Content::Alert { icon, button } => {
                let icon = icon.and_then(|url| self.icon(url, cx));
                let button = button.map(|button| self.alert_button(button, colors, cx));
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(self.theme.spacing.item_x)
                    .children(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w(relative(0.6))
                            .flex()
                            .flex_col()
                            .items_start()
                            .gap(self.theme.spacing.chip)
                            .child(self.item_text(heading, colors))
                            .children(button),
                    )
            }
            Content::Addresses(addresses) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(self.theme.spacing.chip)
                .child(self.item_text(heading, colors))
                .children(self.addresses(addresses, colors, cx)),
        }
    }

    /// The name and description of an item, for the eye and for assistive technology.
    fn item_text(&self, heading: Heading, colors: &PreferenceCenterColors) -> Div {
        let fonts = &self.theme.fonts;
        div()
            .max_w_full()
            .children(
                heading
                    .name
                    .map(|name| fonts.item_title.on(div()).child(text!(name))),
            )
            .children(heading.description.map(|description| {
                fonts
                    .body
                    .on(div())
                    .text_color(colors.secondary_text)
                    .child(text!(description))
            }))
    }

    fn switch(
        &mut self,
        control: Control,
        heading: Heading,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> Toggle {
        let focus = self.control_focus(&control.key, cx);
        let size = self.theme.spacing.switch_height;
        let key = control.key.to_string();
        let description = heading.description.clone();
        Toggle::switch(control.key, control.on)
            .debug_selector(|| key)
            .aria_label(control.spoken)
            .when_some(description, |switch, text| switch.aria_description(text))
            .focus_handle(&focus)
            .toggle_style(ToggleStyle {
                size,
                ..toggle_style(colors)
            })
            .flex_row_reverse()
            .justify_between()
            .gap(self.theme.spacing.item_x)
            .w_full()
            .child(self.item_text(heading, colors).flex_1().min_w_0())
            .on_change(cx.listener(move |view, on: &bool, _, cx| {
                view.choose(control.toggle.clone(), *on, cx);
            }))
    }

    fn chip(
        &mut self,
        chip: Control,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> Toggle {
        let focus = self.control_focus(&chip.key, cx);
        let key = chip.key.to_string();
        let mark = px(20.);
        self.theme
            .fonts
            .label
            .on(Toggle::checkbox(chip.key, chip.on))
            .debug_selector(|| key)
            .aria_label(chip.spoken)
            .focus_handle(&focus)
            .toggle_style(ToggleStyle {
                size: mark,
                corner_radius: mark / 2.,
                ..toggle_style(colors)
            })
            .max_w_full()
            .pl(px(6.))
            .pr(px(14.))
            .py(px(5.))
            .border_1()
            .border_color(if chip.on {
                colors.accent
            } else {
                colors.control
            })
            .rounded(px(16.))
            .child(div().min_w_0().child(chip.label))
            .on_change(cx.listener(move |view, on: &bool, _, cx| {
                view.choose(chip.toggle.clone(), *on, cx);
            }))
    }

    fn alert_button(
        &mut self,
        control: AlertControl,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> Button {
        let AlertControl { key, button } = control;
        let focus = self.control_focus(&key, cx);
        self.filled_button(key.clone(), button.text.clone().into(), colors)
            .focus_handle(&focus)
            .when_some(button.content_description.clone(), |element, spoken| {
                element.aria_label(spoken)
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                view.run_actions(key.clone(), &button, cx);
            }))
    }

    pub(super) fn plain_button(
        &self,
        key: SharedString,
        label: SharedString,
        colors: &PreferenceCenterColors,
    ) -> Button {
        self.filled_button(key, label, colors)
            .border_1()
            .border_color(colors.accent)
            .bg(colors.surface)
            .text_color(colors.accent)
    }

    pub(super) fn filled_button(
        &self,
        key: SharedString,
        label: SharedString,
        colors: &PreferenceCenterColors,
    ) -> Button {
        let selector = key.to_string();
        self.theme
            .fonts
            .label
            .on(Button::new(key))
            .debug_selector(|| selector)
            .focus_ring(colors.text)
            .max_w_full()
            .px(px(16.))
            .py(px(6.))
            .rounded(px(16.))
            .bg(colors.accent)
            .text_color(colors.on_accent)
            .hover(|style| style.opacity(0.9))
            .active(|style| style.opacity(0.75))
            .child(text!(label))
    }

    /// The icon of an alert, or nothing if it cannot be loaded.
    fn icon(&mut self, url: SharedString, cx: &mut Context<Self>) -> Option<Div> {
        let image = match self.icons.get(&url) {
            Some(image) => image.clone(),
            None => {
                let image = self.load_icon(url.clone(), cx);
                self.icons.insert(url, image.clone());
                image
            }
        };
        let is_there = image.read(cx).state() != ImageState::Failed;
        is_there.then(|| {
            div()
                .flex_none()
                .size(self.theme.spacing.alert_icon)
                .child(image)
        })
    }

    fn load_icon(&self, url: SharedString, cx: &mut Context<Self>) -> Entity<RemoteImage> {
        let images = self.images.clone();
        let image = cx.new(|cx| {
            let mut image = RemoteImage::new(url, images, cx);
            image.set_style(|style| style.size_full(), cx);
            image
        });
        cx.subscribe(&image, |_, _, _, cx| cx.notify()).detach();
        image
    }

    fn notice(
        &mut self,
        colors: &PreferenceCenterColors,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let (message, names) = match self.notice.as_ref()? {
            Notice::SaveFailed(names) => (self.text.save_failed.clone(), names.join(", ")),
            Notice::ActionFailed => (self.text.action_failed.clone(), String::new()),
        };
        let focus = self.control_focus(&DISMISS, cx);
        let fonts = &self.theme.fonts;
        let space = self.theme.spacing;
        let words = div()
            .flex_1()
            .min_w_0()
            .child(text!(message))
            .when(!names.is_empty(), |words| {
                words.child(fonts.label.on(div()).child(text!(names)))
            });
        let dismiss = fonts
            .label
            .on(Button::new(DISMISS))
            .debug_selector(|| DISMISS.to_string())
            .focus_handle(&focus)
            .focus_ring(colors.on_error)
            .flex_none()
            .px(px(12.))
            .py(px(4.))
            .rounded(px(14.))
            .border_1()
            .border_color(colors.on_error)
            .hover(|style| style.opacity(0.85))
            .child(text!(self.text.dismiss.clone()))
            .on_click(cx.listener(|view, _, _, cx| view.dismiss_notice(cx)));
        Some(
            fonts
                .body
                .on(div())
                .id("notice")
                .role(Role::Alert)
                .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Assertive))
                .flex_none()
                .flex()
                .items_center()
                .gap(space.item_x)
                .px(space.page)
                .py(space.item_y)
                .bg(colors.error)
                .text_color(colors.on_error)
                .child(words)
                .child(dismiss),
        )
    }
}

fn toggle_style(colors: &PreferenceCenterColors) -> ToggleStyle {
    ToggleStyle {
        on: colors.accent,
        off: colors.surface,
        border: colors.control,
        mark: colors.on_accent,
        focus_ring: colors.accent,
        ..ToggleStyle::default()
    }
}
