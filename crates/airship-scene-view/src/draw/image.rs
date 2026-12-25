use std::sync::Arc;

use airship_layout::model::{
    CornerRadius, HorizontalPosition, Icon, ImageUrl, MediaFit, NodeId, Position, StackItem,
    VerticalPosition, View,
};
use airship_layout::scene::SceneEvent;
use airship_ui::{ImageFit, ImageState, RemoteImage};
use gpui::{
    AnyElement, Context, Entity, Role, SharedString, StyleRefinement, Subscription, div,
    prelude::*, px,
};

use super::{Frame, Name, filling, graphic, hugs, part_id};
use crate::scene_view::SceneView;
use crate::style::{self, Extent, Slot};

/// A remote image and how it sits in its box.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Picture {
    url: SharedString,
    /// `None` shows the image in its natural size.
    fit: Option<ImageFit>,
    slot: Slot,
    alt: Option<SharedString>,
    /// Whether the page around it waits for the image.
    holds_page: bool,
}

impl Picture {
    pub fn new(url: String, fit: MediaFit, position: Option<Position>, is_rtl: bool) -> Self {
        let position = position.unwrap_or(Position {
            horizontal: HorizontalPosition::Center,
            vertical: VerticalPosition::Center,
        });
        Self {
            url: url.into(),
            fit: match fit {
                MediaFit::CenterInside => Some(ImageFit::Contain),
                MediaFit::CenterCrop => Some(ImageFit::Cover),
                MediaFit::FitCrop => Some(ImageFit::Crop {
                    x: style::across(position.horizontal, is_rtl),
                    y: style::down(position.vertical),
                }),
                MediaFit::Center => None,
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
        let is_natural = self.fit.is_none() && self.slot.height.is_known();
        let style = style::round(style, self.slot.corners);
        if is_natural {
            return style.flex_none().max_w(px(f32::MAX));
        }
        self.slot.apply(style)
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
        let kept = self.images.get(&key).map(|it| &it.picture);
        if kept != Some(&picture) {
            self.keep_picture(key, &picture, cx);
        }
        let image = self.images[&key].entity.clone();
        if picture.holds_page {
            if image.read(cx).state() != ImageState::Loading {
                if self.held_media.remove(&key.0) {
                    self.later.push(SceneEvent::MediaReady(key.0));
                }
            } else if self.held_media.insert(key.0) {
                self.later.push(SceneEvent::MediaLoading(key.0));
            }
        }
        let is_natural = picture.fit.is_none() && picture.slot.height.is_known();
        if is_natural {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(image)
                .into_any_element();
        }
        image.into_any_element()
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
            image.set_fit(picture.fit.unwrap_or_default(), cx);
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

    /// An image that a layout refers to by URL, as part of a stack or a button.
    fn draw_image_url(
        &mut self,
        key: (NodeId, usize),
        image: &ImageUrl,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let url = self.state.image_url(image).to_owned();
        let picture = Picture::new(url, image.media_fit, image.position, self.is_rtl());
        let scale = image.scale.unwrap_or(1.).clamp(0., 1.) as f32;
        if scale == 1. || hugs(slot.height) {
            return self.draw_picture(key, picture.in_slot(slot), cx);
        }
        let mut part = Slot::FILL;
        part.width = Extent::Part(scale);
        part.height = Extent::Part(scale);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(self.draw_picture(key, picture.in_slot(part), cx))
            .into_any_element()
    }

    pub(super) fn draw_button_image(
        &mut self,
        node: NodeId,
        image: &ImageUrl,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.draw_image_url((node, 0), image, slot, cx)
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
                    let image = self.draw_image_url((node, index), image, Slot::FILL, cx);
                    stack = stack.child(div().absolute().inset_0().child(image));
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
        let glyph = graphic::Layer::Glyph(graphic::glyph(icon, &self.state));
        let default = graphic::default_size();
        filling(slot)
            .apply(div())
            .relative()
            .when(hugs(slot.width), |area| area.min_w(default.width))
            .when(hugs(slot.height), |area| area.min_h(default.height))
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
