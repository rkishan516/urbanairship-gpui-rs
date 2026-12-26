//! Gestures on pagers.

use std::sync::Arc;

use super::SceneState;
use super::outcome::{Origin, Step, Work};
use super::protocol::Swipe;
use crate::model::{
    Gesture, GestureKind, NodeId, Outcome, PagerPlayback, PagerStep, SwipeDirection, TapLocation,
    View, ViewKind,
};
use crate::predicate::applies;
use crate::report::{Interaction, Report};

/// How deep the zones at the edges reach, as a part of the pager.
const EDGE: f64 = 0.3;

/// The locations that a tap at `(x, y)` counts for, both from 0 to 1. Each
/// edge owns a trapezoid, so a corner belongs to the edge that is nearer.
fn locations(x: f64, y: f64, is_rtl: bool) -> Vec<TapLocation> {
    let (start, end) = if is_rtl {
        (TapLocation::End, TapLocation::Start)
    } else {
        (TapLocation::Start, TapLocation::End)
    };
    let edges = [
        (y, TapLocation::Top, None),
        (1.0 - y, TapLocation::Bottom, None),
        (x, TapLocation::Left, Some(start)),
        (1.0 - x, TapLocation::Right, Some(end)),
    ];
    let nearest = edges
        .into_iter()
        .min_by(|(left, ..), (right, ..)| left.total_cmp(right))
        .filter(|(distance, ..)| *distance <= EDGE);
    nearest
        .into_iter()
        .flat_map(|(_, side, logical)| [Some(side), logical])
        .flatten()
        .chain([TapLocation::Any])
        .collect()
}

impl SceneState {
    fn pager_view(&self, node: NodeId) -> Option<(Arc<View>, usize)> {
        let node = self.nodes.get(&node)?;
        matches!(node.view.kind, ViewKind::Pager(_)).then_some(())?;
        Some((node.view.clone(), node.scope.pager?))
    }

    /// Whether a sideways swipe on `pager` may turn the page. A drag should
    /// follow the pointer only then.
    pub fn can_swipe(&self, pager: NodeId) -> bool {
        let Some((view, index)) = self.pager_view(pager) else {
            return false;
        };
        let ViewKind::Pager(it) = &view.kind else {
            return false;
        };
        let state = self.context(pager);
        let way = self.state_of_pager(index);
        !it.disable_swipe
            && (way.has_next() || way.has_previous())
            && !it
                .disable_swipe_when
                .iter()
                .any(|it| applies(it.when_state_matches.as_ref(), state))
    }

    pub(super) fn swipe_pager(&mut self, node: NodeId, swipe: Swipe) {
        let Some((view, index)) = self.pager_view(node) else {
            return;
        };
        let ViewKind::Pager(pager) = &view.kind else {
            return;
        };
        let vertical = match swipe {
            Swipe::Up => SwipeDirection::Up,
            Swipe::Down => SwipeDirection::Down,
            Swipe::Left | Swipe::Right => {
                if self.can_swipe(node) {
                    let is_forward = (swipe == Swipe::Left) != self.environment.is_rtl();
                    let direction = if is_forward {
                        PagerStep::Next
                    } else {
                        PagerStep::Previous
                    };
                    self.turn_page(index, direction);
                }
                return;
            }
        };
        for gesture in &pager.gestures {
            if let GestureKind::Swipe {
                direction,
                outcomes,
            } = &gesture.kind
                && *direction == vertical
            {
                self.perform(node, gesture, outcomes);
            }
        }
    }

    pub(super) fn tap_pager(&mut self, node: NodeId, x: f64, y: f64) {
        let Some((view, _)) = self.pager_view(node) else {
            return;
        };
        let ViewKind::Pager(pager) = &view.kind else {
            return;
        };
        let hit = locations(x, y, self.environment.is_rtl());
        for gesture in &pager.gestures {
            if let GestureKind::Tap { location, outcomes } = &gesture.kind
                && hit.contains(location)
            {
                self.perform(node, gesture, outcomes);
            }
        }
    }

    pub(super) fn hold_pager(&mut self, node: NodeId, is_pressed: bool) {
        let Some((view, _)) = self.pager_view(node) else {
            return;
        };
        let ViewKind::Pager(pager) = &view.kind else {
            return;
        };
        for gesture in &pager.gestures {
            if let GestureKind::Hold { press, release } = &gesture.kind {
                if is_pressed {
                    // The gesture is only complete, and reported, on release.
                    self.enqueue(press, &self.origin(node));
                } else {
                    self.perform(node, gesture, release);
                }
            }
        }
    }

    pub(super) fn resume_pager(&mut self, node: NodeId) {
        if let Some((_, index)) = self.pager_view(node) {
            self.state_of_pager_mut(index)
                .run_playback(PagerPlayback::Resume);
        }
    }

    fn perform(&mut self, node: NodeId, gesture: &Gesture, outcomes: &[Outcome]) {
        let origin = self.origin(node);
        let performed = Report::GesturePerformed(Interaction {
            identifier: gesture.identifier.clone(),
            reporting_metadata: gesture.reporting_metadata.clone(),
        });
        self.enqueue_gesture(performed, &origin);
        self.enqueue(outcomes, &origin);
    }

    /// Reports before the outcomes that already wait. Those are of the same press, and the Web SDK
    /// reports all gestures of a press before it runs anything.
    fn enqueue_gesture(&mut self, performed: Report, origin: &Origin) {
        let mut waiting = self.queue.iter();
        let first = waiting.position(|it| matches!(it.step, Step::Run(_)));
        let report = Work {
            step: Step::Report(performed),
            origin: origin.clone(),
        };
        self.queue.insert(first.unwrap_or(self.queue.len()), report);
    }
}
