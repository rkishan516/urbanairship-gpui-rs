use std::cell::Cell;
use std::rc::Rc;

use airship_layout::model::{AccessibilityActionKind, NodeId, Pager, View, ViewKind};
use airship_ui::{FocusRing, focus_ring_layer, shows_focus_ring};
use gpui::{
    AccessibleAction, AnyElement, Bounds, Context, Corners, DispatchPhase, FocusHandle,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Role, Window,
    accesskit::Live, canvas, div, prelude::*, px,
};

use super::backdrop::{self, Travel, Way};
use super::{Frame, part_id};
use crate::scene_view::{SLIDE, SceneView, Track};
use crate::style::{Extent, SQUARE, Slot};

/// What moves in a pager, apart from the state of the scene.
#[derive(Default)]
pub(crate) struct PagerMotion {
    /// The page that was drawn last, and its place on the path.
    page: Option<(usize, usize)>,
    /// `None` until the focus is on that page.
    news: Option<News>,
    pub track: Track,
    focus: Option<FocusHandle>,
    /// Of the box around the page, whichever one it is.
    page_focus: Option<FocusHandle>,
    /// Where the pager is in the window.
    pub area: Rc<Cell<Bounds<Pixels>>>,
}

/// What a screen reader is told of a new page, apart from its words.
struct News {
    has_number: bool,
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
        let path = position.map_or_else(Vec::new, |it| it.path);
        let count = path.len();
        let last = self.pagers.entry(view.id).or_default().page;
        let offset = self.move_pages(view.id, (page, place), window, cx);
        let others = self.pages_beside(view.id, place, &path, offset);
        let travel = self.travel_of_pages(view.id, place, count, offset);
        let mut children =
            self.draw_backdrops_along(view.id, &pager.backgrounds, inside, Some(travel), cx);
        // Pages on their way meet with square corners. The corners of the pager
        // cut them where they pass.
        let is_moving = offset != px(0.);
        let inside = if is_moving {
            inside.with_corners(SQUARE)
        } else {
            inside
        };

        let motion = self.pagers.entry(view.id).or_default();
        let area = motion.area.clone();
        let focus = motion.focus.get_or_insert_with(|| cx.focus_handle());
        let focus = focus.clone();
        let page_focus = motion.page_focus.get_or_insert_with(|| cx.focus_handle());
        let page_focus = page_focus.clone();
        let id = part_id(view.id, "pages");
        let is_marked = shows_focus_ring(&id, &focus, window, cx);
        // The pages cover it, and the frame around them cuts it.
        let ring = is_marked.then(|| focus_ring_layer(FocusRing::Auto, Corners::default(), px(0.)));
        let mut pages = div()
            .id(id)
            .debug_selector(|| "pages".into())
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .w_full()
            .when(inside.height.is_known(), |pages| pages.h_full())
            .children(ring);
        // The last pager that asks gets the focus. One that is new asks before those on its page,
        // one with a new page after them, and those on a page that only looks in do not.
        if last.is_none() && count > 1 {
            self.page_to_focus = Some(page_focus.clone());
        }
        let asked = self.page_to_focus.clone();
        for (other, at) in others {
            let Some(item) = pager.items.get(other) else {
                continue;
            };
            // It fills the pager, whatever height it had while it was the page.
            let mut inside = inside;
            inside.height = Extent::Part(1.);
            let other = self.draw(&item.view, inside, window, cx);
            pages = pages.child(
                div()
                    .id(part_id(item.view.id, "page"))
                    .absolute()
                    .top_0()
                    .left(at)
                    .size_full()
                    .children(other),
            );
        }
        self.page_to_focus = asked;
        if let Some(item) = pager.items.get(page) {
            let current = self.draw(&item.view, inside, window, cx);
            pages = pages.child(
                div()
                    .id(part_id(item.view.id, "page"))
                    // A screen reader finds the focus only on what has a role.
                    .role(Role::Group)
                    .track_focus(&page_focus.clone().tab_stop(true))
                    .relative()
                    .left(offset)
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .w_full()
                    .when(inside.height.is_known(), |page| page.h_full())
                    .children(current),
            );
        }
        if last.is_some_and(|(last, _)| last != page) {
            self.page_to_focus = Some(page_focus);
        }

