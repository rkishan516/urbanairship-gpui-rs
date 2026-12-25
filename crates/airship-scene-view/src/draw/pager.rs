use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use airship_layout::model::{AccessibilityActionKind, NodeId, Pager, View, ViewKind};
use airship_ui::{FocusRing, focus_ring_layer, is_covered, shows_focus_ring};
use gpui::{
    AccessibleAction, AnyElement, Bounds, Context, Corners, Div, FocusHandle, KeyDownEvent,
    KeyUpEvent, MouseButton, Pixels, Role, Subscription, Window, accesskit::Live, canvas, div,
    prelude::*, px, relative,
};

use super::backdrop::{self, Travel, Way};
use super::{Frame, part_id};
use crate::presentation::ease;
use crate::scene_view::{Press, PressOn, SceneView, Wheel};
use crate::style::{Extent, SQUARE, Slot};

pub(crate) const SLIDE: Duration = Duration::from_millis(300);

/// What moves in a pager, apart from the state of the scene.
#[derive(Default)]
pub(crate) struct PagerMotion {
    /// The page that was drawn last, and its place on the path.
    page: Option<(usize, usize)>,
    has_turned: bool,
    pub press: Option<Press>,
    pub focus: Option<FocusHandle>,
    _blur: Option<Subscription>,
    /// Whether the scene knows that the pager is held.
    pub is_held: bool,
    /// How far the pointer dragged the page to the right.
    pub drag: Pixels,
    pub slide: Option<Slide>,
    /// Where the pager is in the window.
    pub area: Rc<Cell<Bounds<Pixels>>>,
    pub wheel: Wheel,
}

/// A page that glides to its place.
#[derive(Clone, Copy)]
pub(crate) struct Slide {
    pub began: Instant,
    /// How far from its place the page was when it began.
    pub from: Pixels,
    /// The page that leaves, and the side on which it does: 1 is right.
    pub leaving: Option<(usize, f32)>,
}

impl Slide {
    fn part(&self, now: Instant) -> f32 {
        now.duration_since(self.began).as_secs_f32() / SLIDE.as_secs_f32()
    }

    fn is_over(&self, now: Instant) -> bool {
        self.part(now) >= 1.
    }
}

impl PagerMotion {
    /// How far the page is from its place.
    fn offset(&self, now: Instant) -> Pixels {
        match &self.slide {
            Some(slide) => slide.from * (1. - ease(slide.part(now))),
            None => self.drag,
        }
    }
}

