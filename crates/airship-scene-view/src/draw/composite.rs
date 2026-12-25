//! What GPUI cannot draw as a browser does, made into a picture.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use airship_layout::model::BlendMode;
use airship_ui::{PlacedImage, RemoteImage, paint_picture};
use gpui::{
    AnyElement, App, Bounds, Entity, Pixels, Point, RenderImage, Size, Window, canvas, point,
    prelude::*, px,
};
use image::{Frame, RgbaImage};

use super::backdrop::{Place, Way};
use super::blend::{self, Paint};
use super::gradient::Ramp;

/// The longest side of a picture. A longer layer gets a coarser one.
const LONGEST: f32 = 4096.;

pub(super) struct Layer {
    pub fill: Fill,
    pub mode: BlendMode,
    pub opacity: f32,
    pub place: Place,
}

pub(super) enum Fill {
    Color(Paint),
    Gradient(Ramp),
    Image(Entity<RemoteImage>),
}

impl Layer {
    /// How it lies on a view of `size`. None while its image is not there.
    fn on(self, size: Size<Pixels>, scale: f32, cx: &App) -> Option<PlacedLayer> {
        let area = area(self.place, size);
        let fill = match self.fill {
            Fill::Color(color) => PlacedFill::Color(color),
            Fill::Gradient(ramp) => PlacedFill::Gradient(ramp, area),
            Fill::Image(image) => PlacedFill::Image(image.read(cx).placed(area, scale)?),
        };
        Some(PlacedLayer {
            fill,
            mode: self.mode,
            opacity: self.opacity,
        })
    }
}

/// The place on a view of `size`, from the top left of the view.
fn area((way, (start, end)): Place, size: Size<Pixels>) -> Bounds<Pixels> {
    let none = px(0.);
    let (near, far) = match way {
        Way::Down => (point(none, start), point(none, end)),
        Way::Right => (point(start, none), point(end, none)),
        Way::Left => (point(end, none), point(start, none)),
    };
    Bounds::from_corners(near, point(size.width - far.x, size.height - far.y))
}

#[derive(PartialEq)]
struct PlacedLayer {
    fill: PlacedFill,
    mode: BlendMode,
    opacity: f32,
}

#[derive(PartialEq)]
enum PlacedFill {
    Color(Paint),
    Gradient(Ramp, Bounds<Pixels>),
    Image(PlacedImage),
}

impl PlacedLayer {
    /// The colour at each place of the view, from its top left, as `seen` writes it.
    fn colors<'a, T: Copy + 'a>(
        &'a self,
        seen: impl Fn(Paint) -> T + 'a,
    ) -> Box<dyn Fn(Point<Pixels>) -> T + 'a> {
        let seen =
            move |[red, green, blue, alpha]: Paint| seen([red, green, blue, alpha * self.opacity]);
        match &self.fill {
            PlacedFill::Color(color) => {
                let color = seen(*color);
                Box::new(move |_| color)
            }
            PlacedFill::Gradient(ramp, area) => {
                let colors = ramp.across(area.size.map(f32::from), seen);
                Box::new(move |at| {
                    let at = at - area.origin;
                    colors(at.x.as_f32(), at.y.as_f32())
                })
            }
            PlacedFill::Image(image) => {
                let colors = image.colors();
                Box::new(move |at| seen(colors(at)))
            }
        }
    }
}

/// A picture that lasts as long as it shows the same in the same size.
#[derive(Default)]
pub(crate) struct Composite(Rc<RefCell<Option<Drawn>>>);

struct Drawn {
    layers: Vec<PlacedLayer>,
    size: Size<u32>,
    image: Arc<RenderImage>,
}

