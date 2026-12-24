//! Where a scene is on screen: over the window, at an edge of it, or in the
//! element that holds it.

mod banner;
mod embedded;
mod modal;
mod transition;

use airship_layout::model::{
    AccessibilityActionKind, Border, ConstrainedSize, Dimension, LayoutColor, Presentation, Shadow,
    Size,
};
use airship_layout::report::Resolution;
use airship_layout::scene::SceneEvent;
use gpui::{
    Anchored, AnyElement, Bounds, Context, Div, KeyDownEvent, Length, Pixels, Stateful, Window,
    anchored, canvas, div, point, prelude::*, px, relative,
};

pub(crate) use banner::BannerMotion;
pub(crate) use transition::{ease, exit_duration};

use crate::scene_view::SceneView;
use crate::style::{self, Extent, Slot};

/// The box that a placement puts around the layout.
struct Panel {
    size: ConstrainedSize,
    border: Border,
    background: Option<LayoutColor>,
    shadow: Option<Shadow>,
    /// Whether a percentage of the height means something here.
    has_height: bool,
}

impl SceneView {
    pub(crate) fn present(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.state.layout().clone();
        let environment = self.state.environment();
        match &layout.presentation {
            Presentation::Modal(modal) => {
                let placement = modal.placements.resolve(environment);
                self.present_modal(modal, placement, window, cx)
            }
            Presentation::Banner(banner) => {
                let placement = banner.placements.resolve(environment);
                self.present_banner(placement, window, cx)
            }
            Presentation::Embedded(embedded) => {
                let placement = embedded.placements.resolve(environment);
                self.present_embedded(placement, window, cx)
            }
        }
    }

    pub(crate) fn is_modal(&self) -> bool {
        matches!(self.state.layout().presentation, Presentation::Modal(_))
    }

    /// The layout in its box, with the keys that work everywhere in it.
    fn draw_panel(
        &mut self,
        panel: Panel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let size = &panel.size;
        let outer = Size {
            width: size.width,
            height: size.height,
            aspect_ratio: size.aspect_ratio,
        };
        let mut parent = Slot::FILL;
        if !panel.has_height {
            parent.height = Extent::Hug;
        }
        let slot = Slot::new(outer, parent);
        let corners = panel.border.corners();
        let border_width = panel.border.stroke_width.unwrap_or(0.).max(0.);
        let inside = slot
            .within_wrapper()
            .with_corners(style::inside_border(corners, border_width));
        let view = self.state.layout().view.clone();
        let content = self.draw(&view, inside, window, cx);

        let mut element = div()
            .id("panel")
            .debug_selector(|| "panel".into())
            .relative()
            .flex()
            .flex_col();
        element = style::round(slot.apply(element), corners)
            .max_w_full()
            .max_h_full();
        let limits = element.style();
        limits.min_size.width = size.min_width.map(length).or(limits.min_size.width);
        limits.min_size.height = size.min_height.map(length).or(limits.min_size.height);
        limits.max_size.width = size.max_width.map(length).or(limits.max_size.width);
        limits.max_size.height = size.max_height.map(length).or(limits.max_size.height);
        if let Some(color) = &panel.background {
            element = element.bg(style::hsla(self.state.color(color)));
        }
        if let Some(color) = &panel.border.stroke_color
            && border_width > 0.
        {
            element = element
                .border(style::points(border_width))
                .border_color(style::hsla(self.state.color(color)));
        }
        let shadow = panel.shadow.as_ref();
        if let Some(shadow) = shadow.and_then(|it| style::shadow(it, &self.state)) {
            element = element.shadow(vec![shadow]);
        }
        element
            .overflow_hidden()
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.is_press_taken = false))
            .child(self.measure_frame(cx))
            .children(content)
    }

    /// Tells the scene how large it is, for the selectors that ask.
    fn measure_frame(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scene = cx.weak_entity();
        let known = self.state.environment().frame;
        canvas(
            move |bounds: Bounds<Pixels>, window, cx| {
                let frame = crate::scene_view::extent(bounds.size);
                let is_same = known.is_some_and(|known| {
                    (known.width - frame.width).abs() < 0.5
                        && (known.height - frame.height).abs() < 0.5
                });
                if is_same {
                    return;
                }
                window.defer(cx, move |window, cx| {
                    scene
                        .update(cx, |scene, cx| {
                            let mut environment = scene.state.environment().clone();
                            environment.frame = Some(frame);
                            scene.set_environment(environment, window, cx);
                        })
                        .ok();
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn press_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let pager = self.first_pager();
        let is_used = match event.keystroke.key.as_str() {
            "escape" => {
                let is_handled = pager.is_some_and(|pager| {
                    self.run_page_action(pager, AccessibilityActionKind::Escape, window, cx)
                });
                if !is_handled && self.is_embedded() {
                    return;
                }
                if !is_handled {
                    self.apply(
                        SceneEvent::DismissRequested(Resolution::UserDismissed),
                        window,
                        cx,
                    );
                }
                true
            }
            key @ ("left" | "right") => {
                pager.is_some_and(|pager| self.turn_page(pager, key == "right", window, cx))
            }
            _ => false,
        };
        if is_used {
            cx.stop_propagation();
        }
    }

    fn is_embedded(&self) -> bool {
        matches!(self.state.layout().presentation, Presentation::Embedded(_))
    }
}

fn length(dimension: Dimension) -> Length {
    match dimension {
        Dimension::Points(value) => style::points(value).into(),
        Dimension::Percent(value) => relative(value as f32 / 100.).into(),
        Dimension::Auto => Length::Auto,
    }
}

/// An element that covers the window from wherever it is rendered.
fn over_window(layer: impl IntoElement) -> Anchored {
    anchored().position(point(px(0.), px(0.))).child(layer)
}
