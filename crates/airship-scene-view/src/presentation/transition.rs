use std::time::Duration;

use airship_layout::model::{
    HorizontalPosition, Motion, Position, Presentation, Transition, VerticalPosition,
};
use airship_layout::scene::SceneState;
use gpui::{Context, Pixels, Point, Size, Window, point, px};

use crate::scene_view::{Phase, SceneView};
use crate::style;

/// The app cannot be used while a modal leaves, so that may not take forever.
const LONGEST_DURATION: u64 = 3000;
/// How far out of its corner an embedded scene that explodes starts, as a part of its size.
const EXPLODE_SHIFT: f32 = 0.15;

/// Fast at first, then slower, from 0 to 1.
pub(crate) fn ease(part: f32) -> f32 {
    1. - (1. - part.clamp(0., 1.)).powi(3)
}

/// `cubic-bezier(x1, y1, x2, y2)` of CSS.
fn bezier([x1, y1, x2, y2]: [f32; 4], part: f32) -> f32 {
    let along = |first: f32, second: f32, t: f32| {
        let left = 1. - t;
        3. * first * t * left * left + 3. * second * t * t * left + t * t * t
    };
    let part = part.clamp(0., 1.);
    let (mut low, mut high) = (0., 1.);
    for _ in 0..20 {
        let middle = (low + high) / 2.;
        if along(x1, x2, middle) < part {
            low = middle;
        } else {
            high = middle;
        }
    }
    along(y1, y2, high)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    In,
    Out,
}

impl Way {
    /// How much of a modal or banner is there after `part` of the time: the `ease-in` and the
    /// `ease-out` of CSS, as in the Web SDK.
    fn there(self, part: f32) -> f32 {
        match self {
            Self::In => bezier([0.42, 0., 1., 1.], part),
            Self::Out => 1. - bezier([0., 0., 0.58, 1.], part),
        }
    }
}

/// How a scene comes or goes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Passage {
    motion: Motion,
    duration: Duration,
}

impl Passage {
    /// What the layout says, and what the Web SDK does where it says nothing.
    fn of(state: &SceneState, way: Way) -> Option<Self> {
        let environment = state.environment();
        let stated = |transition: Option<Transition>| {
            let transition = transition?;
            match way {
                Way::In => transition.enter,
                Way::Out => transition.exit,
            }
        };
        let (stated, default) = match &state.layout().presentation {
            Presentation::Modal(modal) => {
                let default = match way {
                    Way::In => (Motion::Fade, 200),
                    Way::Out => (Motion::Fade, 300),
                };
                let placement = modal.placements.resolve(environment);
                (stated(placement.transition), default)
            }
            Presentation::Banner(banner) => {
                let placement = banner.placements.resolve(environment);
                let default = (Motion::Slide { edge: None }, 300);
                (stated(placement.transition), default)
            }
            Presentation::Embedded(embedded) => {
                let placement = embedded.placements.resolve(environment);
                let effect = stated(placement.transition)?;
                (Some(effect), (effect.motion, 300))
            }
        };
        let duration = stated.and_then(|it| it.duration_milliseconds);
        Some(Self {
            motion: stated.map_or(default.0, |it| it.motion),
            duration: Duration::from_millis(duration.unwrap_or(default.1).min(LONGEST_DURATION)),
        })
    }
}

pub(crate) fn exit_duration(state: &SceneState) -> Duration {
    Passage::of(state, Way::Out).map_or(Duration::ZERO, |it| it.duration)
}

/// Where a scene that comes or goes is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Appearance {
    pub opacity: f32,
    pub shift: Point<Pixels>,
    /// How much of the shade behind a modal shows. It fades however the modal moves.
    pub shade: f32,
}

impl Appearance {
    const SETTLED: Self = Self {
        opacity: 1.,
        shift: Point {
            x: px(0.),
            y: px(0.),
        },
        shade: 1.,
    };

    /// `there` goes from 0, not there at all, to 1. The panel of a modal lies in the shade, if
    /// it has one, so that the opacity of the shade counts for it too.
    fn of_modal(
        motion: Motion,
        there: f32,
        has_shade: bool,
        window: Size<Pixels>,
        is_rtl: bool,
    ) -> Self {
        let (own, from) = match motion {
            Motion::Fade => (there, Self::SETTLED.shift),
            Motion::Slide { edge } => (1., toward(edge.unwrap_or(BOTTOM), window, is_rtl)),
            Motion::Explode { corner } => (1., toward(corner, window, is_rtl)),
        };
        Self {
            opacity: if has_shade { own * there } else { own },
            shift: from * (1. - there),
            shade: there,
        }
    }

