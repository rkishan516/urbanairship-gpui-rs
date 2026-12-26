//! A window with a page that shows one scene, and a user.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use airship_layout::model::{AirshipLayout, AsyncViewAuth};
use airship_layout::scene::{AsyncViewError, InputToValidate, InputVerdict};
use airship_scene_view::{
    HostNeed, HostStyle, HostView, SceneOptions, SceneServices, SceneView, SceneViewEvent,
};
use airship_ui::{Button, FocusScope, ImageLoader};
use futures::FutureExt;
use futures::channel::oneshot;
use futures::future::BoxFuture;
use gpui::{
    AnyView, App, Background, BackgroundExecutor, Bounds, Entity, Focusable, KeyUpEvent, Keystroke,
    Length, Modifiers, MouseButton, PaintedPath, PathTile, Pixels, Point, Quad, Rgba, ScaledPixels,
    ScrollDelta, ScrollEvent, SharedString, Size, TestAppContext, VisualTestContext, Window,
    WindowOptions, div, point, prelude::*, px, rgb, size,
};
use serde_json::{Value, json};

const PIXEL: &[u8] = &[
    0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0,
    0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T',
    0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0,
    0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

type HostViewFactory = Box<dyn Fn(HostView, &mut Window, &mut App) -> Option<AnyView>>;

/// A host whose answers a test gives by hand.
type LoadAnswer = oneshot::Sender<Result<Value, AsyncViewError>>;

#[derive(Default)]
pub struct Host {
    pub words: HashMap<&'static str, &'static str>,
    pub provides_web_view: bool,
    pub denied_page: Option<&'static str>,
    pub provides_video: bool,
    pub custom_view: Option<&'static str>,
    pub host_view: Option<HostViewFactory>,
    /// Images never arrive.
    pub has_no_images: bool,
    /// Images arrive after three seconds on this clock.
    pub slow_images: Option<BackgroundExecutor>,
    pub inputs: RefCell<Vec<(InputToValidate, oneshot::Sender<InputVerdict>)>>,
    pub loads: RefCell<Vec<(String, LoadAnswer)>>,
    /// Whether the app has a model for typed text, and whether it can be used.
    pub text_model: Option<bool>,
    pub texts: RefCell<Vec<TextToInfer>>,
    pub host_style: Cell<HostStyle>,
    /// How often the scene asked for the style since the last time.
    pub style_questions: Cell<usize>,
    /// Hears of each text that the scene asks the host for.
    pub on_translate: Option<Box<dyn Fn()>>,
}

/// What the model of the app was asked, and the way to answer by hand.
pub struct TextToInfer {
    pub text: String,
    pub inference: airship_layout::model::AiInference,
    pub answer: oneshot::Sender<Option<Value>>,
}

impl SceneServices for Host {
    fn image_loader(&self) -> ImageLoader {
        if self.has_no_images {
            Arc::new(|_| futures::future::pending().boxed())
        } else if let Some(clock) = self.slow_images.clone() {
            Arc::new(move |_| {
                let wait = clock.timer(Duration::from_secs(3));
                wait.map(|()| Ok(PIXEL.to_vec())).boxed()
            })
        } else {
            Arc::new(|_| async { Ok(PIXEL.to_vec()) }.boxed())
        }
    }

    fn host_style(&self, _: &Window, _: &App) -> HostStyle {
        self.style_questions.set(self.style_questions.get() + 1);
        self.host_style.get()
    }

    fn validate_input(&self, input: InputToValidate) -> BoxFuture<'static, InputVerdict> {
        let (answer, answered) = oneshot::channel();
        self.inputs.borrow_mut().push((input, answer));
        async { answered.await.unwrap_or(InputVerdict::Unavailable) }.boxed()
    }

    fn load_async_view(
        &self,
        url: String,
        _: Option<AsyncViewAuth>,
    ) -> BoxFuture<'static, Result<Value, AsyncViewError>> {
        let (answer, answered) = oneshot::channel();
        self.loads.borrow_mut().push((url, answer));
        async { answered.await.unwrap_or(Err(AsyncViewError::Client)) }.boxed()
    }

    fn translate(&self, key: &str) -> Option<SharedString> {
        if let Some(hear) = &self.on_translate {
            hear();
        }
        self.words.get(key).copied().map(SharedString::from)
    }

    fn provides(&self, need: HostNeed<'_>) -> bool {
        match need {
            HostNeed::CustomView(name) => self.custom_view == Some(name),
            HostNeed::WebView { url } => self.provides_web_view && self.denied_page != Some(url),
            HostNeed::Video(_) => self.provides_video,
        }
    }

    fn host_view(&self, view: HostView, window: &mut Window, cx: &mut App) -> Option<AnyView> {
        self.host_view.as_ref()?(view, window, cx)
    }

    fn text_model(&self) -> Option<bool> {
        self.text_model
    }

    fn infer_from_text(
        &self,
        text: String,
        inference: airship_layout::model::AiInference,
    ) -> BoxFuture<'static, Option<Value>> {
        let (answer, answered) = oneshot::channel();
        self.texts.borrow_mut().push(TextToInfer {
            text,
            inference,
            answer,
        });
        async { answered.await.unwrap_or(None) }.boxed()
    }
}

