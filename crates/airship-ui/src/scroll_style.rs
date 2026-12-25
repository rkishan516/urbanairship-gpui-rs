use gpui::Hsla;

/// How much room a scroll bar takes, like `scrollbar-width` in CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarWidth {
    /// 15 pixels.
    #[default]
    Auto,
    /// 10 pixels.
    Thin,
    /// No bar and no room for one. The content still scrolls.
    None,
}

/// The colours of a scroll bar, like `scrollbar-color` in CSS.
///
/// Under the pointer and while it is pressed, the thumb gets a colour of its own that stands out
/// from both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarColors {
    /// The part that moves, and the arrows at the two ends.
    pub thumb: Hsla,
    /// What lies behind it. A transparent colour shows the content there.
    pub track: Hsla,
}
