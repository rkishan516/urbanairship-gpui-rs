use airship_ui::{FocusRing, Scheme, ScrollbarColors, ScrollbarWidth};

/// How scenes look where a web page would decide it with a stylesheet of its own.
///
/// The default is a page without styles. Start from it and change what should differ.
///
/// It has no font: text without a family takes the one that the app sets around the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostStyle {
    pub scrollbar_width: ScrollbarWidth,
    /// `None` for the grey bar of a page without styles. It is the same in the dark scheme.
    pub scrollbar_colors: Option<ScrollbarColors>,
    /// The ring of what is a `<button>` in the Web SDK: image buttons, buttons with a layout
    /// inside, and the layouts that work as a checkbox, a radio button or a toggle. Label
    /// buttons, links and form controls keep [`FocusRing::Auto`].
    pub button_focus_ring: FocusRing,
    /// Whether people can select the text of labels. They can always select what they type, and
    /// never the text of a label button.
    pub selectable_text: bool,
    /// Whether scenes are light or dark. `None` for what the window is when a scene opens. Read
    /// only then, so a change counts for the next scene.
    pub scheme: Option<Scheme>,
}

impl Default for HostStyle {
    fn default() -> Self {
        Self {
            scrollbar_width: Default::default(),
            scrollbar_colors: None,
            button_focus_ring: Default::default(),
            selectable_text: true,
            scheme: None,
        }
    }
}