/// The app around the scene: a button, and the slot that holds the scene.
pub struct Page {
    scene: Option<Entity<SceneView>>,
    pub slot: Size<Length>,
    pub clicks: usize,
    /// How often the wheel turned over it.
    pub wheels: usize,
    pub has_host: bool,
    /// Whether the tab key finds one more place after the button.
    pub has_second_stop: bool,
    /// The size that the app gives to its own text.
    pub text_size: Pixels,
    /// The font that the app gives to its own text.
    pub font: Option<&'static str>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .text_size(self.text_size)
            .when_some(self.font, |page, font| page.font_family(font))
            .focus_scope()
            .on_scroll(cx.listener(|this, _, _, _| this.wheels += 1))
            .children(self.has_host.then(|| {
                Button::new("host")
                    .aria_label("Host")
                    .debug_selector(|| "host".into())
                    .w(px(100.))
                    .h(px(30.))
                    .on_click(cx.listener(|this, _, _, _| this.clicks += 1))
                    .child("Host")
            }))
            .when(self.has_second_stop, |page| {
                page.child(Button::new("second").aria_label("Second"))
            })
            .child(
                div()
                    .debug_selector(|| "slot".into())
                    .w(self.slot.width)
                    .h(self.slot.height)
                    .children(self.scene.clone()),
            )
    }
}

pub struct Scene<'a> {
    pub page: Entity<Page>,
    pub view: Entity<SceneView>,
    pub host: Rc<Host>,
    pub cx: &'a mut VisualTestContext,
    events: Rc<RefCell<Vec<SceneViewEvent>>>,
    redraws: Rc<Cell<usize>>,
}

pub fn layout(value: &Value) -> AirshipLayout {
    AirshipLayout::from_value(value.clone()).unwrap()
}

/// `view` as a modal that fills the window.
pub fn full(view: Value) -> AirshipLayout {
    layout(&json!({
        "version": 1,
        "presentation": {
            "type": "modal",
            "default_placement": { "size": { "width": "100%", "height": "100%" } },
        },
        "view": view,
    }))
}

impl<'a> Scene<'a> {
    pub fn open(cx: &'a mut TestAppContext, layout: AirshipLayout) -> Self {
        Self::with(cx, layout, Host::default(), |_| {})
    }

    pub fn with(
        cx: &'a mut TestAppContext,
        layout: AirshipLayout,
        host: Host,
        adjust: impl FnOnce(&mut SceneOptions) + 'static,
    ) -> Self {
        cx.update(airship_scene_view::init);
        let host = Rc::new(host);
        let events = Rc::new(RefCell::new(Vec::new()));
        let (page, cx) = cx.add_window_view(|window, _| {
            window.activate_window();
            Page {
                scene: None,
                slot: size(px(600.).into(), px(400.).into()),
                clicks: 0,
                wheels: 0,
                has_host: true,
                has_second_stop: false,
                text_size: px(16.),
                font: None,
            }
        });
        // The user was busy with the app.
        cx.run_until_parked();
        let button = cx.debug_bounds("host").unwrap().center();
        cx.simulate_click(button, Modifiers::none());
        page.update(cx, |page, _| page.clicks = 0);
        let services = host.clone();
        let log = events.clone();
        let redraws = Rc::new(Cell::new(0));
        let count = redraws.clone();
        let view = page.update_in(cx, |page, window, cx| {
            let mut options = SceneOptions::new("seed", window);
            adjust(&mut options);
            let view = cx.new(|cx| SceneView::new(layout.into(), options, services, window, cx));
            cx.subscribe(&view, move |_, _, event: &SceneViewEvent, _| {
                log.borrow_mut().push(event.clone());
            })
            .detach();
            cx.observe(&view, move |_, _, _| count.set(count.get() + 1))
                .detach();
            page.scene = Some(view.clone());
            cx.notify();
            view
        });
        cx.run_until_parked();
        Self {
            page,
            view,
            host,
            cx,
            events,
            redraws,
        }
    }

    /// The scene when it has come in and stands still.
    pub fn settled(cx: &'a mut TestAppContext, layout: AirshipLayout) -> Self {
        let mut scene = Self::open(cx, layout);
        scene.wait(0.5);
        scene
    }