        let node = view.id;
        let layers_move = backdrop::moves(&pager.backgrounds);
        let pages = pages.child(follow_pointer(node, area, layers_move, cx));
        let takes_presses = self.state.can_swipe(node) || !pager.gestures.is_empty();
        let pages = pages.when(takes_presses, |pages| {
            pages
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.press_pager(node, event.position, window, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                        this.tap_pager(node, event.position, window, cx);
                    }),
                )
        });
        let pages = pages.role(Role::Group).track_focus(&focus.tab_stop(true));
        let pages = pages.when(count > 1, |pages| {
            pages
                .aria_label(format!("{} / {count}", place + 1))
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
        if count > 1 {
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
        let news = self.pagers.get(&node)?.news.as_ref()?;
        let number = news.has_number.then(|| format!("{} / {count}", place + 1));
        let words = pager.items.get(page).map(|item| self.spoken(&item.view));
        let words = words.filter(|words| !words.is_empty());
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

    /// How far the pages are from their place right now. After a change of page
    /// or a drag they slide back to it.
    fn move_pages(
        &mut self,
        node: NodeId,
        (page, place): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pixels {
        let now = cx.background_executor().now();
        let next = self.way_to_next(node);
        let is_dragged = self.drag_on(node).is_some_and(|it| it.is_dragging());
        let motion = self.pagers.entry(node).or_default();
        let offset = motion.track.offset(now);
        let is_let_go = matches!(motion.track, Track::Follows(_)) && !is_dragged;
        let from = match motion.page.replace((page, place)) {
            Some((before, was)) if before != page => {
                motion.news = None;
                let focus = motion.focus.as_ref();
                let is_inside = focus.is_some_and(|it| it.contains_focused(window, cx));
                // The number is also the name of the pager, and a screen reader says that when
                // the focus comes from outside.
                let has_number = is_inside && asks_for_number(&self.state.layout().view, node);
                self.tell_of_page(node, page, News { has_number }, window, cx);
                if let Some(drag) = self.drag_on(node) {
                    drag.interrupt();
                }
                Some(offset + next * (place as f32 - was as f32))
            }
            _ => is_let_go.then_some(offset),
        };
        if let Some(from) = from {
            self.notify_after(SLIDE, cx);
            self.pagers.entry(node).or_default().track = if cx.reduce_motion() {
                Track::Rests
            } else {
                Track::Slides { from, began: now }
            };
        }

        let motion = self.pagers.entry(node).or_default();
        let offset = motion.track.offset(now);
        if matches!(motion.track, Track::Slides { .. }) {
            if offset == 0. {
                motion.track = Track::Rests;
            } else {
                window.request_animation_frame();
            }
        }
        px(offset)
    }

    /// Has a screen reader read `news` after the focus. The focus moves when this frame is done,
    /// the reader hears of that with the next one, and it cuts off what it reads by then.
    fn tell_of_page(
        &self,
        node: NodeId,
        page: usize,
        news: News,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |this, _, cx| {
                let motion = this.pagers.entry(node).or_default();
                if motion.page.is_some_and(|(now, _)| now == page) {
                    motion.news = Some(news);
                    cx.notify();
                }
            });
        });
    }

    /// From a page to the next one, in px to the right.
    fn way_to_next(&mut self, node: NodeId) -> f32 {
        let area = self.pagers.entry(node).or_default().area.get();
        let width = f32::from(area.size.width);
        if self.is_rtl() { -width } else { width }
    }

    /// The other pages that are in view, and where.
    fn pages_beside(
        &mut self,
        node: NodeId,
        place: usize,
        path: &[usize],
        offset: Pixels,
    ) -> Vec<(usize, Pixels)> {
        let next = px(self.way_to_next(node));
        let pages = path.iter().enumerate();
        let others = pages.filter(|(index, _)| *index != place);
        others
            .map(|(index, page)| (*page, offset + next * (index as f32 - place as f32)))
            .filter(|(_, at)| at.abs() < next.abs())
            .collect()
    }
}

/// Keeps where the pager is, and follows the pointer all over the window.
/// Listens all the time, because a press and its end can come in one frame. It
/// belongs after the pages: a control on them has to see the release, or it still
/// waits for it after a drag.
fn follow_pointer(
    node: NodeId,
    area: Rc<Cell<Bounds<Pixels>>>,
    layers_move: bool,
    cx: &mut Context<SceneView>,
) -> impl IntoElement + use<> {
    let keep = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
        // The layers behind the pages were drawn for another width.
        if area.replace(bounds).size.width != bounds.size.width && layers_move {
            window.request_animation_frame();
        }
    };
    let scene = cx.weak_entity();
    let listen = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut gpui::App| {
        let (pressed, released) = (scene.clone(), scene.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                pressed
                    .update(cx, |this, cx| {
                        this.front = None;
                        this.end_press(window, cx);
                    })
                    .ok();
            }
        });
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let is_down = event.pressed_button == Some(MouseButton::Left);
            scene
                .update(cx, |this, cx| {
                    if is_down {
                        this.drag_pager(node, event.position, cx);
                    } else {
                        this.end_press(window, cx);
                    }
                })
                .ok();
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                released
                    .update(cx, |this, cx| {
                        this.front = None;
                        this.release_pager(node, event.position, window, cx);
                    })
                    .ok();
            }
        });
    };
    canvas(keep, listen).absolute().inset_0()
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
