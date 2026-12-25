//! The window, and what it shows behind the scene.

use airship_gpui::{
    AirshipLayer, EmbeddedView,
    layout::model::Presentation,
    scene_view::SceneView,
    ui::{FocusScope, track_presses},
};
use gpui::{
    App, Bounds, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Rgba, Role, StatefulInteractiveElement, Styled, Window, WindowBounds, WindowKind,
    WindowOptions, div, point, prelude::FluentBuilder, px, size,
};

use crate::{
    args::{Embedded, Font, Viewport},
    tree::ANCHOR,
};

/// The gap between the window and the corner of the display.
const MARGIN: f32 = 16.0;

/// What the window shows over its background.
pub enum Content {
    Empty,
    /// A scene file, drawn without the SDK.
    Scene {
        view: Entity<SceneView>,
        place: Place,
    },
    /// Whatever the SDK shows.
    Layer {
        layer: Entity<AirshipLayer>,
        embedded: Option<(Embedded, Entity<EmbeddedView>)>,
    },
}

/// Where a scene goes.
#[derive(Clone, Copy)]
pub enum Place {
    /// Over the window, as the layer of the SDK holds a modal or a banner.
    Over,
    /// In a place of the app that the scene is made for. Here that place is the whole window.
    Within,
}

impl Place {
    pub fn of(presentation: &Presentation) -> Self {
        match presentation {
            Presentation::Modal(_) | Presentation::Banner(_) => Self::Over,
            Presentation::Embedded(_) => Self::Within,
        }
    }
}

/// The root of the window. Its node in the accessibility tree marks the viewport.
pub struct Stage {
    background: Rgba,
    font: Option<Font>,
    content: Content,
}

pub fn opaque([red, green, blue]: [u8; 3]) -> Rgba {
    Rgba {
        r: f32::from(red) / 255.0,
        g: f32::from(green) / 255.0,
        b: f32::from(blue) / 255.0,
        a: 1.0,
    }
}

impl Stage {
    pub fn new(background: [u8; 3], font: Option<Font>) -> Self {
        Self {
            background: opaque(background),
            font,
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
            Content::Scene { view, place } => {
                let holder = match place {
                    Place::Over => div().absolute(),
                    Place::Within => div().size_full(),
                };
                Some(holder.child(view.clone()).into_any_element())
            }
            Content::Layer { layer, .. } => Some(layer.clone().into_any_element()),
        };
        let place = match &self.content {
            Content::Layer { embedded, .. } => {
                embedded.as_ref().map(|(place, view)| within(place, view))
            }
            _ => None,
        };
        div()
            .id("stage")
            .role(Role::Group)
            .aria_label(ANCHOR)
            .focus_scope()
            .size_full()
            .bg(self.background)
            .when_some(self.font.clone(), |stage, font| {
                stage.font_family(font.family).text_size(px(font.size))
            })
            .child(track_presses())
            .children(place)
            .children(content)
    }
}

/// The place in the corner of the window, with the view in the middle of its height as an element
/// of a page has it. A view that is higher begins at the top.
fn within(place: &Embedded, view: &Entity<EmbeddedView>) -> Div {
    let room = || div().flex_1();
    div()
        .absolute()
        .top_0()
        .left_0()
        .w(px(place.width as f32))
        .h(px(place.height as f32))
        .flex()
        .flex_col()
        .child(room())
        .child(view.clone())
        .child(room())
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