    pub fn has(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    pub fn at(&mut self, selector: &'static str) -> gpui::Bounds<Pixels> {
        self.cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on screen"))
    }

    pub fn click(&mut self, selector: &'static str) {
        let position = self.at(selector).center();
        self.click_at(position);
    }

    pub fn click_at(&mut self, position: Point<Pixels>) {
        self.cx.simulate_click(position, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Presses and releases keys, and types what is a character.
    pub fn press(&mut self, keys: &'static str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse(key).unwrap(),
            });
        }
        self.cx.run_until_parked();
    }

    pub fn fill(&mut self, selector: &'static str, text: &str) {
        self.click(selector);
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    pub fn drag(&mut self, from: Point<Pixels>, by: Point<Pixels>) {
        self.start_drag(from, by);
        self.release(from + by);
    }

    pub fn release(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
        self.cx.run_until_parked();
    }

    pub fn start_drag(&mut self, from: Point<Pixels>, by: Point<Pixels>) {
        self.cx
            .simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for part in [0.3, 0.6, 1.] {
            let to = from + point(by.x * part, by.y * part);
            self.cx
                .simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        }
        self.cx.run_until_parked();
    }

    pub fn hover(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, None, Modifiers::none());
        self.cx.run_until_parked();
    }

    /// Lets time pass in small steps, with a frame after each as in a real window.
    pub fn wait(&mut self, seconds: f64) {
        let mut left = Duration::from_secs_f64(seconds);
        while !left.is_zero() {
            let step = left.min(Duration::from_millis(100));
            self.cx.executor().advance_clock(step);
            self.cx.run_until_parked();
            self.cx.update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
            left -= step;
        }
    }

    /// How often the scene asked to be drawn since the last time.
    pub fn redraws(&mut self) -> usize {
        self.redraws.take()
    }

    pub fn take_events(&mut self) -> Vec<SceneViewEvent> {
        self.events.take()
    }

    /// The reports since the last time as `[event type, body]`. Drops all other
    /// events of that time.
    pub fn reports(&mut self) -> Vec<Value> {
        let events = self.events.take();
        let reports = events.into_iter().filter_map(|event| match event {
            SceneViewEvent::Report { report, .. } => {
                Some(json!([report.event_type(), report.body()]))
            }
            _ => None,
        });
        reports.collect()
    }

    /// What the form with the identifier `survey` was handed in with, once it
    /// has checked the last text and then all of its fields.
    pub fn answers(&mut self) -> Value {
        self.wait(2.);
        let reports = self.reports();
        let result = reports.iter().find(|it| it[0] == "in_app_form_result");
        let children = &result.expect("a form result")[1]["forms"]["survey"]["children"];
        let children = children.as_object().unwrap().iter();
        children
            .map(|(name, answer)| (name.clone(), answer["value"].clone()))
            .collect()
    }

    /// The addresses to open since the last time.
    pub fn urls(&mut self) -> Vec<String> {
        let events = self.events.take();
        let urls = events.into_iter().filter_map(|event| match event {
            SceneViewEvent::OpenUrl(url) => Some(url),
            _ => None,
        });
        urls.collect()
    }

    pub fn is_dismissed(&self) -> bool {
        let events = self.events.borrow();
        events
            .iter()
            .any(|event| matches!(event, SceneViewEvent::Dismissed { .. }))
    }