impl SceneView {
    pub(super) fn draw_pager(
        &mut self,
        view: &View,
        pager: &Pager,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inside = self.inside(view, slot);
        let position = self.state.pager(view.id);
        let page = position.as_ref().map_or(0, |it| it.page);
        let place = position.as_ref().map_or(0, |it| it.index);
        let count = position.as_ref().map_or(0, |it| it.path.len());
        let (offset, other) = self.move_pages(view.id, (page, place), window, cx);
        let travel = self.travel_of_pages(view.id, place, count, offset);
        let mut children =
            self.draw_backdrops_along(view.id, &pager.backgrounds, inside, Some(travel), cx);
        // Pages on their way meet with square corners. The corners of the pager
        // cut them where they pass.
        let is_moving = offset != px(0.) || other.is_some();
        let inside = if is_moving {
            inside.with_corners(SQUARE)
        } else {
            inside
        };

        let focus = self.pager_focus(view.id, window, cx);
        let id = part_id(view.id, "pages");
        let is_marked = count > 1 && shows_focus_ring(&id, &focus, window, cx);
        // The pages cover it, and the frame around them cuts it.
        let ring = is_marked.then(|| focus_ring_layer(FocusRing::Auto, Corners::default(), px(0.)));
        let motion = self.pagers.entry(view.id).or_default();
        let area = motion.area.clone();
        let has_turned = motion.has_turned;
        let mut pages = div()
            .id(id)
            .debug_selector(|| "pages".into())
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .w_full()
            .when(inside.height.is_known(), |pages| pages.h_full())
            .children(ring)
            .child(measure(area, backdrop::moves(&pager.backgrounds)));
        if let Some((other, at)) = other
            && let Some(item) = pager.items.get(other)
        {
            // It fills the pager, whatever height it had while it was the page.
            let mut inside = inside;
            inside.height = Extent::Part(1.);
            let leaving = self.draw(&item.view, inside, window, cx);
            pages = pages.child(
                div()
                    .absolute()
                    .top_0()
                    .left(at)
                    .size_full()
                    .children(leaving),
            );
        }
        let current = pager
            .items
            .get(page)
            .and_then(|item| self.draw(&item.view, inside, window, cx));
        pages = pages.child(
            div()
                .relative()
                .left(offset)
                .flex()
                .flex_col()
                .min_h_0()
                .w_full()
                .when(inside.height.is_known(), |page| page.h_full())
                .children(current),
        );

        let turns = self.state.can_swipe(view.id);
        let pages = if turns || !pager.gestures.is_empty() {
            listen_for_gestures(view.id, pages, cx)
        } else {
            pages
        };
        let node = view.id;
        let pages = pages.when(count > 1, |pages| {
            pages
                .role(Role::Group)
                .aria_label(format!("{} / {count}", place + 1))
                .track_focus(&focus.tab_stop(true))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if this.press_pager_key(node, event, window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .on_key_up(cx.listener(move |this, event: &KeyUpEvent, window, cx| {
                    if event.keystroke.key == "space" {
                        this.release_pager(node, window, cx);
                    }
                }))
                .on_a11y_action(AccessibleAction::Click, {
                    let scene = cx.weak_entity();
                    move |_, window, cx| {
                        scene
                            .update(cx, |this, cx| {
                                this.run_page_action(
                                    node,
                                    AccessibilityActionKind::Default,
                                    window,
                                    cx,
                                )
                            })
                            .ok();
                    }
                })
        });
        children.push(pages.into_any_element());
        if has_turned && count > 1 {
            children.extend(self.draw_page_news(view.id, pager, page, place, count));
        }
        let mut frame = Frame::column(children);
        frame.layout = frame.layout.min_h_0().overflow_hidden();
        self.frame(view, slot, frame, cx)
    }

    /// One sentence about the page that came, for a screen reader. Were the
    /// pages a live region, everything on a new page would be read out for
    /// itself, in no order.
    fn draw_page_news(
        &self,
        node: NodeId,
        pager: &Pager,
        page: usize,
        place: usize,
        count: usize,
    ) -> Option<AnyElement> {
        let words = pager.items.get(page).map(|item| self.spoken(&item.view));
        let words = words.filter(|words| !words.is_empty());
        let number = asks_for_number(&self.state.layout().view, node)
            .then(|| format!("{} / {count}", place + 1));
        let news = match (number, words) {
            (Some(number), Some(words)) => format!("{number}. {words}"),
            (Some(number), None) => number,
            (None, Some(words)) => words.to_string(),
            (None, None) => return None,
        };
        let news = div()
            .id(part_id(node, "news"))
            .absolute()
            .size(px(0.))
            .role(Role::Status)
            .aria_label(news)
            .a11y_synthetic_children(|it| it.parent_node().set_live(Live::Polite));
        Some(news.into_any_element())
    }

    fn pager_focus(
        &mut self,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let motion = self.pagers.entry(node).or_default();
        let focus = motion.focus.get_or_insert_with(|| {
            let focus = cx.focus_handle();
            // The key that holds the pager then comes up somewhere else.
            motion._blur = Some(cx.on_blur(&focus, window, move |this, window, cx| {
                this.release_pager(node, window, cx);
            }));
            focus
        });
        focus.clone()
    }

    /// How far the pages have gone from the first one, a width for each page.
    fn travel_of_pages(
        &mut self,
        node: NodeId,
        place: usize,
        count: usize,
        offset: Pixels,
    ) -> Travel {
        let width = self.pagers.entry(node).or_default().area.get().size.width;
        // Pages go to the left for the next one, and to the right where reading
        // goes from right to left.
        let (way, back) = if self.is_rtl() {
            (Way::Left, -offset)
        } else {
            (Way::Right, offset)
        };
        Travel {
            way,
            gone: width * place as f32 - back,
            range: width * count.saturating_sub(1) as f32,
        }
    }

    /// How far the page is from its place right now, and the page next to it
    /// with its own distance.
    fn move_pages(
        &mut self,
        node: NodeId,
        current: (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Pixels, Option<(usize, Pixels)>) {
        let now = cx.background_executor().now();
        let is_rtl = self.is_rtl();
        let motion = self.pagers.entry(node).or_default();
        let width = motion.area.get().size.width;
        let previous = motion.page.replace(current);
        if let Some(previous) = previous
            && previous.0 != current.0
        {
            motion.has_turned = true;
            let rest = motion.offset(now);
            let is_forward = (current.1, current.0) > (previous.1, previous.0);
            // The page before leaves to the left when reading goes right.
            let side = if is_forward != is_rtl { -1. } else { 1. };
            motion.drag = px(0.);
            motion.slide = (!cx.reduce_motion()).then_some(Slide {
                began: now,
                from: rest - width * side,
                leaving: Some((previous.0, side)),
            });
            // The focused control leaves with its page.
            if let Some(focus) = motion.focus.clone()
                && focus.contains_focused(window, cx)
            {
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
            }
            self.notify_after(SLIDE, cx);
        }

        let motion = self.pagers.entry(node).or_default();
        if motion.slide.is_some_and(|it| it.is_over(now)) {
            motion.slide = None;
        }
        let offset = motion.offset(now);
        let other = match &motion.slide {
            Some(slide) => {
                window.request_animation_frame();
                slide.leaving
            }
            None if offset != px(0.) => self.beside(node, offset),
            None => None,
        };
        (
            offset,
            other.map(|(page, side)| (page, offset + width * side)),
        )
    }
}

fn listen_for_gestures(
    node: NodeId,
    pages: gpui::Stateful<Div>,
    cx: &mut Context<SceneView>,
) -> gpui::Stateful<Div> {
    pages
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                if !is_covered() && !std::mem::replace(&mut this.is_press_taken, true) {
                    if this.is_dragged_by_pointer(node) {
                        this.note_press(PressOn::Pager);
                    }
                    this.press_pager(node, event.position, window, cx);
                }
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &gpui::MouseMoveEvent, window, cx| {
                let is_down = event.pressed_button == Some(MouseButton::Left);
                this.drag_pager(node, event.position, is_down, window, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, event: &gpui::MouseUpEvent, window, cx| {
                this.let_go_of_pager(node, Some(event.position), window, cx);
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                this.let_go_of_pager(node, None, window, cx);
            }),
        )
        .on_scroll(cx.listener(move |this, event, window, cx| {
            this.wheel_pager(node, event, window, cx);
        }))
}

/// Keeps where the pager is. With `layers_move` it draws the pager once more
/// when it got another width, for which its layers are not drawn yet.
fn measure(area: Rc<Cell<Bounds<Pixels>>>, layers_move: bool) -> impl IntoElement {
    let keep = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
        if area.replace(bounds).size.width != bounds.size.width && layers_move {
            window.request_animation_frame();
        }
    };
    canvas(keep, |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .w(relative(1.))
        .h(relative(1.))
}

/// Whether an indicator of the pager's controller has the action that reads
/// the number of a page out.
fn asks_for_number(root: &View, pager: NodeId) -> bool {
    fn controller_of<'a>(
        view: &'a View,
        pager: NodeId,
        above: Option<&'a View>,
    ) -> Option<&'a View> {
        if view.id == pager {
            return above;
        }
        let above = match view.kind {
            ViewKind::PagerController(_) => Some(view),
            _ => above,
        };
        let mut children = view.children().into_iter();
        children.find_map(|child| controller_of(child, pager, above))
    }
    fn asks(view: &View) -> bool {
        match &view.kind {
            ViewKind::PagerIndicator(it) => !it.automated_accessibility_actions.is_empty(),
            ViewKind::StoryIndicator(it) => !it.automated_accessibility_actions.is_empty(),
            // Its indicators are its own.
            ViewKind::PagerController(_) => false,
            _ => view.children().into_iter().any(|child| asks(child)),
        }
    }
    controller_of(root, pager, None)
        .is_some_and(|controller| controller.children().into_iter().any(|child| asks(child)))
}
