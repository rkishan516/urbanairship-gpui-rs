use airship_layout::model::{Button, ButtonContent, ButtonImage, ButtonLayoutRole, View, ViewKind};
use gpui::{AnyElement, Context, Window, prelude::*, px};

use super::label::WordsOf;
use super::{Frame, Name, hugs};
use crate::scene_view::SceneView;
use crate::style::Slot;

/// The room around the text of a button that is as large as its text.
const PADDING: f32 = 12.;

impl SceneView {
    pub(super) fn draw_button(
        &mut self,
        view: &View,
        button: &Button,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inside = self.inside(view, slot);
        let mut frame = Frame::column(Vec::new());
        match &button.content {
            ButtonContent::Label { label } => {
                self.fill_label_button(&mut frame, label, slot, cx);
            }
            ButtonContent::Image { .. } => {
                let image = self.state.button_image(view.id).cloned();
                frame.children.extend(image.map(|image| match image {
                    ButtonImage::Url(url) => self.draw_button_image(view.id, &url, inside, cx),
                    ButtonImage::Icon(icon) => self.draw_glyph(view.id, &icon, inside),
                }));
                frame.children.extend(self.add_blank(view.id));
            }
            ButtonContent::Stack { .. } => {
                let items = self.state.stack_items(view.id).to_vec();
                frame
                    .children
                    .push(self.draw_stack(view.id, &items, inside, cx));
                frame.children.extend(self.add_blank(view.id));
            }
            ButtonContent::Layout {
                view: content,
                accessibility_role,
                backgrounds,
            } => {
                self.add_line_break(view.id);
                frame.children = self.draw_backdrops(view.id, backgrounds, inside, cx);
                frame
                    .children
                    .extend(self.draw(content, inside, window, cx));
                if *accessibility_role != Some(ButtonLayoutRole::Container) {
                    frame.name = Name::Else(self.spoken(content));
                }
            }
        }
        self.frame(view, slot, frame, cx)
    }

    fn fill_label_button(
        &mut self,
        frame: &mut Frame,
        view: &View,
        slot: Slot,
        cx: &mut Context<Self>,
    ) {
        let ViewKind::Label(label) = &view.kind else {
            return;
        };
        if !self.state.is_visible(view.id) {
            return;
        }
        let content = self.state.label(view.id, label);
        let text = self.words(&content.refs, content.text);
        let mut layout = self.words_layout(content.appearance, cx);
        if hugs(slot.width) {
            layout = layout.px(px(PADDING));
        }
        if hugs(slot.height) {
            layout = layout.py(px(PADDING));
        }
        frame.layout = layout;
        frame.name = Name::Else(self.plain(view.id, &content, &text));
        frame.children = self.draw_words(view.id, &content, &text, slot, WordsOf::Button, cx);
    }
}
