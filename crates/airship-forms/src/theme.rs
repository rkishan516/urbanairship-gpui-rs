use std::{collections::HashMap, rc::Rc};

use airship_ui::Scheme;
use gpui::{
    Display, Hsla, Pixels, Refineable, SharedString, StyleRefinement, Styled, Window, px, rgb,
    transparent_black,
};

/// How the views of this crate look, in light and in dark windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub light: Palette,
    pub dark: Palette,
    /// Always use these colours. `None` follows the window.
    pub scheme: Option<Scheme>,
    /// Defaults to the font around the view.
    pub font_family: Option<SharedString>,
    pub corner_radius: Pixels,
    /// The styles of single parts. [`Theme::style`] adds to them.
    pub parts: PartStyles,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Hsla,
    pub text: Hsla,
    /// Placeholders and secondary text.
    pub muted: Hsla,
    /// Buttons, links and focus rings.
    pub accent: Hsla,
    /// Text on the accent colour.
    pub on_accent: Hsla,
    /// The background of input fields.
    pub field: Hsla,
    pub border: Hsla,
    pub error: Hsla,
}

/// A part of a form, a modal or a prompt that [`Theme::style`] reaches.
///
/// The parts in a state, such as [`Part::HoveredSubmit`], come on top of the part itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The box around everything, before and after the user signs up.
    Form,
    Banner,
    Heading,
    /// A text field and the choice of a country.
    Field,
    FocusedField,
    /// The checkbox and its text.
    Terms,
    Submit,
    HoveredSubmit,
    /// What is wrong with a field, the terms or the registration.
    Error,
    Footer,
    SuccessHeading,
    SuccessMessage,
    /// What a modal covers the window with. Its background has to be a plain colour, and its
    /// padding keeps the panel off the edges.
    Backdrop,
    /// The box in a modal that holds the form and scrolls it. It has the background, the border,
    /// the corners and the shadow of [`Part::Form`] unless it gets its own.
    Panel,
    /// The cross of a modal.
    Close,
    HoveredClose,
    /// The box of a prompt with two buttons.
    Alert,
    Logo,
    Title,
    Message,
    /// The row that holds the two buttons.
    Buttons,
    Accept,
    HoveredAccept,
    Deny,
    HoveredDeny,
    /// The round button of a prompt. Its text colour is the colour of the icon.
    Bell,
    HoveredBell,
}

/// What [`Theme::style`] changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartStyles {
    light: HashMap<Part, StyleRefinement>,
    dark: HashMap<Part, StyleRefinement>,
}

impl Theme {
    /// Changes how one part looks, as a rule in the style sheet of a web page would.
    ///
    /// `change` gets every method of [`Styled`](gpui::Styled) and wins over the rest of the
    /// theme. It runs at once, for light and for dark. A second call for a part adds to the first.
    ///
    /// ```
    /// use airship_forms::{Part, Theme};
    /// use gpui::{Styled, px, rgb};
    ///
    /// let theme = Theme::default()
    ///     .style(Part::Form, |form, _| form.p(px(16.)).gap(px(8.)))
    ///     .style(Part::Submit, |button, scheme| {
    ///         button.rounded_full().bg(rgb(scheme.pick(0x0f766e, 0x5eead4)))
    ///     })
    ///     .style(Part::Footer, |footer, _| footer.hidden());
    /// ```
    pub fn style(
        mut self,
        part: Part,
        change: impl Fn(StyleRefinement, Scheme) -> StyleRefinement,
    ) -> Self {
        let PartStyles { light, dark } = &mut self.parts;
        for (styles, scheme) in [(light, Scheme::Light), (dark, Scheme::Dark)] {
            let style = styles.entry(part).or_default();
            *style = change(std::mem::take(style), scheme);
        }
        self
    }

    /// Moves the box of the form to the panel of a modal. On the form it would scroll, and the
    /// edge of the panel would cut off its corners.
    pub(crate) fn for_modal(mut self) -> Self {
        let PartStyles { light, dark } = &mut self.parts;
        for (styles, palette) in [(light, self.light), (dark, self.dark)] {
            let mut panel = StyleRefinement::default()
                .bg(palette.background)
                .rounded(self.corner_radius);
            let form = styles.entry(Part::Form).or_default();
            panel.refine(&StyleRefinement {
                background: form.background.clone(),
                border_color: form.border_color,
                border_style: form.border_style,
                border_widths: form.border_widths.clone(),
                corner_radii: form.corner_radii.clone(),
                box_shadow: form.box_shadow.clone(),
                ..StyleRefinement::default()
            });
            *form = std::mem::take(form)
                .bg(transparent_black())
                .border_0()
                .rounded_none()
                .shadow_none();
            let own = styles.entry(Part::Panel).or_default();
            panel.refine(own);
            *own = panel;
        }
        self
    }
}

/// A theme in the scheme of a window.
#[derive(Clone)]
pub(crate) struct Skin {
    pub theme: Rc<Theme>,
    pub scheme: Scheme,
}

impl Skin {
    pub fn new(theme: Rc<Theme>, window: &Window) -> Self {
        let scheme = theme
            .scheme
            .unwrap_or_else(|| Scheme::from(window.appearance()));
        Self { theme, scheme }
    }

    pub fn palette(&self) -> Palette {
        self.scheme.pick(self.theme.light, self.theme.dark)
    }

    /// What a button looks like under the pointer, for [`Button::hover`](airship_ui::Button).
    pub fn hovered(
        &self,
        part: Part,
        opacity: f32,
    ) -> impl FnOnce(StyleRefinement) -> StyleRefinement + use<> {
        let hovered = self.dress(part, StyleRefinement::default().opacity(opacity));
        move |_| hovered
    }

    /// Like [`Skin::dress`], and nothing for a part that the app hides. GPUI would go on
    /// stopping at a hidden button when the user presses tab.
    pub fn part<E: Styled>(&self, part: Part, element: E) -> Option<E> {
        let mut element = self.dress(part, element);
        (element.style().display != Some(Display::None)).then_some(element)
    }

    /// Puts the style that the app gave a part on top of the one that `element` has.
    pub fn dress<E: Styled>(&self, part: Part, mut element: E) -> E {
        let PartStyles { light, dark } = &self.theme.parts;
        if let Some(style) = self.scheme.pick(light, dark).get(&part) {
            element.style().refine(style);
        }
        element
    }
}

impl Default for Theme {
    fn default() -> Self {
        let color = |hex| rgb(hex).into();
        Self {
            light: Palette {
                background: color(0xffffff),
                text: color(0x0f172a),
                muted: color(0x475569),
                accent: color(0x1d4ed8),
                on_accent: color(0xffffff),
                field: color(0xffffff),
                border: color(0x64748b),
                error: color(0xb91c1c),
            },
            dark: Palette {
                background: color(0x1e293b),
                text: color(0xf1f5f9),
                muted: color(0xcbd5e1),
                accent: color(0x93c5fd),
                on_accent: color(0x0f172a),
                field: color(0x0f172a),
                border: color(0x94a3b8),
                error: color(0xfca5a5),
            },
            scheme: None,
            font_family: None,
            corner_radius: px(8.),
            parts: PartStyles::default(),
        }
    }
}
