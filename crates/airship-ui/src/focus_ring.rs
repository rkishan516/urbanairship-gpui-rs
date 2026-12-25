use gpui::{Hsla, Pixels, px};

/// What shows that a control has the keyboard focus, like `outline` in CSS.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum FocusRing {
    /// The ring that a browser draws by itself: nearly black, with a white line around it.
    #[default]
    Auto,
    /// A line that follows the corners of the control.
    Solid {
        width: Pixels,
        color: Hsla,
        /// From the edge of the control to the line. A negative offset puts the line inside.
        offset: Pixels,
    },
    /// Nothing. People who use the keyboard can then not see where they are.
    None,
}

/// A line of two pixels with a gap of one pixel.
impl From<Hsla> for FocusRing {
    fn from(color: Hsla) -> Self {
        Self::Solid {
            width: px(2.),
            color,
            offset: px(1.),
        }
    }
}
