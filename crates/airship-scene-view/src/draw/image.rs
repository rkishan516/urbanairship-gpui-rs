use std::sync::Arc;

use airship_layout::model::{
    CornerRadius, HorizontalPosition, Icon, ImageUrl, MediaFit, NodeId, Position, StackItem,
    VerticalPosition, View,
};
use airship_layout::scene::SceneEvent;
use airship_ui::{ImageFit, ImageState, RemoteImage};
use gpui::{
    AnyElement, Context, Entity, Role, SharedString, StyleRefinement, Subscription, div, prelude::*,
};

use super::glyph_room::GlyphRoom;
use super::{Frame, Name, filling, graphic, hugs, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Slot};

/// A remote image and how it sits in its box.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Picture {
    url: SharedString,
    fit: ImageFit,
    slot: Slot,
    alt: Option<SharedString>,
    /// Whether the page around it waits for the image.
    holds_page: bool,
}

impl Picture {
    /// A picture with a place of its own. Its position is not mirrored where text runs from
    /// right to left, as in the Web SDK.
    pub fn new(url: String, fit: MediaFit, position: Option<Position>) -> Self {
        Self::behind(url, fit, position, false)
    }

    /// A picture in the background of a view.
    pub fn behind(url: String, fit: MediaFit, position: Option<Position>, is_rtl: bool) -> Self {
        let position = position.unwrap_or(Position {
            horizontal: HorizontalPosition::Center,
            vertical: VerticalPosition::Center,
        });
        Self {
            url: url.into(),
            fit: match fit {
                // The Web SDK makes no difference between the two.
                MediaFit::CenterInside | MediaFit::Center => ImageFit::Contain,
                MediaFit::CenterCrop => ImageFit::Cover,
                MediaFit::Stretch => ImageFit::Fill,
                MediaFit::FitCrop => ImageFit::Crop {
                    x: style::across(position.horizontal, is_rtl),
                    y: style::down(position.vertical),
                },
            },
            slot: Slot::FILL,
            alt: None,
            holds_page: false,
        }
    }

    pub fn filling(mut self, corners: CornerRadius) -> Self {
        self.slot = Slot::FILL.with_corners(corners);
        self
    }

    pub fn in_slot(mut self, slot: Slot) -> Self {
        self.slot = slot;
        self
    }

    pub fn holding_page(mut self) -> Self {
        self.holds_page = true;
        self
    }

    fn style(&self, style: StyleRefinement) -> StyleRefinement {
        self.slot.apply(style::round(style, self.slot.corners))
    }
}

pub(crate) struct RetainedImage {
    entity: Entity<RemoteImage>,
    picture: Picture,
    _loaded: Subscription,
}

impl SceneView {
    pub(super) fn draw_picture(
        &mut self,
        key: (NodeId, usize),
        picture: Picture,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let image = self.kept_image(key, &picture, cx);
        if picture.holds_page {
            if image.read(cx).state() != ImageState::Loading {
                if self.held_media.remove(&key.0) {
                    self.later.push(SceneEvent::MediaReady(key.0));
                }
            } else if self.held_media.insert(key.0) {
                self.later.push(SceneEvent::MediaLoading(key.0));
            }
        }
        image.into_any_element()
    }

    /// The image of a picture, for what draws it in its own way.
    pub(super) fn kept_image(
        &mut self,
        key: (NodeId, usize),
        picture: &Picture,
        cx: &mut Context<Self>,
    ) -> Entity<RemoteImage> {
        let kept = self.images.get(&key).map(|it| &it.picture);
        if kept != Some(picture) {
            self.keep_picture(key, picture, cx);
        }
        self.images[&key].entity.clone()
    }

    fn keep_picture(&mut self, key: (NodeId, usize), picture: &Picture, cx: &mut Context<Self>) {
        let kept = self.images.get(&key);
        let same_url = kept.is_some_and(|kept| kept.picture.url == picture.url);
        let loaded = (!same_url).then(|| self.services.loaded_image(&picture.url, cx));
        let url = picture.url.clone();
        let entity = match (loaded.flatten(), kept) {
            (Some(image), _) => {
                let loader = self.services.image_loader();
                cx.new(|cx| RemoteImage::loaded(url, image, loader, cx))
            }
            (None, Some(kept)) => kept.entity.clone(),
            (None, None) => {
                let loader = self.services.image_loader();
                cx.new(|cx| RemoteImage::new(url, loader, cx))
            }
        };
        entity.update(cx, |image, cx| {
            image.set_url(picture.url.clone(), cx);
            image.set_fit(picture.fit, cx);
            image.set_alt(picture.alt.clone().unwrap_or_default(), cx);
            image.set_style(|style| picture.style(style), cx);
        });
        let node = key.0;
        let holds_page = picture.holds_page;
        let loaded = cx.subscribe(&entity, move |this, _, _, cx| {
            // An image that failed must not hold the page forever.
            if holds_page && this.held_media.remove(&node) {
                this.apply_soon(SceneEvent::MediaReady(node), cx);
            }
            cx.notify();
        });
        self.images.insert(
            key,
            RetainedImage {
                entity,
                picture: picture.clone(),
                _loaded: loaded,
            },
        );
    }

