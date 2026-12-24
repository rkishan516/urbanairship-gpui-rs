//! The looks of the demo.

use airship_gpui::ui::{Button, Scheme, TextInput, Toggle, ToggleStyle};
use futures::{Stream, StreamExt};
use gpui::{
    AppContext, Context, Div, Entity, Focusable, FontWeight, Hsla, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px, rgb, text,
};

pub const MONOSPACE: &str = if cfg!(windows) {
    "Consolas"
} else if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "monospace"
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub page: Hsla,
    pub panel: Hsla,
    pub sunken: Hsla,
    pub line: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub good: Hsla,
    pub bad: Hsla,
}

impl Palette {
    pub fn of(window: &Window) -> Self {
        Scheme::from(window.appearance()).pick(Self::light(), Self::dark())
    }

    pub fn light() -> Self {
        let hex = |hex| rgb(hex).into();
        Self {
            page: hex(0xf3f6f7),
            panel: hex(0xffffff),
            sunken: hex(0xe8eef0),
            line: hex(0xcfd9dd),
            text: hex(0x12262d),
            muted: hex(0x51656d),
            accent: hex(0x0b6777),
            on_accent: hex(0xffffff),
            good: hex(0x1b6e3c),
            bad: hex(0xb3261e),
        }
    }

    pub fn dark() -> Self {
        let hex = |hex| rgb(hex).into();
        Self {
            page: hex(0x0f191d),
            panel: hex(0x17252a),
            sunken: hex(0x0b1417),
            line: hex(0x2e4148),
            text: hex(0xe6eff1),
            muted: hex(0x9fb3ba),
            accent: hex(0x5cc4d4),
            on_accent: hex(0x06222a),
            good: hex(0x74d79a),
            bad: hex(0xffa79f),
        }
    }
}

pub fn button(label: impl Into<SharedString>, palette: Palette) -> Button {
    let label = label.into();
    Button::new(label.clone())
        .flex_none()
        .px_3()
        .py(px(6.))
        .rounded_md()
        .border_1()
        .border_color(palette.line)
        .bg(palette.panel)
        .text_color(palette.text)
        .focus_ring(palette.accent)
        .hover(move |style| style.bg(palette.sunken))
        .active(move |style| style.border_color(palette.accent))
        .aria_label(label.clone())
        .child(label)
}

/// The main thing to do in a section.
pub fn primary(label: impl Into<SharedString>, palette: Palette) -> Button {
    button(label, palette)
        .border_color(palette.accent)
        .bg(palette.accent)
        .text_color(palette.on_accent)
        .hover(|style| style.opacity(0.88))
}

pub fn switch(label: impl Into<SharedString>, is_on: bool, palette: Palette) -> Toggle {
    let label = label.into();
    Toggle::switch(label.clone(), is_on)
        .toggle_style(toggle_style(palette))
        .aria_label(label.clone())
        .child(label)
}

pub fn radio(label: impl Into<SharedString>, is_on: bool, palette: Palette) -> Toggle {
    let label = label.into();
    Toggle::radio(label.clone(), is_on)
        .toggle_style(toggle_style(palette))
        .aria_label(label.clone())
        .child(label)
}

fn toggle_style(palette: Palette) -> ToggleStyle {
    ToggleStyle {
        size: px(18.),
        on: palette.accent,
        off: palette.sunken,
        border: palette.muted,
        mark: palette.on_accent,
        focus_ring: palette.accent,
        ..ToggleStyle::default()
    }
}

pub fn section(title: &'static str, hint: &'static str, palette: Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(palette.line)
        .bg(palette.panel)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(id = title, title)),
                )
                .child(
                    div()
                        .text_color(palette.muted)
                        .child(text!(id = hint, hint)),
                ),
        )
}

pub fn row() -> Div {
    div().flex().flex_wrap().items_end().gap_2()
}

/// A name and what it is right now.
pub fn fact(name: &'static str, value: impl Into<SharedString>, palette: Palette) -> Div {
    div()
        .flex()
        .gap_3()
        .child(
            div()
                .flex_none()
                .w(px(130.))
                .text_color(palette.muted)
                .child(name),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(text!(id = SharedString::from(name), value)),
        )
}

pub fn input<V: 'static>(
    label: &'static str,
    value: &str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::single_line(window, cx);
        input.set_label(label, cx);
        input.set_text(value, cx);
        input.set_style(|style| style.px_2().py(px(6.)), cx);
        input
    })
}

/// An input under its label.
pub fn field<V>(
    label: &'static str,
    input: &Entity<TextInput>,
    window: &Window,
    cx: &Context<V>,
) -> Div {
    let palette = Palette::of(window);
    let is_focused = input.focus_handle(cx).is_focused(window);
    let border = if is_focused {
        palette.accent
    } else {
        palette.line
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(150.))
        .child(div().text_color(palette.muted).text_xs().child(label))
        .child(
            div()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(palette.page)
                .child(input.clone()),
        )
}

pub fn code(text: impl Into<SharedString>, palette: Palette) -> impl IntoElement {
    div()
        .p_3()
        .rounded_md()
        .bg(palette.sunken)
        .font_family(MONOSPACE)
        .text_xs()
        .child(text.into())
}

/// Draws the view again whenever the stream has something new.
pub fn follow<V: 'static, T: 'static>(
    mut changes: impl Stream<Item = T> + Unpin + 'static,
    cx: &Context<V>,
) {
    cx.spawn(async move |view, cx| {
        while changes.next().await.is_some() {
            if view.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
    .detach();
}