    /// A banner that does not fade slides over its own edge, whatever edge or corner is stated.
    /// On its way out it fades as well.
    fn of_banner(motion: Motion, way: Way, there: f32, edge: Position, size: Size<Pixels>) -> Self {
        let fades = motion == Motion::Fade;
        let shift = if fades {
            Self::SETTLED.shift
        } else {
            toward(edge, size, false) * (1. - there)
        };
        Self {
            opacity: if fades || way == Way::Out { there } else { 1. },
            shift,
            shade: 1.,
        }
    }

    fn of_embedded(motion: Motion, there: f32, window: Size<Pixels>, is_rtl: bool) -> Self {
        let missing = 1. - there;
        let (opacity, shift) = match motion {
            Motion::Fade => (there, Self::SETTLED.shift),
            Motion::Slide { edge } => {
                let from = toward(edge.unwrap_or(BOTTOM), window, is_rtl);
                (1., from * missing)
            }
            Motion::Explode { corner } => {
                let from = toward(corner, window, is_rtl);
                (there, from * (missing * EXPLODE_SHIFT))
            }
        };
        Self {
            opacity,
            shift,
            shade: 1.,
        }
    }
}

const BOTTOM: Position = Position {
    horizontal: HorizontalPosition::Center,
    vertical: VerticalPosition::Bottom,
};

/// The way of a whole `size` toward `position`.
fn toward(position: Position, size: Size<Pixels>, is_rtl: bool) -> Point<Pixels> {
    let x = style::across(position.horizontal, is_rtl) * 2. - 1.;
    let y = style::down(position.vertical) * 2. - 1.;
    point(size.width * x, size.height * y)
}

impl SceneView {
    pub(super) fn modal_appearance(
        &self,
        has_shade: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Appearance {
        let viewport = window.viewport_size();
        let is_rtl = self.state.environment().is_rtl();
        self.passing(window, cx)
            .map_or(Appearance::SETTLED, |(passage, way, part)| {
                let there = way.there(part);
                Appearance::of_modal(passage.motion, there, has_shade, viewport, is_rtl)
            })
    }

    /// The banner sits at `edge` and has this size.
    pub(super) fn banner_appearance(
        &self,
        edge: Position,
        size: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Appearance {
        self.passing(window, cx)
            .map_or(Appearance::SETTLED, |(passage, way, part)| {
                Appearance::of_banner(passage.motion, way, way.there(part), edge, size)
            })
    }

    pub(super) fn embedded_appearance(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Appearance {
        let viewport = window.viewport_size();
        let is_rtl = self.state.environment().is_rtl();
        self.passing(window, cx)
            .map_or(Appearance::SETTLED, |(passage, way, part)| {
                let there = match way {
                    Way::In => ease(part),
                    Way::Out => 1. - ease(part),
                };
                Appearance::of_embedded(passage.motion, there, viewport, is_rtl)
            })
    }

    /// How the scene comes or goes right now, and the part of the time that has passed. Reads
    /// the clock, and asks for another frame while the scene moves.
    fn passing(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<(Passage, Way, f32)> {
        if cx.reduce_motion() {
            return None;
        }
        let (way, since) = match self.phase {
            Phase::Leaving { since } => (Way::Out, since),
            Phase::Shown { since } => (Way::In, since),
            Phase::Waiting | Phase::Closed => return None,
        };
        let passage = Passage::of(&self.state, way)?;
        let passed = cx.background_executor().now().duration_since(since);
        let part = passed.as_secs_f32() / passage.duration.as_secs_f32().max(0.001);
        if part >= 1. && way == Way::In {
            return None;
        }
        window.request_animation_frame();
        Some((passage, way, part))
    }
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    /// The curves of CSS at these parts of the time, worked out apart from this code.
    #[test]
    fn a_scene_follows_the_curves_of_css() {
        let rows = [
            (0., 0., 0.),
            (0.25, 0.0935, 0.3781),
            (0.5, 0.3154, 0.6846),
            (0.75, 0.6219, 0.9065),
            (1., 1., 1.),
            (7., 1., 1.),
        ];
        for (part, there, gone) in rows {
            assert!((Way::In.there(part) - there).abs() < 0.0005, "in at {part}");
            let left = 1. - Way::Out.there(part);
            assert!((left - gone).abs() < 0.0005, "out at {part}");
        }
    }

    #[test]
    fn start_is_the_right_edge_in_a_right_to_left_scene() {
        let edge = Some(Position {
            horizontal: HorizontalPosition::Start,
            vertical: VerticalPosition::Center,
        });
        let window = size(px(300.), px(80.));
        let half = Appearance::of_modal(Motion::Slide { edge }, 0.5, true, window, true);
        assert_eq!(half.shift, point(px(150.), px(0.)));
    }
}