    pub fn resize_slot(&mut self, width: f32, height: f32) {
        self.page.update(self.cx, |page, cx| {
            page.slot = size(px(width).into(), px(height).into());
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    pub fn resize_window(&mut self, width: f32, height: f32) {
        self.cx.simulate_resize(size(px(width), px(height)));
        self.cx.run_until_parked();
    }

    pub fn wheel(&mut self, position: Point<Pixels>, by: Point<Pixels>) {
        self.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(by),
            ..Default::default()
        });
        self.cx.run_until_parked();
    }

    fn accessibility(&mut self) -> Value {
        self.cx.simulate_accessibility_activation();
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
        let tree = self.cx.update(|window, _| window.debug_a11y_tree_json());
        serde_json::from_str(&tree.unwrap()).unwrap()
    }

    /// The label of what has focus.
    pub fn focused(&mut self) -> String {
        let tree = self.accessibility();
        let node = tree["gpui_focus"].as_str().unwrap_or_default();
        let label = &tree["nodes"][node]["aria"]["label"];
        label.as_str().unwrap_or_default().to_owned()
    }

    /// The colour that fills the bounds of the element.
    pub fn background_of(&mut self, selector: &'static str) -> Option<Background> {
        self.quad_of(selector).map(|quad| quad.background)
    }

    /// The box painted at the bounds of the element.
    pub fn quad_of(&mut self, selector: &'static str) -> Option<Quad> {
        let bounds = self.at(selector);
        self.cx.update(|window, _| {
            let bounds = bounds.scale(window.scale_factor());
            let quads = window.painted_quads().into_iter();
            quads.rev().find(|quad| quad.bounds == bounds)
        })
    }

    /// What assistive technology reads, in order.
    pub fn spoken(&mut self) -> Vec<Value> {
        let tree = self.accessibility();
        let mut nodes = Vec::new();
        let mut open = vec![tree["root"].clone()];
        while let Some(id) = open.pop() {
            let node = &tree["nodes"][id.as_str().unwrap()];
            nodes.push(node["aria"].clone());
            let children = node["children"].as_array().into_iter().flatten();
            open.extend(children.rev().cloned());
        }
        nodes
    }

    /// The labels of everything with this role.
    pub fn names_of(&mut self, role: &str) -> Vec<String> {
        let nodes = self.spoken().into_iter();
        nodes
            .filter(|node| node["role"] == role)
            .map(|node| node["label"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// The only thing that has this name.
    pub fn named(&mut self, name: &str) -> Value {
        let nodes = self.spoken();
        let mut found = nodes.iter().filter(|node| node["label"] == name);
        let node = found.next();
        node.unwrap_or_else(|| panic!("nothing is called {name}: {nodes:?}"))
            .clone()
    }

    /// The fill of the box that shows at `position`. Text and images do not count.
    pub fn fill_at(&mut self, position: Point<Pixels>) -> Option<Background> {
        self.cx.update(|window, _| {
            let at = position.scale(window.scale_factor());
            let quads = window.painted_quads().into_iter();
            let mut shown = quads.rev().filter(|quad| {
                !quad.background.is_transparent()
                    && quad.content_mask.bounds.contains(&at)
                    && is_inside(quad, at)
            });
            shown.next().map(|quad| quad.background)
        })
    }

    /// Whether each row of [`crate::sample::uneven_rows`] begins and ends at the nearest pixel, if
    /// the first one begins `top` points below the top of `origin`, or of the window. Asks on
    /// screens of several scales.
    pub fn assert_rows_from(&mut self, origin: Option<&'static str>, top: f32) {
        for scale in [1., 1.25, 1.5, 2.] {
            self.cx.update(|window, _| {
                window.set_scale_factor(scale);
                window.refresh();
            });
            self.cx.run_until_parked();
            let edges = self.cx.update(|window, _| {
                let quads = window.painted_quads();
                [0xff0000, 0x00ff00, 0x0000ff].map(|color| {
                    let mut found = quads.iter().filter(|it| it.background == rgb(color).into());
                    let bounds = found.next().expect("the row is painted").bounds;
                    [bounds.top().as_f32(), bounds.bottom().as_f32()]
                })
            });
            let top = top + origin.map_or(0., |it| f32::from(self.at(it).top()));
            let exact = [[0., 20.4], [20.4, 50.6], [50.6, 70.6]].map(|row| row.map(|it| it + top));
            for (edge, exact) in edges.concat().into_iter().zip(exact.concat()) {
                let off = edge - exact * scale;
                assert!(
                    off.abs() < 0.51,
                    "{edge} is {off} off at {scale}: {edges:?}"
                );
            }
        }
    }

    /// What shows of the boxes with this fill, from the top left of `origin`:
    /// left, top, width and height.
    pub fn boxes(&mut self, origin: &'static str, color: u32) -> Vec<[f32; 4]> {
        let origin = self.at(origin).origin;
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let mut boxes: Vec<(Bounds<_>, Bounds<ScaledPixels>)> = Vec::new();
            for quad in window.painted_quads() {
                let shown = quad.bounds.intersect(&quad.content_mask.bounds);
                if quad.background != rgb(color).into() || shown.is_empty() {
                    continue;
                }
                // A box with round corners is painted in pieces.
                match boxes.last_mut() {
                    Some((bounds, whole)) if *bounds == quad.bounds => *whole = whole.union(&shown),
                    _ => boxes.push((quad.bounds, shown)),
                }
            }
            let boxes = boxes.into_iter().map(|(_, shown)| {
                [
                    shown.origin.x.as_f32() / scale - f32::from(origin.x),
                    shown.origin.y.as_f32() / scale - f32::from(origin.y),
                    shown.size.width.as_f32() / scale,
                    shown.size.height.as_f32() / scale,
                ]
            });
            boxes.collect()
        })
    }
}

/// Whether the point is in the box and not cut off by one of its round corners.
fn is_inside(quad: &Quad, at: Point<ScaledPixels>) -> bool {
    let bounds = quad.bounds;
    let radii = quad.corner_radii;
    let corners = [
        (bounds.origin, radii.top_left, (1., 1.)),
        (bounds.top_right(), radii.top_right, (-1., 1.)),
        (bounds.bottom_right(), radii.bottom_right, (-1., -1.)),
        (bounds.bottom_left(), radii.bottom_left, (1., -1.)),
    ];
    bounds.contains(&at)
        && corners.into_iter().all(|(corner, radius, (across, down))| {
            let radius = radius.as_f32();
            let x = (at.x - corner.x).as_f32() * across - radius;
            let y = (at.y - corner.y).as_f32() * down - radius;
            x >= 0. || y >= 0. || x * x + y * y <= radius * radius
        })
}

impl Scene<'_> {
    /// Presses at `from` and goes on along `way`. Tells where the pointer is then.
    pub fn pull(&mut self, from: Point<Pixels>, way: &[(f32, f32, u64)]) -> Point<Pixels> {
        self.cx
            .simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        self.pull_on(from, way)
    }

    /// Goes on with the button down. Each step has x and y from `from`, and the
    /// ms since the step before.
    pub fn pull_on(&mut self, from: Point<Pixels>, way: &[(f32, f32, u64)]) -> Point<Pixels> {
        let mut at = from;
        for &(x, y, ms) in way {
            self.cx.executor().advance_clock(Duration::from_millis(ms));
            at = from + point(px(x), px(y));
            self.cx
                .simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        }
        self.cx.run_until_parked();
        at
    }

    /// Turns the wheel of a mouse, which counts in lines.
    pub fn wheel_lines(&mut self, position: Point<Pixels>, by: Point<f32>) {
        self.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(by),
            ..Default::default()
        });
        self.cx.run_until_parked();
    }
}

