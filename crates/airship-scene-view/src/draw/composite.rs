//! What GPUI cannot draw as a browser does, made into a picture.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use airship_ui::paint_picture;
use gpui::{AnyElement, App, Bounds, Pixels, RenderImage, Size, Window, canvas, prelude::*};
use image::{Frame, RgbaImage};

use super::blend;
use super::gradient::Ramp;

/// The longest side of a picture. A longer layer gets a coarser one.
const LONGEST: f32 = 4096.;

/// A picture that lasts as long as it shows the same in the same size.
#[derive(Default)]
pub(crate) struct Composite(Rc<RefCell<Option<Drawn>>>);

struct Drawn {
    ramp: Ramp,
    size: Size<u32>,
    image: Arc<RenderImage>,
}

impl Composite {
    /// An element that fills the one around it with `ramp`.
    pub(super) fn draw(&self, ramp: Ramp) -> AnyElement {
        let kept = self.0.clone();
        let prepare = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            let size = pixels(bounds.size, window.scale_factor())?;
            let mut kept = kept.borrow_mut();
            let is_current = |it: &Drawn| it.size == size && it.ramp == ramp;
            if !kept.as_ref().is_some_and(is_current) {
                let image = Arc::new(picture(&ramp, size));
                *kept = Some(Drawn { ramp, size, image });
            }
            kept.as_ref().map(|it| it.image.clone())
        };
        let paint = |bounds, image: Option<_>, window: &mut Window, _: &mut App| {
            if let Some(image) = image {
                paint_picture(image, bounds, window);
            }
        };
        canvas(prepare, paint)
            .absolute()
            .inset_0()
            .into_any_element()
    }
}

/// How many pixels of the screen an area covers. The place of a layer that moves
/// is a sum, so its size can be a hair off from one frame to the next.
fn pixels(area: Size<Pixels>, scale: f32) -> Option<Size<u32>> {
    let pixels = area.map(|side| (f32::from(side) * scale - 0.1).ceil().min(LONGEST) as u32);
    (pixels.width > 0 && pixels.height > 0).then_some(pixels)
}

fn picture(ramp: &Ramp, area: Size<u32>) -> RenderImage {
    let shown = ramp.across(area.map(|side| side as f32), |color| {
        let color = blend::color(color);
        let alpha = (color.alpha * 255.).round() as u8;
        // GPUI wants blue first.
        image::Rgba([color.blue, color.green, color.red, alpha])
    });
    let pixels = RgbaImage::from_fn(area.width, area.height, |x, y| {
        // A browser takes the colour in the middle of a pixel.
        shown(x as f32 + 0.5, y as f32 + 0.5)
    });
    RenderImage::new(vec![Frame::new(pixels)])
}

#[cfg(test)]
mod tests {
    use airship_layout::model::AirshipLayout;
    use airship_ui::ImageLoader;
    use futures::FutureExt;
    use gpui::{Context, Entity, ImageId, TestAppContext, VisualTestContext, div, px, size};
    use serde_json::json;

    use super::*;
    use crate::{SceneOptions, SceneServices, SceneView};

    struct NoImages;

    impl SceneServices for NoImages {
        fn image_loader(&self) -> ImageLoader {
            Arc::new(|_| futures::future::pending().boxed())
        }
    }

    struct Page(Option<Entity<SceneView>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(self.0.clone())
        }
    }

    /// A window of 55 by 28 points, which is 110 by 56 pixels, with a scene that
    /// has a gradient behind it.
    fn open(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
        let stop = |hex: &str, at: f64| json!({ "color": { "default": { "type": "hex", "hex": hex } }, "position": at });
        let gradient = json!({ "angle": 45, "stops": [stop("#3399CC", 0.), stop("#F05028", 1.)] });
        let layout = AirshipLayout::from_value(json!({
            "version": 1,
            "presentation": { "type": "embedded", "embedded_id": "home", "default_placement": {
                "size": { "width": "100%", "height": "100%" },
            } },
            "view": {
                "type": "container", "items": [],
                "backgrounds": [{ "type": "gradient", "gradient": gradient }],
            },
        }));
        let layout = Arc::new(layout.expect("a layout"));
        cx.update(crate::init);
        let (page, cx) = cx.add_window_view(|window, cx| {
            let options = SceneOptions::new("seed", window);
            let scene = |cx: &mut Context<_>| {
                SceneView::new(layout, options, Rc::new(NoImages), window, cx)
            };
            Page(Some(cx.new(scene)))
        });
        cx.simulate_resize(size(px(55.), px(28.)));
        (page, cx)
    }

    fn picture_of(page: &Entity<Page>, cx: &VisualTestContext) -> Arc<RenderImage> {
        cx.read_entity(page, |page, cx| {
            let scene = page.0.as_ref().expect("a scene").read(cx);
            let composite = scene.composites.values().next().expect("a composite");
            composite
                .0
                .borrow()
                .as_ref()
                .expect("a picture")
                .image
                .clone()
        })
    }

    fn is_on_the_card(image: ImageId, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, _| window.has_image_frame_atlas_entry(image, 0))
    }

    #[gpui::test]
    fn a_gradient_is_as_sharp_as_the_screen(cx: &mut TestAppContext) {
        let (page, cx) = open(cx);
        let picture = picture_of(&page, cx);
        assert!(is_on_the_card(picture.id, cx));
        assert_eq!(picture.size(0), size(110.into(), 56.into()));
        let (x, y) = (99, 5);
        let pixels = picture.as_bytes(0).expect("a frame").as_chunks().0;
        // What Edge paints there is #DE5738.
        assert_eq!(pixels[y * 110 + x], [0x38, 0x57, 0xDE, 0xFF]);
    }

    #[gpui::test]
    fn a_picture_stays_until_its_size_changes_or_the_scene_goes(cx: &mut TestAppContext) {
        let (page, cx) = open(cx);
        let first = picture_of(&page, cx).id;
        page.update(cx, |page, cx| {
            let scene = page.0.as_ref().expect("a scene");
            scene.update(cx, |_, cx| cx.notify());
        });
        cx.run_until_parked();
        assert_eq!(picture_of(&page, cx).id, first);

        cx.simulate_resize(size(px(60.), px(28.)));
        let second = picture_of(&page, cx).id;
        assert_ne!(second, first);
        assert!(!is_on_the_card(first, cx));
        assert!(is_on_the_card(second, cx));

        page.update(cx, |page, cx| {
            page.0 = None;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!is_on_the_card(second, cx));
    }
}
