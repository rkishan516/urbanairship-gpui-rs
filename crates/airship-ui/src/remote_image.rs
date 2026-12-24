use std::{rc::Rc, sync::Arc, time::Duration};

use futures::future::BoxFuture;
use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, Image, ImageFormat, IntoElement, Pixels,
    Render, RenderImage, Role, SMOOTH_SVG_SCALE_FACTOR, SharedString, Size, StyleRefinement,
    Subscription, SvgRenderer, Task, Window, canvas, div, point, prelude::*, px, size,
};

/// Fetches the bytes of an image. The entity polls the future on GPUI's
/// executor, so a loader that needs tokio has to spawn there itself.
pub type ImageLoader =
    Arc<dyn Fn(String) -> BoxFuture<'static, gpui::Result<Vec<u8>>> + Send + Sync>;

/// How an image fills its box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ImageFit {
    /// The whole image, centred.
    #[default]
    Contain,
    /// Fills the box and crops the middle of the image.
    Cover,
    /// Fills the box without keeping the proportions.
    Fill,
    /// Fills the box and crops the image at a fixed place: 0 keeps the left or top
    /// edge, 1 the right or bottom one.
    Crop { x: f32, y: f32 },
}

impl ImageFit {
    /// Where the whole image goes so that `area` shows the wanted part of it.
    fn place(self, area: Bounds<Pixels>, image: Size<Pixels>) -> Bounds<Pixels> {
        if image.width <= px(0.) || image.height <= px(0.) {
            return area;
        }
        let across = area.size.width / image.width;
        let down = area.size.height / image.height;
        let (scale, x, y) = match self {
            ImageFit::Fill => return area,
            ImageFit::Contain => (across.min(down), 0.5, 0.5),
            ImageFit::Cover => (across.max(down), 0.5, 0.5),
            ImageFit::Crop { x, y } => (across.max(down), x.clamp(0., 1.), y.clamp(0., 1.)),
        };
        let scaled = size(image.width * scale, image.height * scale);
        let spare = area.size - scaled;
        Bounds::new(
            area.origin + point(spare.width * x, spare.height * y),
            scaled,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageState {
    Loading,
    Ready,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteImageEvent {
    Loaded,
    /// The bytes could not be fetched or decoded.
    Failed(SharedString),
}

enum Load {
    Loading { _task: Task<()> },
    Ready(Picture),
    Failed,
}

struct Picture {
    image: Arc<RenderImage>,
    natural_size: Size<Pixels>,
    frame: usize,
    /// Shows the next frame of an animation. Only drawing sets it, so an image
    /// that is not on screen stands still.
    next_frame: Option<Task<()>>,
}

type Placeholder = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// An image that loads its bytes through the caller.
///
/// PNG, JPEG, WebP, GIF and SVG are recognised by their content, and animations
/// play. The decoded image lives as long as the entity.
///
/// Size the box with [`set_style`](Self::set_style). With only a width, or none,
/// the height follows the proportions of the image.
pub struct RemoteImage {
    url: SharedString,
    loader: ImageLoader,
    load: Load,
    fit: ImageFit,
    alt: Option<SharedString>,
    style: StyleRefinement,
    loading: Option<Placeholder>,
    fallback: Option<Placeholder>,
    _release: Subscription,
}

impl EventEmitter<RemoteImageEvent> for RemoteImage {}

impl RemoteImage {
    /// Starts to load `url` right away.
    pub fn new(url: impl Into<SharedString>, loader: ImageLoader, cx: &mut Context<Self>) -> Self {
        let url = url.into();
        Self {
            load: Self::start(&url, &loader, cx),
            url,
            loader,
            fit: ImageFit::default(),
            alt: None,
            style: StyleRefinement::default(),
            loading: None,
            fallback: None,
            _release: cx.on_release(Self::free),
        }
    }

    pub fn state(&self) -> ImageState {
        match self.load {
            Load::Loading { .. } => ImageState::Loading,
            Load::Ready(_) => ImageState::Ready,
            Load::Failed => ImageState::Failed,
        }
    }

    /// The size at which one image pixel is one logical pixel, once loaded.
    pub fn natural_size(&self) -> Option<Size<Pixels>> {
        match &self.load {
            Load::Ready(picture) => Some(picture.natural_size),
            Load::Loading { .. } | Load::Failed => None,
        }
    }

    /// Shows another image. Does nothing if `url` is the current one.
    pub fn set_url(&mut self, url: impl Into<SharedString>, cx: &mut Context<Self>) {
        let url = url.into();
        if url != self.url {
            self.url = url;
            self.reload(cx);
        }
    }

    /// Loads the image again, for example after a failure.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.free(cx);
        self.load = Self::start(&self.url, &self.loader, cx);
        cx.notify();
    }

    pub fn set_fit(&mut self, fit: ImageFit, cx: &mut Context<Self>) {
        self.fit = fit;
        cx.notify();
    }

    /// The text that assistive technology reads instead of the image.
    pub fn set_alt(&mut self, alt: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.alt = Some(alt.into());
        cx.notify();
    }

    /// Replaces the style of the box. Its corner radii also clip the image.
    pub fn set_style(
        &mut self,
        style: impl FnOnce(StyleRefinement) -> StyleRefinement,
        cx: &mut Context<Self>,
    ) {
        self.style = style(StyleRefinement::default());
        cx.notify();
    }

    /// What to show in the box while the image loads. Nothing by default.
    pub fn set_loading(
        &mut self,
        element: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.loading = Some(Rc::new(element));
        cx.notify();
    }

    /// What to show in the box if the image fails to load. Nothing by default.
    pub fn set_fallback(
        &mut self,
        element: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut Context<Self>,
    ) {
        self.fallback = Some(Rc::new(element));
        cx.notify();
    }

    fn start(url: &SharedString, loader: &ImageLoader, cx: &mut Context<Self>) -> Load {
        let bytes = loader(url.to_string());
        let svg = cx.svg_renderer();
        let task = cx.spawn(async move |this, cx| {
            let result = async {
                let bytes = bytes.await?;
                cx.background_spawn(async move { decode(bytes, svg) }).await
            }
            .await;
            this.update(cx, |this, cx| this.finish(result, cx)).ok();
        });
        Load::Loading { _task: task }
    }

    fn finish(&mut self, result: gpui::Result<Picture>, cx: &mut Context<Self>) {
        match result {
            Ok(picture) => {
                self.load = Load::Ready(picture);
                cx.emit(RemoteImageEvent::Loaded);
            }
            Err(error) => {
                self.load = Load::Failed;
                cx.emit(RemoteImageEvent::Failed(format!("{error:#}").into()));
            }
        }
        cx.notify();
    }

    /// Takes the image out of the texture atlas of every window.
    fn free(&mut self, cx: &mut App) {
        if let Load::Ready(picture) = std::mem::replace(&mut self.load, Load::Failed) {
            cx.drop_image(picture.image, None);
        }
    }

    fn animate(&mut self, cx: &mut Context<Self>) {
        let still = cx.reduce_motion();
        let Load::Ready(picture) = &mut self.load else {
            return;
        };
        if still || picture.image.frame_count() < 2 || picture.next_frame.is_some() {
            return;
        }
        // Browsers slow frames without a delay down the same way.
        let delay = match Duration::from(picture.image.delay(picture.frame)) {
            delay if delay <= Duration::from_millis(10) => Duration::from_millis(100),
            delay => delay,
        };
        picture.next_frame = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                if let Load::Ready(picture) = &mut this.load {
                    picture.frame = (picture.frame + 1) % picture.image.frame_count();
                    picture.next_frame = None;
                    cx.notify();
                }
            })
            .ok();
        }));
    }
}