impl Composite {
    /// An element that fills the one around it with `layers`, the lowest first.
    pub(super) fn draw(&self, layers: Vec<Layer>) -> AnyElement {
        let kept = self.0.clone();
        let prepare = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let scale = window.scale_factor();
            let size = pixels(bounds.size, scale)?;
            let layers = layers.into_iter();
            let layers: Vec<_> = layers
                .filter_map(|it| it.on(bounds.size, scale, cx))
                .collect();
            let mut kept = kept.borrow_mut();
            let is_current = |it: &Drawn| it.size == size && it.layers == layers;
            if !kept.as_ref().is_some_and(is_current) {
                let image = Arc::new(picture(&layers, bounds.size, size));
                *kept = Some(Drawn {
                    layers,
                    size,
                    image,
                });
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

/// Shows an area of the screen in `size` pixels.
fn picture(layers: &[PlacedLayer], area: Size<Pixels>, size: Size<u32>) -> RenderImage {
    let color = match layers {
        // Most pictures are one gradient, which this way is three times as fast.
        [only] => only.colors(pixel),
        _ => {
            let layers = layers.iter();
            let layers: Vec<_> = layers
                .map(|it| (it.colors(|color| color), blend::over(it.mode)))
                .collect();
            Box::new(move |at| {
                let mut mixed = blend::CLEAR;
                for (color, over) in &layers {
                    mixed = over(mixed, color(at));
                }
                pixel(mixed)
            })
        }
    };
    let (across, down) = (
        area.width / size.width as f32,
        area.height / size.height as f32,
    );
    let pixels = RgbaImage::from_fn(size.width, size.height, |x, y| {
        // A browser takes the colour in the middle of a pixel.
        color(point(across * (x as f32 + 0.5), down * (y as f32 + 0.5)))
    });
    RenderImage::new(vec![Frame::new(pixels)])
}

/// GPUI wants blue first.
fn pixel(color: Paint) -> image::Rgba<u8> {
    let color = blend::color(color);
    let alpha = (color.alpha * 255. + 0.5) as u8;
    image::Rgba([color.blue, color.green, color.red, alpha])
}

#[cfg(test)]
mod tests {
    use airship_layout::environment::LayoutDirection::{self, LeftToRight, RightToLeft};
    use airship_layout::model::{AirshipLayout, Rgba};
    use airship_ui::ImageLoader;
    use futures::FutureExt;
    use gpui::{
        Context, ImageId, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, div, size,
    };
    use serde_json::{Value, json};

    use super::*;
    use crate::{SceneOptions, SceneServices, SceneView};

    const BLUE: &str = "#3399CC";
    const RED: &str = "#F05028";
    const SKY: &str = "#80C0FF";

    const QUARTERS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="70">
        <rect width="50" height="35" fill="#C80000"/>
        <rect x="50" width="50" height="35" fill="#C8C800"/>
        <rect y="35" width="50" height="35" fill="#00A000"/>
        <rect x="50" y="35" width="50" height="35" fill="#0000C8"/>
    </svg>"##;

    struct Images;

    impl SceneServices for Images {
        fn image_loader(&self) -> ImageLoader {
            Arc::new(|url| match url.as_str() {
                "quarters" => async { Ok(QUARTERS.into()) }.boxed(),
                _ => futures::future::pending().boxed(),
            })
        }
    }

    struct Page(Option<Entity<SceneView>>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(self.0.clone())
        }
    }

    fn color(hex: &str) -> Value {
        json!({ "default": { "type": "hex", "hex": hex } })
    }

    fn plain(hex: &str, mode: &str, opacity: f64) -> Value {
        json!({ "type": "color", "color": color(hex), "blend_mode": mode, "opacity": opacity })
    }

    fn gradient(angle: u32, first: &str, last: &str, mode: &str) -> Value {
        let stop = |hex: &str, at: u32| json!({ "color": color(hex), "position": at });
        let stops = [stop(first, 0), stop(last, 1)];
        json!({
            "type": "gradient", "gradient": { "angle": angle, "stops": stops }, "blend_mode": mode,
        })
    }

    fn image(url: &str, mode: &str) -> Value {
        json!({
            "type": "media", "media_type": "image", "media_fit": "center_inside", "url": url,
            "blend_mode": mode,
        })
    }

    /// Two pixels of the window make one point.
    fn show(
        view: Value,
        (width, height): (f32, f32),
        direction: LayoutDirection,
        cx: &mut TestAppContext,
    ) -> (Entity<Page>, &mut VisualTestContext) {
        let layout = AirshipLayout::from_value(json!({
            "version": 1,
            "presentation": { "type": "embedded", "embedded_id": "home", "default_placement": {
                "size": { "width": "100%", "height": "100%" },
            } },
            "view": view,
        }));
        let layout = Arc::new(layout.expect("a layout"));
        cx.update(crate::init);
        let (page, cx) = cx.add_window_view(|window, cx| {
            let mut options = SceneOptions::new("seed", window);
            options.environment.direction = direction;
            let scene =
                |cx: &mut Context<_>| SceneView::new(layout, options, Rc::new(Images), window, cx);
            Page(Some(cx.new(scene)))
        });
        cx.simulate_resize(size(px(width / 2.), px(height / 2.)));
        (page, cx)
    }

    /// A window of 110 by 56 pixels with `layers` behind an empty scene.
    fn open(layers: Value, cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
        let view = json!({ "type": "container", "items": [], "backgrounds": layers });
        show(view, (110., 56.), LeftToRight, cx)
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

    /// Pixels of the picture, and what Edge paints there on white for the same layers.
    fn check(page: &Entity<Page>, cx: &VisualTestContext, seen: [(u32, u32, u32); 5]) {
        let picture = picture_of(page, cx);
        let width = i32::from(picture.size(0).width) as u32;
        let pixels = picture.as_bytes(0).expect("a frame").as_chunks().0;
        for (x, y, expected) in seen {
            let [blue, green, red, alpha]: [u8; 4] = pixels[(y * width + x) as usize];
            let color = blend::paint(Rgba::opaque(red, green, blue), f32::from(alpha) / 255.);
            let white = blend::paint(Rgba::WHITE, 1.);
            let Rgba {
                red, green, blue, ..
            } = blend::color(blend::over(BlendMode::Normal)(white, color));
            let [_, r, g, b] = expected.to_be_bytes();
            let gap = red.abs_diff(r).max(green.abs_diff(g)).max(blue.abs_diff(b));
            assert!(
                gap <= 1,
                "#{red:02X}{green:02X}{blue:02X} at {x}, {y} and not #{expected:06X}"
            );
        }
    }

    fn is_on_the_card(image: ImageId, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, _| window.has_image_frame_atlas_entry(image, 0))
    }

    #[gpui::test]
    fn a_gradient_is_as_sharp_as_the_screen(cx: &mut TestAppContext) {
        let (page, cx) = open(json!([gradient(45, BLUE, RED, "normal")]), cx);
        let picture = picture_of(&page, cx);
        assert!(is_on_the_card(picture.id, cx));
        assert_eq!(picture.size(0), size(110.into(), 56.into()));
        check(
            &page,
            cx,
            [
                (11, 5, 0x7A7E8F),
                (55, 28, 0x91747A),
                (99, 5, 0xDE5738),
                (22, 44, 0x598AAA),
                (104, 53, 0xAD6A62),
            ],
        );
    }

    #[gpui::test]
    fn a_colour_mixes_with_each_colour_of_a_gradient(cx: &mut TestAppContext) {
        let layers = json!([
            gradient(45, BLUE, RED, "normal"),
            plain(SKY, "multiply", 1.)
        ]);
        let (page, cx) = open(layers, cx);
        check(
            &page,
            cx,
            [
                (11, 5, 0x3D5F8F),
                (55, 28, 0x49577A),
                (99, 5, 0x6F4138),
                (22, 44, 0x2D68AA),
                (104, 53, 0x575062),
            ],
        );
    }

    #[gpui::test]
    fn a_gradient_mixes_with_the_colour_below_it(cx: &mut TestAppContext) {
        let layers = json!([
            plain(BLUE, "normal", 1.),
            gradient(90, RED, "#FFFFFF", "multiply")
        ]);
        let (page, cx) = open(layers, cx);
        check(
            &page,
            cx,
            [
                (11, 5, 0x303B32),
                (55, 28, 0x316576),
                (99, 5, 0x338FBC),
                (22, 44, 0x314543),
                (104, 53, 0x3394C3),
            ],
        );
    }

    const QUARTERS_ON_BLUE: [(u32, u32, u32); 5] = [
        (11, 5, 0x3399CC),
        (55, 28, 0x0000A0),
        (99, 5, 0x3399CC),
        (22, 44, 0x006000),
        (104, 53, 0x3399CC),
    ];

    #[gpui::test]
    fn an_image_mixes_where_it_lies(cx: &mut TestAppContext) {
        let layers = json!([plain(BLUE, "normal", 1.), image("quarters", "multiply")]);
        let (page, cx) = open(layers, cx);
        check(&page, cx, QUARTERS_ON_BLUE);
    }

    #[gpui::test]
    fn an_image_that_changes_with_the_state_mixes_anew(cx: &mut TestAppContext) {
        let mut changing = image("never", "multiply");
        changing["view_overrides"] = json!({ "url": [{
            "when_state_matches": { "key": "is_there", "value": { "equals": true } },
            "value": "quarters",
        }] });
        let set = json!({ "type": "set", "key": "is_there", "value": true });
        let view = json!({
            "type": "container", "items": [],
            "backgrounds": [plain(BLUE, "normal", 1.), changing],
            "event_handlers": [{ "type": "tap", "state_actions": [set] }],
        });
        let view = json!({ "type": "state_controller", "view": view });
        let (page, cx) = show(view, (110., 56.), LeftToRight, cx);
        check(&page, cx, [0, 25, 50, 75, 109].map(|x| (x, 28, 0x3399CC)));

        cx.simulate_click(point(px(20.), px(20.)), Default::default());
        check(&page, cx, QUARTERS_ON_BLUE);
    }

    #[gpui::test]
    fn a_layer_mixes_as_far_as_it_is_solid(cx: &mut TestAppContext) {
        let layers = json!([image("quarters", "normal"), plain(RED, "multiply", 0.5)]);
        let (page, cx) = open(layers, cx);
        check(
            &page,
            cx,
            [
                (11, 5, 0xF8A894),
                (55, 28, 0x000074),
                (99, 5, 0xF8A894),
                (22, 44, 0x006900),
                (104, 53, 0xF8A894),
            ],
        );
    }

    #[gpui::test]
    fn an_image_that_does_not_come_leaves_the_other_layers(cx: &mut TestAppContext) {
        let layers = json!([
            plain(BLUE, "normal", 1.),
            image("never", "multiply"),
            plain(SKY, "multiply", 1.)
        ]);
        let (page, cx) = open(layers, cx);
        check(&page, cx, [0, 25, 50, 75, 109].map(|x| (x, 28, 0x1A73CC)));
    }

    /// A gradient that goes along with the content by `factor`, below a colour.
    fn moving(angle: u32, factor: f64) -> Value {
        let mut moving = gradient(angle, BLUE, RED, "normal");
        moving["parallax"] = json!({ "factor": factor });
        json!([moving, plain(SKY, "multiply", 1.)])
    }

    fn scrolling(direction: &str, size: Value, layers: Value) -> Value {
        let content = json!({ "size": size, "view": { "type": "empty_view" } });
        json!({
            "type": "scroll_layout", "direction": direction, "backgrounds": layers,
            "view": { "type": "linear_layout", "direction": direction, "items": [content] },
        })
    }

    fn scroll(cx: &mut VisualTestContext, right: f32, down: f32) {
        cx.simulate_event(ScrollEvent {
            position: point(px(20.), px(20.)),
            delta: ScrollDelta::Pixels(point(px(-right), px(-down))),
            ..Default::default()
        });
    }

    #[gpui::test]
    fn a_layer_moves_below_the_one_that_it_mixes_with(cx: &mut TestAppContext) {
        let size = json!({ "width": "100%", "height": 350 });
        let view = scrolling("vertical", size, moving(0, 0.5));
        let (page, cx) = show(view, (110., 300.), LeftToRight, cx);
        let mut check_after = |down: f32, seen| {
            scroll(cx, 0., down);
            check(&page, cx, seen);
        };
        check_after(
            0.,
            [
                (47, 10, 0x763D2B),
                (47, 75, 0x6A4441),
                (47, 150, 0x5C4D59),
                (47, 225, 0x4E5572),
                (47, 290, 0x415C87),
            ],
        );
        check_after(
            50.,
            [
                (47, 10, 0x6D433C),
                (47, 75, 0x614B52),
                (47, 150, 0x52526A),
                (47, 225, 0x445B83),
                (47, 290, 0x386197),
            ],
        );
        check_after(
            1000.,
            [
                (47, 10, 0x50546D),
                (47, 75, 0x445B83),
                (47, 150, 0x36639B),
                (47, 225, 0x286BB4),
                (47, 290, 0x1B72C9),
            ],
        );
    }

    #[gpui::test]
    fn a_layer_moves_sideways_too(cx: &mut TestAppContext) {
        let size = json!({ "width": 350, "height": "100%" });
        let view = scrolling("horizontal", size, moving(270, 0.5));
        let (page, cx) = show(view, (300., 110.), LeftToRight, cx);
        check(
            &page,
            cx,
            [
                (10, 47, 0x763E2C),
                (75, 47, 0x6A4441),
                (150, 47, 0x5C4D5A),
                (225, 47, 0x4E5572),
                (290, 47, 0x415D87),
            ],
        );
        scroll(cx, 50., 0.);
        check(
            &page,
            cx,
            [
                (10, 47, 0x6D433C),
                (75, 47, 0x614B52),
                (150, 47, 0x52536A),
                (225, 47, 0x445B83),
                (290, 47, 0x386298),
            ],
        );
    }

    #[gpui::test]
    fn from_right_to_left_a_layer_starts_at_the_other_side(cx: &mut TestAppContext) {
        let page = |name: &str| json!({ "identifier": name, "view": { "type": "empty_view" } });
        // The third part of two pages is as far as the layer of the test above
        // goes, so its colours are here in a mirror.
        let pager = json!({
            "type": "pager", "items": [page("one"), page("two"), page("three")],
            "backgrounds": moving(90, 1. / 3.),
        });
        let view = json!({ "type": "pager_controller", "identifier": "tour", "view": pager });
        let (page, cx) = show(view, (300., 110.), RightToLeft, cx);
        check(
            &page,
            cx,
            [
                (289, 47, 0x763E2C),
                (224, 47, 0x6A4441),
                (149, 47, 0x5C4D5A),
                (74, 47, 0x4E5572),
                (9, 47, 0x415D87),
            ],
        );
    }

    #[gpui::test]
    fn a_picture_stays_until_its_size_changes_or_the_scene_goes(cx: &mut TestAppContext) {
        let (page, cx) = open(json!([gradient(45, BLUE, RED, "normal")]), cx);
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
