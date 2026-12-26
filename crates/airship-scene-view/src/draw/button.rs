use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use airship_layout::model::{Button, ButtonContent, ButtonImage, ButtonLayoutRole, View, ViewKind};
use airship_layout::scene::SceneEvent;
use airship_ui::{Reach, RingLayer, is_covered, round_clip};
use gpui::{AnyElement, ClickEvent, Context, StyleRefinement, Window, div, prelude::*, px, white};

use super::label::WordsOf;
use super::{Frame, Name, hugs, part_id};
use crate::scene_view::SceneView;
use crate::style::Slot;

/// The room around the text of a button that is as large as its text.
const PADDING: f32 = 12.;
/// How strong the Web SDK shows a control that takes no input.
pub(super) const OFF: f32 = 0.38;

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
                self.fill_label_button(&mut frame, label, slot, inside, window, cx);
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
                let ring = RingLayer::default();
                frame.children.push(ring.element().into_any_element());
                frame.ring_layer = Some(ring);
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
                (frame.children, frame.ring_layer) =
                    self.draw_below_content(view.id, backgrounds, content, inside, cx);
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

    /// Makes a control that takes no input as pale as the Web SDK does. It fades a
    /// button as one picture, in which a label or an image lies on white.
    pub(super) fn fade_if_off(
        &self,
        element: airship_ui::Button,
        view: &View,
        slot: Slot,
    ) -> airship_ui::Button {
        let ViewKind::Button(button) = &view.kind else {
            return match self.state.is_enabled(view.id) {
                true => element,
                false => element.fade_as_one(OFF, slot.behind),
            };
        };
        let is_enabled = self.state.is_enabled(view.id);
        let element = match button.content {
            // The Web SDK has two boxes for it. The outer one keeps to the height that the layout
            // gives it, and the inner one, which has the border, grows with its words. Both have the
            // fill, but the outer one is white if the button takes no input.
            ButtonContent::Label { .. } => {
                let outer = match is_enabled {
                    true => self.fill(view),
                    false => Some(white()),
                };
                let height = self.height_around_button();
                element.when_some(outer, |element, fill| element.on_box(fill, height))
            }
            ButtonContent::Image { .. } if !is_enabled => element.bg(white()),
            _ => element,
        };
        match is_enabled {
            true => element,
            false => element.fade_as_one(OFF, slot.behind),
        }
    }

    fn fill_label_button(
        &mut self,
        frame: &mut Frame,
        view: &Arc<View>,
        slot: Slot,
        inside: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let padded = |mut layout: StyleRefinement| {
            if hugs(slot.width) {
                layout = layout.px(px(PADDING));
            }
            if hugs(slot.height) {
                layout = layout.py(px(PADDING));
            }
            layout
        };
        let ViewKind::Label(label) = &view.kind else {
            frame.layout = padded(frame.layout.clone());
            frame.name = Name::Else(self.spoken(view));
            frame.children.extend(self.draw(view, inside, window, cx));
            return;
        };
        if !self.state.is_visible(view.id) {
            frame.layout = padded(frame.layout.clone());
            return;
        }
        let content = self.state.label(view.id, label);
        let text = self.words(&content.refs, content.text);
        let mut layout = self.words_layout(content.appearance, slot, cx);
        if self.takes_over_centring(view.id, content.appearance) {
            layout = layout.text_center();
        }
        frame.name = Name::Else(self.plain(view.id, &content, &text));
        let words = self.draw_words(view.id, &content, &text, slot, WordsOf::Button, cx);
        let has_tap = self.state.is_tappable(view.id);
        if !has_tap && !self.has_look(view) {
            frame.layout = padded(layout);
            frame.children = words;
            return;
        }
        // The look and the tap are those of the box of the words, inside the room around them.
        let mut area = div().children(words);
        area.style().refine(&layout);
        frame.layout = padded(frame.layout.clone());
        if hugs(slot.height) {
            // Words that are higher than the button stand out above and below.
            area = area.flex_none();
        }
        let area = self.dress(area, view, inside);
        let area = if has_tap {
            let node = view.id;
            let reach = Rc::new(OnceCell::<Reach>::new());
            frame.reach = Some(reach.clone());
            let tap = cx.listener(move |this, event: &ClickEvent, window, cx| {
                let is_on_button = match event {
                    ClickEvent::Mouse(click) => reach.get().is_some_and(|it| {
                        it.contains(click.down.position) && it.contains(click.up.position)
                    }),
                    _ => true,
                };
                if is_on_button && !is_covered(window) {
                    this.click(node, event, false, SceneEvent::Tapped(node), window, cx);
                }
            });
            round_clip(area.id(part_id(node, "view")).on_click(tap)).into_any_element()
        } else {
            round_clip(area).into_any_element()
        };
        // The padding of a button can be higher than the button. GPUI has the middle of the room
        // inside too far up then, but not that of a box in it.
        frame.children = vec![match hugs(slot.height) {
            true => div()
                .flex()
                .flex_col()
                .flex_grow_1()
                .flex_shrink_1()
                .min_h_0()
                .justify_center()
                .child(area)
                .into_any_element(),
            false => area,
        }];
    }
}
