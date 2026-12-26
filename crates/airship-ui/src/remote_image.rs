mod copies;
mod decode;
mod exact;
mod frames;
mod header;
mod placed;
mod svg;

use std::{
    rc::Rc,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use futures::future::BoxFuture;
use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, IntoElement, Pixels, Render, Role,
    SharedString, Size, StyleRefinement, Subscription, Task, Window, div, point, prelude::*, px,
    size,
};

use decode::decode;
pub use decode::{ImageError, LoadedImage};
use exact::{Area, exact_canvas};
pub use placed::PlacedImage;

use crate::covers::Place;
use crate::round_clip::RoundedRect;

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
    loaded: LoadedImage,
    frame: usize,
    /// Shows the next frame of an animation. Only drawing sets it, so an image
    /// that is not on screen stands still.
    next_frame: Option<Task<()>>,
}

impl Picture {
    fn new(loaded: LoadedImage) -> Self {
        loaded.shown.fetch_add(1, Ordering::Relaxed);
        Self {
            loaded,
            frame: 0,
            next_frame: None,
        }
    }
}

type Placeholder = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// An image that loads its bytes through the caller.
///
/// PNG, JPEG, WebP, GIF and SVG are recognised by their content, and animations
/// play. A photo is turned the way its EXIF data says.
///
/// The decoded image lives as long as the entity, in several sizes, so that it is
/// smooth where it is drawn small. The largest takes at most 128 MB, the others a
/// third of that together. A larger photo is kept in half its size or less, and a
/// longer animation loses its last frames.
///
/// An SVG is drawn with twice its size in pixels, or fewer if that is too much.
/// It cannot refer to anything outside its own file, and one that would take very
/// long to draw fails. Text uses the fonts of the computer.
///
/// Size the box with [`set_style`](Self::set_style). With only a width or only a
/// height, the other follows the proportions of the image. With none, the box has
/// the size of the image, or the width of its parent if that is less.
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
        let load = Self::start(&url, &loader, cx);
        Self::with_load(url, load, loader, cx)
    }

    /// Shows `image`, which was loaded from `url`, from the first frame on. `loader` is for
    /// another address, and for [`reload`](Self::reload).
    pub fn loaded(
        url: impl Into<SharedString>,
        image: LoadedImage,
        loader: ImageLoader,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_load(url.into(), Load::Ready(Picture::new(image)), loader, cx)
    }

    fn with_load(
        url: SharedString,
        load: Load,
        loader: ImageLoader,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            load,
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
            Load::Ready(picture) => Some(picture.loaded.natural_size),
            Load::Loading { .. } | Load::Failed => None,
        }
    }

    /// The image as it lies on `area` of a screen with `scale` pixels to the point, once loaded.
    /// Of an animation it is the first frame.
    pub fn placed(&self, area: Bounds<Pixels>, scale: f32) -> Option<PlacedImage> {
        let Load::Ready(Picture { loaded, .. }) = &self.load else {
            return None;
        };
        let place = self.fit.place(area, loaded.natural_size);
        let place = Area {
            exact: area,
            painted: area,
        }
        .pixels(place, scale);
        let drawn = place.size.map(|side| side.as_f32() * scale);
        let copy = loaded.copies.for_size(drawn)[0].clone();
        Some(PlacedImage { copy, place })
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
        let task = cx.spawn(async move |this, cx| {
            let result = async {
                let bytes = bytes.await?;
                cx.background_spawn(async move { decode(bytes) }).await
            }
            .await;
            this.update(cx, |this, cx| this.finish(result, cx)).ok();
        });
        Load::Loading { _task: task }
    }

    fn finish(&mut self, result: gpui::Result<LoadedImage>, cx: &mut Context<Self>) {
        match result {
            Ok(image) => {
                self.load = Load::Ready(Picture::new(image));
                cx.emit(RemoteImageEvent::Loaded);
            }
            Err(error) => {
                let error = format!("{error:#}");
                tracing::warn!(error, "an image cannot be shown");
                self.load = Load::Failed;
                cx.emit(RemoteImageEvent::Failed(error.into()));
            }
        }
        cx.notify();
    }

    /// Takes the image out of the texture atlas of every window, unless another entity draws
    /// it too.
    fn free(&mut self, cx: &mut App) {
        if let Load::Ready(picture) = std::mem::replace(&mut self.load, Load::Failed)
            && picture.loaded.shown.fetch_sub(1, Ordering::Relaxed) == 1
        {
            for copy in picture.loaded.copies.iter() {
                cx.drop_image(copy.clone(), None);
            }
        }
    }

    fn animate(&mut self, cx: &mut Context<Self>) {
        let still = cx.reduce_motion();
        let Load::Ready(picture) = &mut self.load else {
            return;
        };
        let animation = picture.loaded.copies.largest();
        if still || animation.frame_count() < 2 || picture.next_frame.is_some() {
            return;
        }
        // Browsers slow frames without a delay down the same way.
        let delay = match Duration::from(animation.delay(picture.frame)) {
            delay if delay <= Duration::from_millis(10) => Duration::from_millis(100),
            delay => delay,
        };
        picture.next_frame = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                if let Load::Ready(picture) = &mut this.load {
                    let count = picture.loaded.copies.largest().frame_count();
                    picture.frame = (picture.frame + 1) % count;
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
            .debug_selector(|| "image".into())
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

        let natural = picture.loaded.natural_size;
        let style = root.style();
        let has_both = style.size.width.is_some() && style.size.height.is_some();
        if !has_both && style.aspect_ratio.is_none() {
            if style.size.width.is_none() && style.size.height.is_none() {
                style.size.width = Some(natural.width.into());
                style
                    .max_size
                    .width
                    .get_or_insert(gpui::relative(1.).into());
            }
            style.aspect_ratio = Some(natural.width / natural.height);
        }
        let corners = style.corner_radii.clone();
        let (copies, frame, fit) = (picture.loaded.copies.clone(), picture.frame, self.fit);
        let places = move |area: Area, window: &Window| {
            let mut rounded = gpui::Style::default();
            rounded.corner_radii.refine(&corners);
            let radii = rounded.corner_radii.to_pixels(window.rem_size());
            let placed = area.pixels(fit.place(area.exact, natural), window.scale_factor());
            (placed, RoundedRect::new(area.painted, radii))
        };
        let is_opaque = picture.loaded.is_opaque;
        let prepaint = {
            let places = places.clone();
            move |area, window: &mut Window| {
                let (placed, outline) = places(area, window);
                if is_opaque
                    && let Some(mut place) = Place::next()
                    && let Some(shown) = outline.around(placed)
                {
                    place.hides(shown, window);
                }
            }
        };
        root.child(exact_canvas(prepaint, move |area, window| {
            let (placed, outline) = places(area, window);
            copies.paint(frame, placed, outline, window);
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::{io, sync::Mutex};

    use futures::FutureExt;
    use gpui::{Entity, TestAppContext, VisualTestContext};

    use super::*;

    /// 7360 by 4912 pixels, all black.
    const PHOTO: &[u8] = include_bytes!("../tests/fixtures/photo.png");

    struct Page(Entity<RemoteImage>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(self.0.clone())
        }
    }

    fn load(bytes: &'static [u8], cx: &mut TestAppContext) -> Entity<RemoteImage> {
        let loader: ImageLoader = Arc::new(|_| async { Ok(bytes.to_vec()) }.boxed());
        cx.new(|cx| RemoteImage::new("https://example.com/photo", loader, cx))
    }

    fn show<'a>(
        bytes: &'static [u8],
        width: f32,
        cx: &'a mut TestAppContext,
    ) -> (Entity<RemoteImage>, &'a mut VisualTestContext) {
        let image = load(bytes, cx);
        cx.update_entity(&image, |image, cx| {
            image.set_style(|style| style.w(px(width)), cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| Page(image.clone()));
        cx.run_until_parked();
        (image, cx)
    }

    /// The widths in pixels of the copies that the graphics card has.
    fn on_the_card(image: &Entity<RemoteImage>, cx: &mut VisualTestContext) -> Vec<f32> {
        image.update_in(cx, |image, window, _| {
            let Load::Ready(picture) = &image.load else {
                return Vec::new();
            };
            let copies = picture.loaded.copies.iter();
            let on_it = copies.filter(|copy| window.has_image_frame_atlas_entry(copy.id, 0));
            on_it.map(|copy| copies::size_in(copy, 0).width).collect()
        })
    }

    #[gpui::test]
    fn a_large_photo_is_shown_in_the_size_that_its_box_needs(cx: &mut TestAppContext) {
        let (image, cx) = show(PHOTO, 480., cx);
        let photo = cx.read_entity(&image, |image, _| (image.state(), image.natural_size()));
        let natural = size(px(7360.), px(4912.));
        assert_eq!(photo, (ImageState::Ready, Some(natural)));
        // The test window has two pixels for each logical one, so it takes 960.
        assert_eq!(on_the_card(&image, cx), [1840.]);
    }

    #[gpui::test]
    fn an_image_is_placed_in_whole_pixels_once_it_is_there(cx: &mut TestAppContext) {
        let red = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="70">
            <rect width="100" height="70" fill="red"/>
        </svg>"#;
        let image = load(red, cx);
        cx.update_entity(&image, |image, cx| image.set_fit(ImageFit::Contain, cx));
        let placed = |cx: &mut TestAppContext| {
            cx.read_entity(&image, |image, _| {
                image.placed(bounds(0., 0., 55., 28.), 2.)
            })
        };
        assert_eq!(placed(cx), None);
        cx.run_until_parked();

        // It is 40 points wide in the middle of 55, from 7.5 to 47.5.
        let placed = placed(cx).expect("a loaded image");
        let red_at = |x| placed.colors()(point(px(x), px(14.))) == [1., 0., 0., 1.];
        assert_eq!(
            [7.25, 7.75, 47.25, 47.75].map(red_at),
            [false, true, true, false]
        );
    }

    #[gpui::test]
    fn a_placed_image_is_as_sharp_as_the_screen(cx: &mut TestAppContext) {
        let stripes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1">
            <rect width="2" height="1" fill="red"/>
            <rect x="0.5" width="0.5" height="1" fill="blue"/>
            <rect x="1.5" width="0.5" height="1" fill="blue"/>
        </svg>"#;
        let image = load(stripes, cx);
        cx.run_until_parked();
        let placed = cx.read_entity(&image, |image, _| image.placed(bounds(0., 0., 2., 1.), 2.));

        let placed = placed.expect("a loaded image");
        let (red, blue) = ([1., 0., 0., 1.], [0., 0., 1., 1.]);
        assert_eq!(
            [0.25, 0.75, 1.25, 1.75].map(|x| placed.colors()(point(px(x), px(0.5)))),
            [red, blue, red, blue]
        );
    }

    #[gpui::test]
    fn an_image_is_as_wide_as_its_box_when_its_height_is_rounded(cx: &mut TestAppContext) {
        // 1152 by 184 pixels. It is 92.48 high on 579 pixels, and GPUI makes the box 92 high.
        let logo = br#"<svg xmlns="http://www.w3.org/2000/svg" width="576" height="92"/>"#;
        let (image, cx) = show(logo, 289.5, cx);
        // An image that keeps its proportions in 92 pixels takes the copy of 576 pixels.
        assert_eq!(on_the_card(&image, cx), [1152.]);
    }

    /// GPUI itself keeps what a frame draws, so the view that is left is not on the page.
    #[gpui::test]
    fn a_picture_stays_on_the_card_until_its_last_view_goes(cx: &mut TestAppContext) {
        struct Page {
            views: Vec<Entity<RemoteImage>>,
            is_shown: bool,
        }

        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().children(
                    self.is_shown
                        .then(|| self.views.clone())
                        .into_iter()
                        .flatten(),
                )
            }
        }

        let picture = decode(PHOTO.to_vec()).expect("the photo is fine");
        let copies: Vec<_> = picture.copies.iter().cloned().collect();
        let (page, cx) = cx.add_window_view(|_, cx| {
            let loader: ImageLoader = Arc::new(|_| async { Ok(PHOTO.to_vec()) }.boxed());
            let views = [picture.clone(), picture].map(|picture| {
                cx.new(|cx| {
                    let url = "https://example.com/photo";
                    let mut image = RemoteImage::loaded(url, picture, loader.clone(), cx);
                    image.set_style(|style| style.w(px(480.)), cx);
                    image
                })
            });
            Page {
                views: views.into(),
                is_shown: true,
            }
        });
        let mut after = |change: fn(&mut Page)| {
            page.update(cx, |page, cx| {
                change(page);
                cx.notify();
            });
            cx.run_until_parked();
            page.update_in(cx, |_, window, _| {
                let is_there =
                    |copy: &&Arc<gpui::RenderImage>| window.has_image_frame_atlas_entry(copy.id, 0);
                copies.iter().filter(is_there).count()
            })
        };
        assert_eq!(after(|page| page.is_shown = false), 1);
        assert_eq!(after(|page| page.views.truncate(1)), 1);
        assert_eq!(after(|page| page.views.clear()), 0);
    }

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("no test panicked").write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[gpui::test]
    fn an_image_that_fails_leaves_a_line_in_the_log(cx: &mut TestAppContext) {
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt().with_writer(move || writer.clone());
        let subscriber = subscriber.finish();
        let _logging = tracing::subscriber::set_default(subscriber);
        let (image, cx) = show(b"no image", 480., cx);
        let state = cx.read_entity(&image, |image, _| image.state());
        assert_eq!(state, ImageState::Failed);
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("unknown image format"), "{log:?}");
    }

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
}