    fn picture_of(&self, image: &ImageUrl) -> Picture {
        let url = self.state.image_url(image).to_owned();
        Picture::new(url, image.media_fit, image.position)
    }

    /// An image over or under others. The Web SDK applies its scale to the height only, and
    /// ignores one above 1.
    fn draw_stacked_image(
        &mut self,
        key: (NodeId, usize),
        image: &ImageUrl,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut slot = Slot::FILL;
        slot.height = Extent::Part(image.scale.unwrap_or(1.).clamp(0., 1.) as f32);
        let picture = self.picture_of(image).in_slot(slot);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .child(self.draw_picture(key, picture, cx))
            .into_any_element()
    }

    /// The Web SDK ignores the scale of such an image.
    pub(super) fn draw_button_image(
        &mut self,
        node: NodeId,
        image: &ImageUrl,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picture = self.picture_of(image).in_slot(slot);
        self.draw_picture((node, 0), picture, cx)
    }

    /// Images, icons and shapes over each other.
    pub(super) fn draw_stack(
        &mut self,
        node: NodeId,
        items: &[StackItem],
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = graphic::DEFAULT_SIDE;
        let mut stack = filling(slot)
            .apply(div())
            .relative()
            .when(hugs(slot.width), |stack| stack.min_w(side))
            .when(hugs(slot.height), |stack| stack.min_h(side));
        let mut layers = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match item {
                StackItem::ImageUrl(image) => {
                    stack = stack.children(flush(node, index, &mut layers));
                    stack = stack.child(self.draw_stacked_image((node, index), image, cx));
                }
                StackItem::Icon { icon } => {
                    layers.push(graphic::Layer::Glyph(graphic::glyph(icon, &self.state)));
                }
                StackItem::Shape { shape } => layers.push(graphic::shape(shape, &self.state)),
            }
        }
        stack
            .children(flush(node, items.len(), &mut layers))
            .into_any_element()
    }

    pub(super) fn draw_stack_image(
        &mut self,
        view: &View,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = self.state.stack_items(view.id).to_vec();
        let stack = self.draw_stack(view.id, &items, slot, cx);
        let frame = Frame::column(vec![stack]).with_role(Role::Image);
        self.frame(view, slot, frame, cx)
    }

    pub(super) fn draw_icon(
        &mut self,
        view: &Arc<View>,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = self.state.icon(view.id).cloned();
        let icon = icon.map(|icon| self.draw_glyph(view.id, &icon, slot));
        let frame = Frame::column(icon.into_iter().collect()).with_role(Role::Image);
        self.frame(view, slot, frame, cx)
    }

    pub(super) fn draw_glyph(&self, node: NodeId, icon: &Icon, slot: Slot) -> AnyElement {
        let mut glyph = graphic::glyph(icon, &self.state);
        let has_free_side = hugs(slot.width) || hugs(slot.height);
        let room = has_free_side.then(|| GlyphRoom::new(slot, glyph.scale));
        if hugs(slot.height) {
            // Its scale is in the height.
            glyph.scale = 1.;
        }
        let glyph = graphic::Layer::Glyph(glyph);
        filling(slot)
            .apply(div())
            .relative()
            .children(room)
            .child(graphic::stack(part_id(node, "icon"), vec![glyph]))
            .into_any_element()
    }

    /// The picture of a `media` view.
    pub(super) fn draw_media_image(
        &mut self,
        view: &View,
        picture: Picture,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut picture = picture.in_slot(self.inside(view, slot)).holding_page();
        if !view.common.accessibility_hidden {
            picture.alt = self.description(view.id);
        }
        let image = self.draw_picture((view.id, 0), picture, cx);
        let mut frame = Frame::column(vec![image]).with_role(Role::Image);
        // The image inside carries the name.
        frame.name = Name::Inside;
        self.frame(view, slot, frame, cx)
    }
}

/// The shapes and icons that go below the next image.
fn flush(node: NodeId, index: usize, layers: &mut Vec<graphic::Layer>) -> Option<AnyElement> {
    if layers.is_empty() {
        return None;
    }
    let id = (part_id(node, "stack"), index.to_string());
    Some(graphic::stack(id, std::mem::take(layers)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cropped_picture_keeps_the_part_that_the_layout_names() {
        let position = |horizontal, vertical| {
            Some(Position {
                horizontal,
                vertical,
            })
        };
        let crop = |horizontal, vertical| {
            let position = position(horizontal, vertical);
            Picture::new(String::new(), MediaFit::FitCrop, position).fit
        };
        let behind = |horizontal, is_rtl| {
            let position = position(horizontal, VerticalPosition::Top);
            Picture::behind(String::new(), MediaFit::FitCrop, position, is_rtl).fit
        };
        use {HorizontalPosition as H, VerticalPosition as V};
        let at = |x, y| ImageFit::Crop { x, y };
        assert_eq!(crop(H::Start, V::Top), at(0., 0.));
        assert_eq!(crop(H::Center, V::Center), at(0.5, 0.5));
        assert_eq!(crop(H::End, V::Bottom), at(1., 1.));
        assert_eq!(behind(H::Start, false), at(0., 0.));
        assert_eq!(behind(H::Start, true), at(1., 0.));
        assert_eq!(behind(H::End, true), at(0., 0.));
    }
}