/// One line around a box: its colour, its width, and how far its outer edge is outside the box.
pub type Line = (u32, f32, f32);

/// The ring of a browser, the lowest line first.
pub const BROWSER_RING: [Line; 2] = [(0xffffff, 2., 2.), (0x101010, 2., 1.)];

impl Scene<'_> {
    /// The lines that run around the box at the same distance on all sides, with round corners
    /// and nothing in them.
    pub fn lines_around(&mut self, selector: &'static str) -> Vec<Line> {
        let bounds = self.at(selector);
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let bounds = bounds.scale(scale);
            let mut lines = Vec::new();
            for quad in window.painted_quads() {
                let reach = bounds.origin.x - quad.bounds.origin.x;
                let width = quad.border_widths.top.max(quad.border_widths.left);
                let is_around = reach.as_f32().abs() <= 4. * scale
                    && quad.bounds == bounds.dilate(reach)
                    && quad.background.is_transparent();
                if !is_around || width.as_f32() == 0. || quad.border_color.a == 0. {
                    continue;
                }
                let color = u32::from(Rgba::from(quad.border_color)) >> 8;
                let line = (color, width.as_f32() / scale, reach.as_f32() / scale);
                // A line with round corners is painted in pieces.
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
            lines
        })
    }

    /// How round the lines around the box are on their outside, the lowest line first.
    pub fn radii_around(&mut self, selector: &'static str) -> Vec<f32> {
        let bounds = self.at(selector);
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let bounds = bounds.scale(scale);
            let quads = window.painted_quads().into_iter();
            let lines = quads.filter(|quad| {
                let reach = bounds.origin.x - quad.bounds.origin.x;
                reach > gpui::ScaledPixels::from(0.)
                    && quad.bounds == bounds.dilate(reach)
                    && quad.background.is_transparent()
            });
            let mut radii: Vec<_> = lines
                .map(|quad| quad.corner_radii.top_left.as_f32() / scale)
                .collect();
            radii.dedup();
            radii
        })
    }

    /// Whether the line around some box shows at `position`.
    pub fn shows_line_at(&mut self, position: Point<Pixels>) -> bool {
        self.cx.update(|window, _| {
            let at = position.scale(window.scale_factor());
            let mut quads = window.painted_quads().into_iter();
            quads.any(|quad| {
                quad.border_widths.top.as_f32() > 0.
                    && quad.content_mask.bounds.contains(&at)
                    && quad.bounds.contains(&at)
            })
        })
    }
}

impl Scene<'_> {
    /// The app gives the slot this width, and no height.
    pub fn hug_height(&mut self, width: f32) {
        self.page.update(self.cx, |page, cx| {
            page.slot = size(px(width).into(), Length::Auto);
            cx.notify();
        });
        self.cx.run_until_parked();
    }
}

impl Scene<'_> {
    /// The colour at `position`, with all boxes painted over each other on a white
    /// window. Text and images do not count.
    pub fn color_at(&mut self, position: Point<Pixels>) -> u32 {
        self.cx.update(|window, _| {
            let at = position.scale(window.scale_factor());
            let quads = window.painted_quads().into_iter();
            let shown = quads
                .filter(|quad| quad.content_mask.bounds.contains(&at) && is_inside(quad, at))
                .fold(rgb(0xFFFFFF), |below, quad| {
                    let fill = quad.background.as_solid().expect("a plain colour");
                    let shown = below.blend(fill.into());
                    if is_on_border(&quad, at) {
                        shown.blend(quad.border_color.into())
                    } else {
                        shown
                    }
                });
            [shown.r, shown.g, shown.b]
                .into_iter()
                .fold(0, |color, part| color << 8 | (part * 255.).round() as u32)
        })
    }
}