impl Render for RemoteImage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.animate(cx);
        let mut root = div()
            .id("image")
            .role(Role::Image)
            .when_some(self.alt.clone(), |root, alt| root.aria_label(alt))
            .relative()
            .overflow_hidden();
        root.style().refine(&self.style);
        let picture = match &self.load {
            Load::Ready(picture) => picture,
            Load::Loading { .. } => {
                let element = self.loading.clone().map(|element| element(window, cx));
                return root.children(element);
            }
            Load::Failed => {
                let element = self.fallback.clone().map(|element| element(window, cx));
                return root.children(element);
            }
        };

        let natural = picture.natural_size;
        let style = root.style();
        if style.size.height.is_none() && style.aspect_ratio.is_none() {
            if style.size.width.is_none() {
                style.size.width = Some(natural.width.into());
                style
                    .max_size
                    .width
                    .get_or_insert(gpui::relative(1.).into());
            }
            style.aspect_ratio = Some(natural.width / natural.height);
        }
        let corners = style.corner_radii.clone();
        let (image, frame, fit) = (picture.image.clone(), picture.frame, self.fit);
        root.child(
            canvas(
                |_, _, _| {},
                move |area: Bounds<Pixels>, _, window, _| {
                    let mut rounded = gpui::Style::default();
                    rounded.corner_radii.refine(&corners);
                    let radii = rounded
                        .corner_radii
                        .to_pixels(window.rem_size())
                        .clamp_radii_for_quad_size(area.size);
                    // An image that does not fit in the atlas is left out.
                    window
                        .paint_image(area, fit.place(area, natural), radii, image, frame, false)
                        .ok();
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }
}

fn decode(bytes: Vec<u8>, svg: SvgRenderer) -> gpui::Result<Picture> {
    let format = sniff(&bytes).ok_or_else(|| std::io::Error::other("unknown image format"))?;
    let image = Image::from_bytes(format, bytes).to_image_data(svg)?;
    if image.frame_count() == 0 {
        return Err(std::io::Error::other("the image has no frames").into());
    }
    let density = if format == ImageFormat::Svg {
        SMOOTH_SVG_SCALE_FACTOR
    } else {
        1.
    };
    let natural_size = image
        .size(0)
        .map(|pixels| px(i32::from(pixels) as f32 / density));
    Ok(Picture {
        image,
        natural_size,
        frame: 0,
        next_frame: None,
    })
}

fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    if starts(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if starts(b"\xff\xd8\xff") {
        Some(ImageFormat::Jpeg)
    } else if starts(b"GIF8") {
        Some(ImageFormat::Gif)
    } else if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(ImageFormat::Webp)
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        (head.starts_with('<') && head.contains("<svg")).then_some(ImageFormat::Svg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn each_fit_places_a_wide_image_in_a_square() {
        let area = bounds(10., 0., 100., 100.);
        let image = size(px(200.), px(50.));
        let place = |fit: ImageFit| fit.place(area, image);
        assert_eq!(place(ImageFit::Fill), area);
        assert_eq!(place(ImageFit::Contain), bounds(10., 37.5, 100., 25.));
        assert_eq!(place(ImageFit::Cover), bounds(-140., 0., 400., 100.));
        assert_eq!(
            place(ImageFit::Crop { x: 0., y: 1. }),
            bounds(10., 0., 400., 100.)
        );
        assert_eq!(
            place(ImageFit::Crop { x: 1., y: 1. }),
            bounds(-290., 0., 400., 100.)
        );
    }

    #[test]
    fn formats_are_told_by_content() {
        assert_eq!(
            sniff(b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<svg/>"),
            Some(ImageFormat::Svg)
        );
        assert_eq!(sniff(b"<!DOCTYPE html><html></html>"), None);
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(sniff(b""), None);
    }
}
