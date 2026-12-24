//! What GPUI has no element for. The host draws it, or a plain replacement
//! leads to it.

use airship_layout::model::{CustomView, Media, MediaType, View, WebView};
use airship_ui::Button;
use gpui::{
    AnyElement, AnyView, Context, FontWeight, MouseButton, SharedString, Window, div, hsla,
    prelude::*, px, white,
};

use super::image::Picture;
use super::{Frame, Name, filling, hugs, part_id};
use crate::event::SceneViewEvent;
use crate::scene_view::SceneView;
use crate::services::{HostNeed, HostView, VideoPlayer};
use crate::style::Slot;

pub(crate) enum Hosted {
    Requested,
    Drawn(AnyView),
    Refused,
}

const VIDEO_RATIO: f32 = 16. / 9.;

/// The height of a page or a view of the host when the layout gives none.
const PAGE_HEIGHT: f32 = 320.;

impl SceneView {
    pub(super) fn draw_media(
        &mut self,
        view: &View,
        media: &Media,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let url = self.state.media_url(view.id, media).to_owned();
        if media.media_type == MediaType::Image {
            let picture = Picture::new(url, media.media_fit, media.position, self.is_rtl());
            return self.draw_media_image(view, picture, slot, cx);
        }
        let options = media.video.clone().unwrap_or_default();
        let mut slot = slot;
        if hugs(slot.height) && slot.aspect_ratio.is_none() {
            let ratio = options.aspect_ratio.filter(|ratio| *ratio > 0.);
            slot.aspect_ratio = Some(ratio.map_or(VIDEO_RATIO, |ratio| ratio as f32));
        }
        let player = VideoPlayer {
            scene: cx.weak_entity(),
            url: url.clone(),
            media_type: media.media_type,
            options,
            is_background: false,
            node: view.id,
        };
        let need = HostNeed::Video(media.media_type);
        let content = self.draw_hosted(view, need, HostView::Video(player), window, cx);
        let content = content.unwrap_or_else(|| {
            let words = self.words(&["ua_watch_video"], "Watch video");
            self.draw_way_out(view, url, words, slot, cx)
        });
        self.frame_host(view, content, slot, cx)
    }

    pub(super) fn draw_web_view(
        &mut self,
        view: &View,
        web: &WebView,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let url = web.url.clone();
        let page = HostView::Web { url: url.clone() };
        let content = self.draw_hosted(view, HostNeed::WebView, page, window, cx);
        let content = content.unwrap_or_else(|| {
            let words = self.words(&["ua_open_in_browser"], "Open in browser");
            self.draw_way_out(view, url, words, slot, cx)
        });
        self.frame_host(view, content, slot, cx)
    }

    pub(super) fn draw_custom_view(
        &mut self,
        view: &View,
        custom: &CustomView,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let need = HostNeed::CustomView(&custom.name);
        let wanted = HostView::Custom {
            name: custom.name.clone(),
            properties: custom.properties.clone(),
        };
        let content = self.draw_hosted(view, need, wanted, window, cx);
        let content = content.unwrap_or_else(|| div().into_any_element());
        let mut frame = Frame::column(vec![content]);
        frame.layout = frame.layout.overflow_hidden();
        self.frame(view, slot, frame, cx)
    }

    fn frame_host(
        &mut self,
        view: &View,
        content: AnyElement,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut frame = Frame::column(vec![content]);
        frame.layout = frame.layout.overflow_hidden();
        if hugs(slot.height) && slot.aspect_ratio.is_none() {
            frame.layout = frame.layout.h(px(PAGE_HEIGHT));
        }
        // The content has a name of its own.
        frame.name = Name::Inside;
        self.frame(view, slot, frame, cx)
    }

    /// The view of the host, or nothing if the host has none. The host makes it
    /// after this frame, so that it may read the scene.
    fn draw_hosted(
        &mut self,
        view: &View,
        need: HostNeed<'_>,
        wanted: HostView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match self.hosted.get(&view.id) {
            Some(Hosted::Drawn(hosted)) => {
                return Some(div().size_full().child(hosted.clone()).into_any_element());
            }
            Some(Hosted::Requested) => return Some(div().size_full().into_any_element()),
            Some(Hosted::Refused) => return None,
            None => {}
        }
        if !self.services.provides(need) {
            self.hosted.insert(view.id, Hosted::Refused);
            return None;
        }
        self.hosted.insert(view.id, Hosted::Requested);
        let node = view.id;
        let services = self.services.clone();
        let scene = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            if scene.upgrade().is_none() {
                return;
            }
            let hosted = match services.host_view(wanted, window, cx) {
                Some(view) => Hosted::Drawn(view),
                None => Hosted::Refused,
            };
            scene
                .update(cx, |scene, cx| {
                    scene.hosted.insert(node, hosted);
                    cx.notify();
                })
                .ok();
        });
        Some(div().size_full().into_any_element())
    }

    /// A button that opens in the browser what cannot be shown here.
    fn draw_way_out(
        &self,
        view: &View,
        url: String,
        words: SharedString,
        slot: Slot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = match self.description(view.id) {
            Some(description) => format!("{words}: {description}").into(),
            None => words.clone(),
        };
        let button = Button::new(part_id(view.id, "way_out"))
            .debug_selector(|| "way_out".into())
            .aria_label(name)
            .focus_ring(self.focus_ring())
            .relative()
            .max_w_full()
            .px_4()
            .py_2()
            .rounded_full()
            .bg(white())
            .text_color(hsla(0.61, 0.3, 0.12, 1.))
            .text_size(px(14. * self.text_scale() as f32))
            .font_weight(FontWeight::MEDIUM)
            .hover(|style| style.opacity(0.9))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::take_press))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(SceneViewEvent::OpenUrl(url.clone()));
            }))
            .child(words);
        let slot = filling(slot).with_corners(self.inner_corners(view, slot));
        crate::style::round(div(), slot.corners)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_2()
            .bg(hsla(0.61, 0.2, 0.2, 1.))
            .child(button)
            .into_any_element()
    }
}