fn is_on_border(quad: &Quad, at: Point<ScaledPixels>) -> bool {
    let mut inside = *quad;
    inside.bounds = quad.bounds.extend(quad.border_widths.map(|width| -*width));
    inside.corner_radii = quad
        .corner_radii
        .map(|radius| *radius - quad.border_widths.top);
    !is_inside(&inside, at)
}

impl Scene<'_> {
    /// What assistive technology finds in everything with this role. What lies
    /// in something is indented below it. An item says which one of how many it
    /// is, as Windows and Linux tell it: it counts itself from 0, and the list
    /// around it knows how many there are.
    pub fn outline(&mut self, role: &str) -> Vec<String> {
        let tree = self.accessibility();
        let mut lines = Vec::new();
        let mut open = vec![(tree["root"].clone(), None, Value::Null)];
        while let Some((id, depth, count)) = open.pop() {
            let node = &tree["nodes"][id.as_str().unwrap()];
            let aria = &node["aria"];
            let depth = depth.or((aria["role"] == role).then_some(0));
            if let Some(depth) = depth {
                let words = [&aria["role"], &aria["label"], &aria["value"]];
                let words: Vec<&str> = words.into_iter().filter_map(Value::as_str).collect();
                let mut line = format!("{}{}", "  ".repeat(depth), words.join(" "));
                if let Some(place) = aria["position_in_set"].as_u64() {
                    line += &format!(", {} of {count}", place + 1);
                }
                lines.push(line);
            }
            let count = match &aria["size_of_set"] {
                Value::Null => count,
                own => own.clone(),
            };
            let children = node["children"].as_array().into_iter().flatten().rev();
            open.extend(children.map(|it| (it.clone(), depth.map(|it| it + 1), count.clone())));
        }
        lines
    }
}

/// What a user can do with the text of a scene.
impl Scene<'_> {
    /// Clicks this many times without a pause.
    pub fn click_times(&mut self, position: Point<Pixels>, times: usize, modifiers: Modifiers) {
        for click_count in 1..=times {
            self.press_down(position, click_count, modifiers);
            self.cx.simulate_event(gpui::MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count,
            });
        }
        self.cx.run_until_parked();
    }

    pub fn press_down(&mut self, position: Point<Pixels>, click_count: usize, keys: Modifiers) {
        self.cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: keys,
            click_count,
            first_mouse: false,
        });
    }

    /// What Ctrl+C puts on the clipboard, which is empty before.
    pub fn copied(&mut self) -> String {
        self.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        self.press("ctrl-c");
        let copied = self.cx.read_from_clipboard();
        copied.and_then(|it| it.text()).unwrap_or_default()
    }

    /// Presses the button "send" and waits until the form is validated, also
    /// when a text was typed just before.
    pub fn hand_in(&mut self) {
        self.click("send");
        self.wait(2.);
    }

    /// Closes the window. The app keeps the scene, and shows it alone in another window of the
    /// same size once `meanwhile` is over.
    pub async fn change_window(&mut self, meanwhile: impl FnOnce(&mut Self)) {
        let bounds = self.cx.update(|window, _| {
            window.remove_window();
            window.window_bounds()
        });
        self.cx.run_until_parked();
        meanwhile(self);
        self.cx.run_until_parked();
        let options = WindowOptions {
            window_bounds: Some(bounds),
            ..WindowOptions::default()
        };
        let view = self.view.clone();
        let window = self
            .cx
            .cx
            .update(|cx| cx.open_window(options, |_, _| view))
            .await;
        *self.cx = VisualTestContext::from_window(window.unwrap().into(), self.cx);
        self.cx.run_until_parked();
    }
}

/// Where the keyboard is.
impl Scene<'_> {
    /// What has the focus. The boxes of a pager have no name of their own, so each is called by
    /// what it is, and a page by its first words. "scene" is the scene itself, "" anything else
    /// that a screen reader does not find.
    pub fn stop(&mut self) -> String {
        let focus = self
            .view
            .read_with(self.cx, |view, cx| view.focus_handle(cx));
        let is_scene = self.cx.update(|window, _| focus.is_focused(window));
        let tree = self.accessibility();
        let id = tree["gpui_focus"].as_str().unwrap_or_default();
        let node = &tree["nodes"][id];
        // Such as `NamedInteger("page", 4)`.
        let part = node["element_id"]
            .as_str()
            .and_then(|it| it.split('"').nth(1));
        match part {
            Some("page") => format!("page: {}", first_words(&tree, id)),
            Some("pages") => "pager".to_owned(),
            Some("controller") => "controller".to_owned(),
            _ if is_scene => "scene".to_owned(),
            _ => words_of(node).to_owned(),
        }
    }

    /// What the tab key comes to until it is back where it started.
    pub fn round(&mut self) -> Vec<String> {
        let start = self.stop();
        let mut stops = Vec::new();
        while stops.last() != Some(&start) {
            assert!(stops.len() < 20, "{start} does not come back: {stops:?}");
            self.press("tab");
            stops.push(self.stop());
        }
        stops
    }
}

