use std::cell::Cell;
use std::rc::Rc;

use airship_layout::model::{AccessibilityActionKind, NodeId, Pager, Presentation, View, ViewKind};
use airship_ui::{
    FocusRing, RingLayer, focus_ring_layer, shown_on_focus, shown_on_tab, shows_focus_ring,
};
use gpui::{
    AccessibleAction, AnyElement, Bounds, Context, FocusHandle, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Role, Window, accesskit::Live, canvas, div, prelude::*, px,
};

use super::backdrop::{self, Travel, Way};
use super::graphic::in_pixels;
use super::{Frame, part_id};
use crate::scene_view::{PageTurn, SLIDE, SceneView, Track};
use crate::style::{self, Extent, SQUARE, Slot};

/// What moves in a pager, apart from the state of the scene.
#[derive(Default)]
pub(crate) struct PagerMotion {
    /// The page that was drawn last, and its place on the path.
    page: Option<(usize, usize)>,
    /// Whether this frame has the pager.
    is_drawn: bool,
    /// `None` until the focus is on that page.
    news: Option<News>,
    pub track: Track,
    pub turn: PageTurn,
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

impl PagerMotion {
    /// Ends the frame. A pager that is not in it turns unseen, so it is in place when it comes back.
    pub fn end_frame(&mut self) {
        if !std::mem::take(&mut self.is_drawn) {
            self.page = None;
            self.news = None;
            self.track = Track::Rests;
            self.turn = PageTurn::default();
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
        // The frame of one that can be tapped is a button, which has the focus and the ring.
        let is_button = self.state.is_tappable(view.id);
        let button_ring = is_button.then(RingLayer::default);
        let is_marked = !is_button && shows_focus_ring(&id, &focus, window, cx);
        let ring = is_marked.then_some(FocusRing::Auto);
        // The pages cover it.
        children.extend((button_ring.as_ref()).map(|ring| ring.element().into_any_element()));
        children.extend(ring.map(|ring| {
            let radii = in_pixels(self.own_corners(view));
            let border = self.line(view).and_then(|border| border.stroke_width);
            let border = style::points(border.unwrap_or(0.).max(0.));
            focus_ring_layer(ring, radii, border).into_any_element()
        }));
        let mut pages = div()
            .id(id)
            .debug_selector(|| "pages".into())
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .w_full()
            .when(inside.height.is_known(), |pages| pages.h_full())
            .children(shown_on_focus(&focus, window, cx));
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
                    .children(shown_on_tab(&page_focus, window, cx))
                    .children(current),
            );
        }
        if last.is_some_and(|(last, _)| last != page) {
            self.page_to_focus = Some(page_focus);
        }

        let node = view.id;
        let layers_move = backdrop::moves(&pager.backgrounds);
        let pages = pages.child(keep_area(area, layers_move));
        let takes_presses = self.takes_presses(node, pager);
        let pages = pages.when(takes_presses, |pages| {
            pages
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.press_pager(node, event.position, cx);
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                        this.tap_pager(node, event.position, window, cx);
                    }),
                )
        });
        let pages = pages
            .role(Role::Group)
            .when(!is_button, |pages| pages.track_focus(&focus.tab_stop(true)));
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
        frame.ring_outside = ring;
        frame.ring_layer = button_ring;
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

    /// Whether pages take time to their place, as they do on the web in a modal only. Where the
    /// system asks for less motion they are there at once.
    fn pages_slide(&self, cx: &Context<Self>) -> bool {
        matches!(self.state.layout().presentation, Presentation::Modal(_)) && !cx.reduce_motion()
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
        let slides = self.pages_slide(cx);
        let is_dragged = self.drag_on(node).is_some_and(|it| it.is_dragging());
        let motion = self.pagers.entry(node).or_default();
        motion.is_drawn = true;
        let offset = motion.track.offset(now);
        let is_let_go = matches!(motion.track, Track::Follows(_)) && !is_dragged;
        let from = match motion.page.replace((page, place)) {
            Some((before, was)) if before != page => {
                motion.news = None;
                if slides {
                    motion.turn = PageTurn::UnderWay { since: now };
                }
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
            self.pagers.entry(node).or_default().track = if slides {
                Track::Slides { from, began: now }
            } else {
                Track::Rests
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

/// Keeps where the pager is.
fn keep_area(area: Rc<Cell<Bounds<Pixels>>>, layers_move: bool) -> impl IntoElement {
    let keep = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut gpui::App| {
        // The layers behind the pages were drawn for another width.
        if area.replace(bounds).size.width != bounds.size.width && layers_move {
            window.request_animation_frame();
        }
    };
    canvas(keep, |_, (), _, _| {}).absolute().inset_0()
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
