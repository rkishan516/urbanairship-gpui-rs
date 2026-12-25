use std::time::Duration;

use airship_layout::model::{Motion, Position, Presentation, Transition, TransitionEffect};
use airship_layout::scene::SceneState;
use gpui::{Context, Pixels, Point, Size, Window, point, px};

use crate::scene_view::{Phase, SceneView};
use crate::style;

const DEFAULT_DURATION: u64 = 300;
/// The app cannot be used while a modal leaves, so that may not take forever.
const LONGEST_DURATION: u64 = 3000;
/// How far out of its corner an exploding scene starts, as a part of its size.
const EXPLODE_SHIFT: f32 = 0.15;

/// Fast at first, then slower, from 0 to 1.
pub(crate) fn ease(part: f32) -> f32 {
    1. - (1. - part.clamp(0., 1.)).powi(3)
}

fn of(state: &SceneState) -> Option<Transition> {
    let environment = state.environment();
    let both = |motion| {
        let effect = TransitionEffect {
            duration_milliseconds: None,
            motion,
        };
        Transition {
            enter: effect,
            exit: effect,
        }
    };
    match &state.layout().presentation {
        Presentation::Banner(banner) => {
            let placement = banner.placements.resolve(environment);
            let slide = || both(Motion::Slide { edge: None });
            Some(placement.transition.unwrap_or_else(slide))
        }
        Presentation::Modal(modal) => {
            let placement = modal.placements.resolve(environment);
            Some(placement.transition.unwrap_or_else(|| both(Motion::Fade)))
        }
        Presentation::Embedded(embedded) => embedded.placements.resolve(environment).transition,
    }
}

fn duration(effect: TransitionEffect) -> Duration {
    let duration = effect.duration_milliseconds.unwrap_or(DEFAULT_DURATION);
    Duration::from_millis(duration.min(LONGEST_DURATION))
}

pub(crate) fn exit_duration(state: &SceneState) -> Duration {
    of(state).map_or(Duration::ZERO, |it| duration(it.exit))
}

/// Where a scene that comes or goes is right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Appearance {
    pub opacity: f32,
    pub shift: Point<Pixels>,
    /// How much of the shade behind a modal shows. It fades however the scene
    /// moves, as the Android and iOS SDKs have it.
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

    /// `missing` goes from 1, not there at all, to 0.
    fn new(motion: Motion, missing: f32, size: Size<Pixels>, home: Position, is_rtl: bool) -> Self {
        let toward = |position: Position| {
            let x = style::across(position.horizontal, is_rtl) * 2. - 1.;
            let y = style::down(position.vertical) * 2. - 1.;
            point(size.width * x, size.height * y)
        };
        let (opacity, shift) = match motion {
            Motion::Fade => (1. - missing, Self::SETTLED.shift),
            Motion::Slide { edge } => (1., toward(edge.unwrap_or(home)) * missing),
            Motion::Explode { corner } => {
                (1. - missing, toward(corner) * (missing * EXPLODE_SHIFT))
            }
        };
        Self {
            opacity,
            shift,
            shade: 1. - missing,
        }
    }
}

impl SceneView {
    /// Reads the clock, and asks for another frame while the scene moves. A
    /// scene that slides comes from `home` unless the layout names an edge, and
    /// `reach` takes it out of sight.
    pub(super) fn appearance(
        &self,
        home: Position,
        reach: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Appearance {
        let Some(transition) = of(&self.state).filter(|_| !cx.reduce_motion()) else {
            return Appearance::SETTLED;
        };
        let (effect, since, is_leaving) = match self.phase {
            Phase::Leaving { since } => (transition.exit, since, true),
            Phase::Shown { since } => (transition.enter, since, false),
            Phase::Waiting | Phase::Closed => return Appearance::SETTLED,
        };
        let passed = cx.background_executor().now().duration_since(since);
        let part = passed.as_secs_f32() / duration(effect).as_secs_f32().max(0.001);
        if part >= 1. && !is_leaving {
            return Appearance::SETTLED;
        }
        window.request_animation_frame();
        let missing = if is_leaving {
            ease(part)
        } else {
            1. - ease(part)
        };
        let is_rtl = self.state.environment().is_rtl();
        Appearance::new(effect.motion, missing, reach, home, is_rtl)
    }
}

#[cfg(test)]
mod tests {
    use airship_layout::model::{HorizontalPosition, VerticalPosition};
    use gpui::size;

    use super::*;

    const TOP: Position = Position {
        horizontal: HorizontalPosition::Center,
        vertical: VerticalPosition::Top,
    };

    #[test]
    fn a_banner_slides_out_over_the_edge_it_sits_at() {
        let slide = Motion::Slide { edge: None };
        let reach = size(px(300.), px(80.));
        let gone = Appearance::new(slide, 1., reach, TOP, false);
        assert_eq!(gone.shift, point(px(0.), px(-80.)));
        assert_eq!(gone.opacity, 1.);
    }

    #[test]
    fn start_is_the_right_edge_in_a_right_to_left_scene() {
        let edge = Some(Position {
            horizontal: HorizontalPosition::Start,
            vertical: VerticalPosition::Center,
        });
        let reach = size(px(300.), px(80.));
        let half = Appearance::new(Motion::Slide { edge }, 0.5, reach, TOP, true);
        assert_eq!(half.shift, point(px(150.), px(0.)));
    }
}