/// The first text in the node `id`. What only has a name is no text.
fn first_words(tree: &Value, id: &str) -> String {
    let node = &tree["nodes"][id];
    if let Some(own) = node["aria"]["value"].as_str() {
        return own.to_owned();
    }
    let children = node["children"].as_array().into_iter().flatten();
    let mut words = children.map(|child| first_words(tree, child.as_str().unwrap()));
    words.find(|it| !it.is_empty()).unwrap_or_default()
}

fn words_of(node: &Value) -> &str {
    let words = [&node["aria"]["label"], &node["aria"]["value"]];
    words
        .into_iter()
        .find_map(Value::as_str)
        .unwrap_or_default()
}

/// The name of what has the focus in a window with more than one scene, or its id if it has none.
pub fn focused_name(cx: &mut VisualTestContext) -> String {
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json());
    let tree: Value = serde_json::from_str(&tree.unwrap()).unwrap();
    let node = &tree["nodes"][tree["gpui_focus"].as_str().unwrap_or_default()];
    match words_of(node) {
        "" => node["element_id"].to_string(),
        words => words.to_owned(),
    }
}

impl Scene<'_> {
    /// Whether a link was opened. Leaves the events for others to read.
    pub fn has_opened_url(&self) -> bool {
        let events = self.events.borrow();
        events
            .iter()
            .any(|event| matches!(event, SceneViewEvent::OpenUrl(_)))
    }
}

impl Scene<'_> {
    /// The shadows, from the top left of `origin`: left, top, width and height without the blur,
    /// the blur, the radius of the top left corner, and the colour.
    pub fn shadows(&mut self, origin: &'static str) -> Vec<([f32; 4], f32, f32, u32)> {
        let origin = self.at(origin).origin;
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let origin = origin.scale(scale);
            let shadows = window.rendered_scene().shadows.iter().map(|shadow| {
                let length = |it: ScaledPixels| it.as_f32() / scale;
                let (at, size) = (
                    shadow.shape_bounds.origin - origin,
                    shadow.shape_bounds.size,
                );
                (
                    [at.x, at.y, size.width, size.height].map(length),
                    length(shadow.blur_radius),
                    length(shadow.shape_corner_radii.top_left),
                    u32::from(Rgba::from(shadow.color)) >> 8,
                )
            });
            shadows.collect()
        })
    }
}

impl Scene<'_> {
    /// The middle of each picture, also of one that is partly cut off, from the top left of `origin`.
    pub fn picture_middles(&mut self, origin: &'static str) -> Vec<Point<Pixels>> {
        let origin = self.at(origin).origin;
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let pictures = window.rendered_scene().polychrome_sprites.iter();
            let middles = pictures.map(|it| it.bounds.center().map(|at| px(at.as_f32() / scale)));
            middles.map(|at| at - origin).collect()
        })
    }
}

impl Scene<'_> {
    /// The colours of the paths over this place, the lowest first. A box is a path if its corners
    /// are too round for GPUI's boxes.
    pub fn paths_at(&mut self, position: Point<Pixels>) -> Vec<u32> {
        self.cx.update(|window, _| {
            let at = position.scale(window.scale_factor());
            let paths = window.rendered_scene().paths.iter();
            paths.filter_map(|path| color_of_path(path, at)).collect()
        })
    }

    /// The colours of the boxes and paths over this place. A plain box is a box of GPUI.
    pub fn colors_at(&mut self, position: Point<Pixels>) -> Vec<u32> {
        let fill = self.fill_at(position).and_then(|fill| fill.as_solid());
        let fill = fill.map(|fill| u32::from(Rgba::from(fill)) >> 8);
        let paths = self.paths_at(position).into_iter();
        fill.into_iter().chain(paths).collect()
    }
}

