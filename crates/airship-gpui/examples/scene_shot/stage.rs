//! The window, and what it shows behind the scene.

use airship_gpui::{AirshipLayer, scene_view::SceneView, ui::FocusScope};
use gpui::{
    App, Bounds, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Rgba,
    Role, StatefulInteractiveElement, Styled, Window, WindowBounds, WindowKind, WindowOptions, div,
    point, px, size,
};

use crate::{args::Viewport, tree::ANCHOR};

/// The gap between the window and the corner of the display.
const MARGIN: f32 = 16.0;

/// What the window shows over its background.
pub enum Content {
    Empty,
    /// A scene file, drawn without the SDK.
    Scene(Entity<SceneView>),
    /// Whatever the SDK shows.
    Layer(Entity<AirshipLayer>),
}

/// The root of the window. Its node in the accessibility tree marks the viewport.
pub struct Stage {
    background: Rgba,
    content: Content,
}

impl Stage {
    pub fn new(background: [u8; 3]) -> Self {
        let [red, green, blue] = background;
        Self {
            background: Rgba {
                r: f32::from(red) / 255.0,
                g: f32::from(green) / 255.0,
                b: f32::from(blue) / 255.0,
                a: 1.0,
            },
            content: Content::Empty,
        }
    }

    pub fn show(&mut self, content: Content, cx: &mut Context<Self>) {
        self.content = content;
        cx.notify();
    }
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.content {
            Content::Empty => None,
            // As the layer of the SDK holds a scene.
            Content::Scene(scene) => Some(div().absolute().child(scene.clone()).into_any_element()),
            Content::Layer(layer) => Some(layer.clone().into_any_element()),
        };
        div()
            .id("stage")
            .role(Role::Group)
            .aria_label(ANCHOR)
            .focus_scope()
            .size_full()
            .bg(self.background)
            .children(content)
    }
}

/// A window of the size of the viewport in the bottom right corner of the main display. It has
/// no frame, cannot be moved or resized, and does not take the keyboard when it opens.
pub fn window_options(viewport: Viewport, cx: &App) -> WindowOptions {
    let extent = size(px(viewport.w as f32), px(viewport.h as f32));
    let origin = cx
        .primary_display()
        .map_or(point(px(0.0), px(0.0)), |display| {
            let visible = display.visible_bounds();
            point(
                visible.origin.x + visible.size.width - extent.width - px(MARGIN),
                visible.origin.y + visible.size.height - extent.height - px(MARGIN),
            )
        });
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, extent))),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..WindowOptions::default()
    }
}