/// Counts what the outline does left of the place, as GPUI's shader for paths.
fn color_of_path(path: &PaintedPath, at: Point<ScaledPixels>) -> Option<u32> {
    let (mut paints, mut curves, mut tiles) = (Vec::new(), Vec::new(), Vec::new());
    path.append_to(&mut paints, &mut curves, &mut tiles);
    let (x, y) = (at.x.as_f32(), at.y.as_f32());
    let is_in = |tile: &&PathTile| {
        (tile.top_left.x..tile.bottom_right.x).contains(&x)
            && (tile.top_left.y..tile.bottom_right.y).contains(&y)
    };
    let tile = tiles.iter().find(is_in)?;
    let paint = &paints[tile.paint as usize];
    let from = tile.curve_start as usize;
    let mut winding = tile.backdrop as f32;
    for curve in &curves[from..from + tile.curve_count as usize] {
        if (curve.p0.y..curve.p1.y).contains(&y) {
            let part = |t: f32| (curve.a.y * t + curve.b.y) * t + curve.p0.y;
            let (mut low, mut high) = (0., 1.);
            for _ in 0..24 {
                let middle = (low + high) / 2.;
                *(if part(middle) < y {
                    &mut low
                } else {
                    &mut high
                }) = middle;
            }
            if (curve.a.x * low + curve.b.x) * low + curve.p0.x <= x {
                winding += curve.sign;
            }
        }
        for (end, step) in [(curve.p0, curve.sign), (curve.p1, -curve.sign)] {
            if end.x <= tile.reference.x {
                let is_above = |line: f32| f32::from(u8::from(end.y <= line));
                winding -= step * (is_above(y) - is_above(tile.reference.y));
            }
        }
    }
    let is_inside = winding.rem_euclid(2.) >= 0.5 && paint.content_mask.bounds.contains(&at);
    let color = paint.color.as_solid().expect("a plain colour");
    is_inside.then(|| u32::from(Rgba::from(color)) >> 8)
}

impl Scene<'_> {
    /// Whether a picture covers this place and no round corner of it is there.
    pub fn shows_picture_at(&mut self, position: Point<Pixels>) -> bool {
        self.cx.update(|window, _| {
            let at = position.scale(window.scale_factor());
            let mut pictures = window.rendered_scene().polychrome_sprites.iter();
            pictures.any(|it| {
                let radius = it.corner_radii.map(|radius| radius.as_f32());
                let (near, far) = (at - it.bounds.origin, it.bounds.bottom_right() - at);
                let is_in = |radius: f32, across: ScaledPixels, down: ScaledPixels| {
                    let rest = |length: ScaledPixels| (radius - length.as_f32()).max(0.);
                    rest(across).hypot(rest(down)) <= radius
                };
                it.bounds.contains(&at)
                    && it.content_mask.bounds.contains(&at)
                    && is_in(radius.top_left, near.x, near.y)
                    && is_in(radius.top_right, far.x, near.y)
                    && is_in(radius.bottom_right, far.x, far.y)
                    && is_in(radius.bottom_left, near.x, far.y)
            })
        })
    }
}

impl Scene<'_> {
    /// The part in sight of each box that is painted with a border of this colour, as its left,
    /// top, right and bottom.
    pub fn lines_in_sight(&mut self, color: u32) -> Vec<[f32; 4]> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let lines = quads.filter(|quad| {
                quad.border_widths.top.as_f32() > 0.
                    && u32::from(Rgba::from(quad.border_color)) >> 8 == color
            });
            let seen = lines.map(|quad| quad.bounds.intersect(&quad.content_mask.bounds));
            let seen =
                seen.filter(|it| it.size.width.as_f32() > 0. && it.size.height.as_f32() > 0.);
            seen.map(|it| {
                let (near, far) = (it.origin, it.bottom_right());
                [near.x, near.y, far.x, far.y].map(|side| side.as_f32() / scale)
            })
            .collect()
        })
    }
}

impl Scene<'_> {
    /// The role of what has the focus.
    pub fn focused_role(&mut self) -> String {
        let tree = self.accessibility();
        let node = tree["gpui_focus"].as_str().unwrap_or_default();
        let role = &tree["nodes"][node]["aria"]["role"];
        role.as_str().unwrap_or_default().to_owned()
    }

    /// How many shadows there are at this place, wherever they are blurred to.
    pub fn shadows_at(&mut self, position: Point<Pixels>) -> usize {
        self.cx.update(|window, _| {
            let at = position.scale(window.scale_factor());
            let shadows = window.rendered_scene().shadows.iter();
            let shown = shadows
                .filter(|it| it.shape_bounds.contains(&at) && it.content_mask.bounds.contains(&at));
            shown.count()
        })
    }

    /// How many paths the window paints. Each costs time to make and to draw.
    pub fn paths(&mut self) -> usize {
        self.cx
            .update(|window, _| window.rendered_scene().paths.len())
    }
}

impl Scene<'_> {
    /// Where the picture of the last letter is on the screen, in pixels of that.
    pub fn last_letter(&mut self) -> Point<f32> {
        self.cx.update(|window, _| {
            let scene = window.rendered_scene();
            let gray = scene.monochrome_sprites.iter().map(|it| it.bounds);
            let clear = scene.subpixel_sprites.iter().map(|it| it.bounds);
            let bounds = gray.chain(clear).last().expect("a letter is painted");
            bounds.origin.map(|length| length.as_f32())
        })
    }
}
